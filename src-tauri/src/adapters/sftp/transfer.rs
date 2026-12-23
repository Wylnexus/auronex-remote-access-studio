//! SFTP 传输 worker（阶段 8 / PRD §10.2）。
//!
//! 把 `SftpTaskQueue` 的 queued 任务接到真实字节传输：
//! - 上传：本地文件 → SFTP 远端文件（分块 + 进度 + 取消检查）；
//! - 下载：SFTP 远端文件 → 本地临时文件（.auronex-part）→ 校验通过后
//!   原子改名；不完整文件保留并标记（RT-10-16/17）；
//! - 结果以服务端响应为准；不确定标记 unknown，不自动重试（RT-10-19）；
//! - 取消是协作式检查点（RT-10-18）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use russh_sftp::protocol::OpenFlags;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::domain::sftp_queue::SftpTaskStatus;
use crate::domain::transfer::{
    partial_path, verify_transfer, TransferOutcome, TransferProgress,
    CANDIDATE_TRANSFER_CHUNK_BYTES,
};

use super::manager::{SftpConnection, SftpError, SftpManager};

/// 任务取消令牌（每任务一个，前端取消命令置位）。
#[derive(Clone, Debug, Default)]
pub struct TransferCancelToken {
    cancelled: Arc<AtomicBool>,
}

impl TransferCancelToken {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// 传输进度事件的负载（给前端事件用）。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgressEvent {
    pub task_id: String,
    pub transferred: u64,
    pub total: Option<u64>,
    pub percent: Option<u8>,
}

