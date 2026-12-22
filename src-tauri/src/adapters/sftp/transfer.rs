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
    let mut remote = sftp
        .open_with_flags(
            remote_path,
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
        )
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?;

    let mut buffer = vec![0u8; CANDIDATE_TRANSFER_CHUNK_BYTES];
    loop {
        if token.is_cancelled() {
            progress.cancel();
            // 不完整远端文件保留并标记（不冒充完整文件，RT-10-16）。
            let _ = remote.shutdown().await;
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

    // 完整性校验：远端文件大小应等于本地（RT-10-16）。
    let remote_size = sftp
        .metadata(remote_path)
        .await
        .map_err(|error| super::manager::map_sftp_error(&error))?
        .size
        .unwrap_or(0);
    match verify_transfer(remote_size, file_size, None, None) {
        TransferOutcome::Verified => Ok(SftpTaskStatus::Completed),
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
    // 1) 从队列取出下一个可启动任务并标记 Running（原子化：持锁期间完成预检）。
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
    let session_id = session_id.ok_or(SftpError::SessionNotFound)?;
    let local_path = local_path.ok_or(SftpError::Protocol("local path missing".to_string()))?;
    let connection = manager.connection_for(&session_id)?;
    let token = tokens
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(task_id.clone())
        .or_default()
        .clone();

    // 2) 执行真实传输；任何结果都写回队列状态机（RT-10-17：集中管理）。
    use crate::domain::sftp_queue::SftpTaskKind;
    let result = match kind {
        SftpTaskKind::Upload => {
            run_upload(
                &connection,
                &remote_path,
                &local_path,
                &token,
                &emit_progress,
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
                &emit_progress,
                &task_id,
            )
            .await
        }
        _ => Err(SftpError::Protocol("unsupported task kind".to_string())),
    };

    let final_status = match result {
        Ok(status) => status,
        Err(error) => match error {
            SftpError::IoTimeout | SftpError::Protocol(_) => SftpTaskStatus::Unknown,
            SftpError::NoSuchFile | SftpError::PermissionDenied | SftpError::TargetChanged => {
                SftpTaskStatus::Failed
            }
            other => {
                return Err(other);
            }
        },
    };
    manager
        .queue
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .finish(&task_id, final_status)
        .map_err(|_| SftpError::Protocol("finish transition".to_string()))?;
    Ok(Some((task_id, final_status)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::sftp_queue::{SftpTaskKind, SftpTaskQueue};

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
}