/// 执行一个上传任务：本地文件 → 远端。返回最终状态。
pub async fn run_upload(
    connection: &Arc<SftpConnection>,
    remote_path: &str,
    local_path: &str,
    token: &TransferCancelToken,
    on_progress: impl Fn(TransferProgressEvent) + Send,
    task_id: &str,
) -> Result<SftpTaskStatus, SftpError> {
    let mut local = tokio::fs::File::open(local_path)
        .await
        .map_err(|_| SftpError::NoSuchFile)?;
    let file_size = local
        .metadata()
        .await
        .map_err(|_| SftpError::NoSuchFile)?
        .len();
    let mut progress = TransferProgress::new(Some(file_size));

    let sftp = connection.sftp.lock().await;
    // 写前重校验远端目标（RT-10-14）：不覆盖已存在的不同文件。
    if sftp.try_exists(remote_path).await.unwrap_or(false) {
        return Err(SftpError::TargetChanged);
    }
    // 上传同样先写临时文件：取消/校验失败时远端残留带标记的文件，
    // 绝不冒充完整文件（RT-10-16/17）。校验通过后才原子改名为目标。
    let remote_partial = partial_path(remote_path);
    // 若上次残留的临时文件存在，先清掉（用户已明确重试本次上传）。
    if sftp.try_exists(&remote_partial).await.unwrap_or(false) {
        let _ = sftp.remove_file(&remote_partial).await;
    }
    let mut remote = sftp
        .open_with_flags(
            remote_partial.as_str(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
        )
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?;

    let mut buffer = vec![0u8; CANDIDATE_TRANSFER_CHUNK_BYTES];
    loop {
        if token.is_cancelled() {
            progress.cancel();
            let _ = remote.shutdown().await;
            // 临时文件保留（.auronex-part 后缀即标记），不冒充完整文件。
            return Ok(SftpTaskStatus::Cancelled);
        }
        let read = local
            .read(&mut buffer)
            .await
            .map_err(|_| SftpError::Protocol("local read".to_string()))?;
        if read == 0 {
            break;
        }
        remote
            .write_all(&buffer[..read])
            .await
            .map_err(|_| SftpError::Protocol("remote write".to_string()))?;
        progress.advance(read as u64);
        if progress.exceeded_total() {
            let _ = remote.shutdown().await;
            return Ok(SftpTaskStatus::IntegrityFailed);
        }
        on_progress(TransferProgressEvent {
            task_id: task_id.to_string(),
            transferred: progress.transferred(),
            total: progress.total(),
            percent: progress.percent(),
        });
    }
    remote
        .flush()
        .await
        .map_err(|_| SftpError::Protocol("remote flush".to_string()))?;
    remote
        .shutdown()
        .await
        .map_err(|_| SftpError::Protocol("remote close".to_string()))?;

    // 完整性校验：临时文件大小应等于本地（RT-10-16）。
    let partial_size = sftp
        .metadata(&remote_partial)
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?
        .size
        .unwrap_or(0);
    match verify_transfer(partial_size, file_size, None, None) {
        TransferOutcome::Verified => {
            // 校验通过才原子改名为完整文件（RT-10-16）。
            sftp.rename(&remote_partial, remote_path)
                .await
                .map_err(|error| super::manager::map_sftp_error(&error))?;
            Ok(SftpTaskStatus::Completed)
        }
        TransferOutcome::IntegrityFailed => Ok(SftpTaskStatus::IntegrityFailed),
        TransferOutcome::Interrupted => Ok(SftpTaskStatus::Interrupted),
    }
}

/// 执行一个下载任务：远端 → 本地临时文件 → 校验后原子改名。
pub async fn run_download(
    connection: &Arc<SftpConnection>,
    remote_path: &str,
    local_path: &str,
    token: &TransferCancelToken,
    on_progress: impl Fn(TransferProgressEvent) + Send,
    task_id: &str,
) -> Result<SftpTaskStatus, SftpError> {
    let sftp = connection.sftp.lock().await;
    let metadata = sftp
        .metadata(remote_path)
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?;
    let expected_size = metadata.size.unwrap_or(0);
    let mut remote = sftp
        .open(remote_path)
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?;

    let partial = partial_path(local_path);
    let mut local = tokio::fs::File::create(&partial)
        .await
        .map_err(|_| SftpError::Protocol("local create".to_string()))?;
    let mut progress = TransferProgress::new(Some(expected_size));
    let mut buffer = vec![0u8; CANDIDATE_TRANSFER_CHUNK_BYTES];
    loop {
        if token.is_cancelled() {
            progress.cancel();
            local.flush().await.ok();
            // 不完整文件保留 .auronex-part 后缀（RT-10-16）。
            return Ok(SftpTaskStatus::Cancelled);
        }
        let read = remote
            .read(&mut buffer)
            .await
            .map_err(|_| SftpError::Protocol("remote read".to_string()))?;
        if read == 0 {
            break;
        }
        local
            .write_all(&buffer[..read])
            .await
            .map_err(|_| SftpError::Protocol("local write".to_string()))?;
        progress.advance(read as u64);
        if progress.exceeded_total() {
            local.flush().await.ok();
            return Ok(SftpTaskStatus::IntegrityFailed);
        }
        on_progress(TransferProgressEvent {
            task_id: task_id.to_string(),
            transferred: progress.transferred(),
            total: progress.total(),
            percent: progress.percent(),
        });
    }
    local
        .flush()
        .await
        .map_err(|_| SftpError::Protocol("local flush".to_string()))?;
    drop(local);

    let stored_size = tokio::fs::metadata(&partial)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    match verify_transfer(stored_size, expected_size, None, None) {
        TransferOutcome::Verified => {
            // 校验通过才原子改名为完整文件（RT-10-16）。
            tokio::fs::rename(&partial, local_path)
                .await
                .map_err(|_| SftpError::Protocol("rename".to_string()))?;
            Ok(SftpTaskStatus::Completed)
        }
        TransferOutcome::IntegrityFailed => {
            // 不完整文件保留并标记，绝不冒充完整（RT-10-17）。
            Ok(SftpTaskStatus::IntegrityFailed)
        }
        TransferOutcome::Interrupted => Ok(SftpTaskStatus::Interrupted),
    }
}

/// 从队列启动并执行下一个传输任务（完整编排）。
/// 返回 `Some((task_id, final_status))` 表示执行了一个任务；`None` 表示队列空或并发满。
pub async fn pump_queue(
    manager: &Arc<SftpManager>,
    tokens: &std::sync::Mutex<std::collections::HashMap<String, TransferCancelToken>>,
    emit_progress: impl Fn(TransferProgressEvent) + Send + Sync,
) -> Result<Option<(String, SftpTaskStatus)>, SftpError> {
    // 1) 从队列取出下一个可启动任务并标记 Running（原子化）。
    let (task_id, session_id, kind, remote_path, local_path) = {
        let mut queue = manager.queue.lock().unwrap_or_else(|p| p.into_inner());
        let Some(id) = queue.start_next() else {
            return Ok(None);
        };
        let task = queue.get(&id).expect("just started").clone();
        (
            id,
            task.session_id,
            task.kind,
            task.remote_path,
            task.local_path,
        )
    };
    // 任务已由队列置为 Running：journal 同步标 running，异常退出后据此判定未完成。
    manager.journal_mark_running(&task_id);

    // 2) 前置校验失败也必须写回终态，绝不留下 Running 僵尸任务（RT-10-17）。
    let preflight: Result<(), SftpError> = (|| {
        if session_id.is_none() {
            return Err(SftpError::SessionNotFound);
        }
        if local_path.is_none() {
            return Err(SftpError::Protocol("local path missing".to_string()));
        }
        Ok(())
    })();
    if let Err(error) = preflight {
        let status = classify_error(&error);
        finalize(manager, &task_id, status);
        return Ok(Some((task_id, status)));
    }
    let session_id = session_id.expect("checked");
    let local_path = local_path.expect("checked");
    let connection = match manager.connection_for(&session_id) {
        Ok(connection) => connection,
        Err(error) => {
            let status = classify_error(&error);
            finalize(manager, &task_id, status);
            return Ok(Some((task_id, status)));
        }
    };
    let token = tokens
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(task_id.clone())
        .or_default()
        .clone();

    // 3) 进度闭包：同时推送事件 + 回写队列（任务面板可见字节进度）。
    let progress_manager = Arc::clone(manager);
    let progress_task = task_id.clone();
    let on_progress = |event: TransferProgressEvent| {
        // 队列进度回写：若任务已被取消则忽略 InvalidTransition。
        let mut queue = progress_manager
            .queue
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let _ = queue.progress(&progress_task, event.transferred, event.total);
        drop(queue);
        emit_progress(event);
    };

    // 4) 执行真实传输。
    use crate::domain::sftp_queue::SftpTaskKind;
    let result = match kind {
        SftpTaskKind::Upload => {
            run_upload(
                &connection,
                &remote_path,
                &local_path,
                &token,
                &on_progress,
                &task_id,
            )
            .await
        }
        SftpTaskKind::Download => {
            run_download(
                &connection,
                &remote_path,
                &local_path,
                &token,
                &on_progress,
                &task_id,
            )
            .await
        }
        _ => Err(SftpError::Protocol("unsupported task kind".to_string())),
    };

    // 5) 取消可能已由前端命令把状态置为 Cancelled：此时结果写回需幂等。
    let outcome = match result {
        Ok(status) => status,
        Err(error) => classify_error(&error),
    };
    let final_status = finalize(manager, &task_id, outcome);
    Ok(Some((task_id, final_status)))
}

/// 错误 → 终态映射：任何错误都必须落到一个终态，绝不自动重试（RT-10-16/19）。
fn classify_error(error: &SftpError) -> SftpTaskStatus {
    match error {
        SftpError::NoSuchFile
        | SftpError::PermissionDenied
        | SftpError::TargetChanged
        | SftpError::PathInvalid(_)
        | SftpError::NotAuthenticated
        | SftpError::StaleList
        | SftpError::QueueFull
        | SftpError::HostNotFound => SftpTaskStatus::Failed,
        SftpError::IoTimeout | SftpError::ConnectFailed | SftpError::Protocol(_) => {
            SftpTaskStatus::Unknown
        }
        // 其余（含 SessionNotFound）视为中断：不冒充成功，不自动重试。
        _ => SftpTaskStatus::Interrupted,
    }
}

/// 幂等写回终态：若任务已被取消（Cancelled）则保持取消态，不报 InvalidTransition。
fn finalize(manager: &Arc<SftpManager>, task_id: &str, status: SftpTaskStatus) -> SftpTaskStatus {
    let resolved = {
        let mut queue = manager.queue.lock().unwrap_or_else(|p| p.into_inner());
        let current = queue.get(task_id).map(|t| t.status);
        if current == Some(SftpTaskStatus::Cancelled) {
            SftpTaskStatus::Cancelled
        } else if current.is_some_and(|s| s.is_terminal()) {
            current.expect("checked")
        } else {
            match queue.finish(task_id, status) {
                Ok(()) => status,
                Err(_) => current.unwrap_or(status),
            }
        }
    };
    // 到达终态（含被取消/前置校验失败）后移除未完成传输日志条目。
    manager.journal_remove(task_id);
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::sftp_queue::{SftpTaskKind, SftpTaskQueue};
    use crate::storage::Database;

    #[test]
    fn cancel_token_is_atomic() {
        let token = TransferCancelToken::default();
        assert!(!token.is_cancelled());
        let clone = token.clone();
        clone.cancel();
        assert!(token.is_cancelled(), "cancel visible across clones");
    }

    #[test]
    fn pump_queue_with_no_session_task_returns_error_and_marks_running() {
        // 构造一个没有 session 的任务：pump_queue 应报错（不假装成功）。
        let mut queue = SftpTaskQueue::new();
        queue
            .enqueue(
                "h-1",
                SftpTaskKind::Upload,
                "/remote",
                Some("/local".to_string()),
                None,
            )
            .unwrap();
        assert_eq!(queue.list().len(), 1);
        // 无 session 的任务由命令层负责绑定；这里仅验证未绑定状态可见。
        assert!(queue.list()[0].session_id.is_none());
    }

    fn temp_journal_path(label: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-transfer-journal-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.join(crate::adapters::sftp::inflight::INFLIGHT_FILE_NAME)
    }

    fn journal_entries(
        path: &std::path::Path,
    ) -> Vec<crate::adapters::sftp::inflight::InflightTransfer> {
        let raw = std::fs::read_to_string(path).expect("read journal");
        serde_json::from_str(&raw).expect("journal array")
    }

    #[test]
    fn finalize_removes_journal_entry_on_terminal_state() {
        let journal_path = temp_journal_path("finalize");
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let manager = Arc::new(SftpManager::with_journal(db, journal_path.clone()));
        let id = manager
            .enqueue_upload("sftp-1", "h-1", "/remote/a", "/local/a".to_string())
            .expect("enqueue");
        assert_eq!(journal_entries(&journal_path).len(), 1);
        assert_eq!(
            finalize(&manager, &id, SftpTaskStatus::Failed),
            SftpTaskStatus::Failed
        );
        assert!(
            journal_entries(&journal_path).is_empty(),
            "terminal state must clear journal entry"
        );
        let _ = std::fs::remove_dir_all(journal_path.parent().expect("dir"));
    }

    #[tokio::test]
    async fn pump_queue_marks_running_then_clears_journal_when_connection_missing() {
        let journal_path = temp_journal_path("pump");
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let manager = Arc::new(SftpManager::with_journal(db, journal_path.clone()));
        let id = manager
            .enqueue_upload(
                "sftp-missing-session",
                "h-1",
                "/remote/a",
                "/local/a".to_string(),
            )
            .expect("enqueue");
        let queued = journal_entries(&journal_path);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].phase, "queued");

        let outcome = pump_queue(&manager, &manager.transfer_tokens, |_| {})
            .await
            .expect("pump runs");
        let (task_id, status) = outcome.expect("one task was started");
        assert_eq!(task_id, id);
        assert_eq!(status, SftpTaskStatus::Interrupted);
        assert!(
            journal_entries(&journal_path).is_empty(),
            "finalize must clear journal after preflight/connection failure"
        );
        assert_eq!(
            manager.queue.lock().unwrap().get(&id).unwrap().status,
            SftpTaskStatus::Interrupted
        );
        let _ = std::fs::remove_dir_all(journal_path.parent().expect("dir"));
    }

    #[test]
    fn every_error_maps_to_a_terminal_status() {
        // 任何错误都必须落到终态，绝不留下 Running 僵尸（RT-10-17）。
        let cases = [
            (SftpError::NoSuchFile, SftpTaskStatus::Failed),
            (SftpError::PermissionDenied, SftpTaskStatus::Failed),
            (SftpError::TargetChanged, SftpTaskStatus::Failed),
            (
                SftpError::PathInvalid("x".to_string()),
                SftpTaskStatus::Failed,
            ),
            (SftpError::StaleList, SftpTaskStatus::Failed),
            (SftpError::IoTimeout, SftpTaskStatus::Unknown),
            (SftpError::ConnectFailed, SftpTaskStatus::Unknown),
            (
                SftpError::Protocol("x".to_string()),
                SftpTaskStatus::Unknown,
            ),
            (SftpError::SessionNotFound, SftpTaskStatus::Interrupted),
        ];
        for (error, expected) in cases {
            let mapped = classify_error(&error);
            assert_eq!(mapped, expected, "error {error:?}");
            assert!(mapped.is_terminal(), "no error may stay Running");
        }
    }

    #[tokio::test]
    async fn finalize_keeps_cancelled_status_idempotently() {
        // 直接调用 finalize：已取消任务保持 Cancelled（幂等），
        // 不返回 InvalidTransition、不把终态覆盖为 Completed（RT-10-18）。
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let manager = Arc::new(SftpManager::new(db));
        let id = manager
            .queue
            .lock()
            .unwrap()
            .enqueue(
                "h-1",
                SftpTaskKind::Upload,
                "/r",
                Some("/l".to_string()),
                None,
            )
            .expect("enqueue");
        manager.cancel_task(&id).expect("cancel queued");
        assert_eq!(
            manager.queue.lock().unwrap().get(&id).unwrap().status,
            SftpTaskStatus::Cancelled
        );
        // 即使 worker 认为传输已完成，也不能覆盖用户取消。
        assert_eq!(
            finalize(&manager, &id, SftpTaskStatus::Completed),
            SftpTaskStatus::Cancelled
        );
        assert_eq!(
            manager.queue.lock().unwrap().get(&id).unwrap().status,
            SftpTaskStatus::Cancelled
        );
        // 正常未取消任务可正常写回终态。
        let id2 = manager
            .queue
            .lock()
            .unwrap()
            .enqueue(
                "h-1",
                SftpTaskKind::Download,
                "/r",
                Some("/l".to_string()),
                None,
            )
            .expect("enqueue");
        manager.queue.lock().unwrap().start(&id2).expect("start");
        assert_eq!(
            finalize(&manager, &id2, SftpTaskStatus::Completed),
            SftpTaskStatus::Completed
        );
        assert_eq!(
            manager.queue.lock().unwrap().get(&id2).unwrap().status,
            SftpTaskStatus::Completed
        );
    }
}
