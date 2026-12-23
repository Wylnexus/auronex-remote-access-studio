//! SFTP 连接编排与操作（阶段 7 / PRD §10）。
//!
//! - SFTP 与终端使用独立 SSH 连接（RT-10-01），每主机可同时多个 SFTP
//!   会话（各自独立 channel/路径/列表）；
//! - 断连后列表标 stale，禁止基于 stale 执行写操作（RT-10-04）；
//! - 操作结果以服务端 SFTP 响应为准；不确定标记 unknown（RT-10-19）；
//! - 写入/覆盖/重命名/删除前重新验证目标状态（RT-10-14）；
//! - 上传/下载经 SftpTaskQueue 调度（阶段 8，并发上限 4）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use russh::client;
use russh_sftp::client::SftpSession;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;

use super::inflight::{InflightJournal, InflightTransfer};
use crate::adapters::sftp::{
    entry_from_dir_entry, normalize_remote_path, validate_single_component, SftpEntry,
    SftpListState,
};
use crate::domain::sftp_queue::{QueueError, SftpTaskKind, SftpTaskQueue};
use crate::storage::{Database, HostRepository};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const IO_TIMEOUT: Duration = Duration::from_secs(60);

/// 操作错误：稳定 code，无秘密。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SftpError {
    HostNotFound,
    SessionNotFound,
    StaleList,
    PathInvalid(String),
    TargetChanged,
    NoSuchFile,
    PermissionDenied,
    IoTimeout,
    ConnectFailed,
    NotAuthenticated,
    Protocol(String),
    QueueFull,
}

impl SftpError {
    pub fn code(&self) -> &'static str {
        match self {
            SftpError::HostNotFound => "host_not_found",
            SftpError::SessionNotFound => "sftp_session_not_found",
            SftpError::StaleList => "sftp_stale_list",
            SftpError::PathInvalid(_) => "sftp_path_invalid",
            SftpError::TargetChanged => "sftp_target_changed",
            SftpError::NoSuchFile => "sftp_no_such_file",
            SftpError::PermissionDenied => "sftp_permission_denied",
            SftpError::IoTimeout => "sftp_io_timeout",
            SftpError::ConnectFailed => "sftp_connect_failed",
            SftpError::NotAuthenticated => "sftp_not_authenticated",
            SftpError::Protocol(_) => "sftp_protocol_error",
            SftpError::QueueFull => "sftp_queue_full",
        }
    }

    pub fn message(&self) -> String {
        match self {
            SftpError::HostNotFound => "host not found".to_string(),
            SftpError::SessionNotFound => "sftp session not found or closed".to_string(),
            SftpError::StaleList => "the listing is stale; refresh before writing".to_string(),
            SftpError::PathInvalid(reason) => format!("invalid remote path: {reason}"),
            SftpError::TargetChanged => "remote target changed; operation aborted".to_string(),
            SftpError::NoSuchFile => "no such file".to_string(),
            SftpError::PermissionDenied => "permission denied".to_string(),
            SftpError::IoTimeout => "operation timed out".to_string(),
            SftpError::ConnectFailed => "could not connect for SFTP".to_string(),
            SftpError::NotAuthenticated => "not authenticated".to_string(),
            SftpError::Protocol(reason) => format!("sftp protocol error: {reason}"),
            SftpError::QueueFull => "too many queued tasks; wait or cancel one".to_string(),
        }
    }
}

impl std::fmt::Display for SftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for SftpError {}

/// 把 russh-sftp 错误映射为稳定的 SftpError（不含路径等敏感细节）。
pub(crate) fn map_sftp_error(error: &russh_sftp::client::error::Error) -> SftpError {
    use russh_sftp::client::error::Error as E;
    use russh_sftp::protocol::StatusCode;
    match error {
        E::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => SftpError::NoSuchFile,
            StatusCode::PermissionDenied => SftpError::PermissionDenied,
            other => SftpError::Protocol(format!("status {other:?}")),
        },
        _ => SftpError::Protocol("io".to_string()),
    }
}

/// 一个 SFTP 会话（每会话独立连接与列表，RT-10-01）。
pub struct SftpConnection {
    pub session_id: String,
    pub host_id: String,
    /// 列表状态使用内部可变性（Arc 共享下更新，RT-10-04）。
    pub list: std::sync::Mutex<SftpListState>,
    pub(crate) sftp: AsyncMutex<SftpSession>,
}

/// 每主机多会话的 SFTP 管理器 + 全局任务队列。
pub struct SftpManager {
    db: Arc<Database>,
    sessions: Mutex<HashMap<String, Arc<SftpConnection>>>,
    pub queue: Mutex<SftpTaskQueue>,
    /// 每任务取消令牌（前端取消命令置位，worker 协作式检查）。
    pub transfer_tokens: Mutex<HashMap<String, super::transfer::TransferCancelToken>>,
    /// 未完成传输日志（阶段 9 / RT-11-15）；`None` 时不写 journal（测试/旧行为）。
    journal: Option<InflightJournal>,
    next_id: std::sync::atomic::AtomicU64,
}

impl SftpManager {
    pub fn new(db: Arc<Database>) -> Self {
        SftpManager {
            db,
            sessions: Mutex::new(HashMap::new()),
            queue: Mutex::new(SftpTaskQueue::new()),
            transfer_tokens: Mutex::new(HashMap::new()),
            journal: None,
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    /// 带未完成传输日志的管理器：入队/开始/终态/取消时更新
    /// `sftp-inflight.json`，供异常退出后启动恢复提示（RT-11-15）。
    pub fn with_journal(db: Arc<Database>, journal_path: std::path::PathBuf) -> Self {
        SftpManager {
            db,
            sessions: Mutex::new(HashMap::new()),
            queue: Mutex::new(SftpTaskQueue::new()),
            transfer_tokens: Mutex::new(HashMap::new()),
            journal: Some(InflightJournal::load(journal_path)),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    /// 把任务标记为 running（worker 启动任务后调用；无 journal 时空操作）。
    pub(crate) fn journal_mark_running(&self, task_id: &str) {
        if let Some(journal) = &self.journal {
            journal.mark_running(task_id);
        }
    }

    /// 从 journal 移除任务（终态/取消后调用；无 journal 时空操作）。
    pub(crate) fn journal_remove(&self, task_id: &str) {
        if let Some(journal) = &self.journal {
            journal.remove(task_id);
        }
    }

    /// 打开 SFTP 会话：独立 SSH 连接（与终端隔离），认证后请求 sftp
    /// 子系统。主机密钥走同一信任门禁（RT-06-05）。
    pub async fn connect(
        self: &Arc<Self>,
        host_id: &str,
        auth: &crate::adapters::ssh::manager::ConnectAuth,
    ) -> Result<String, SftpError> {
        let host = HostRepository::new(&self.db)
            .get(host_id)
            .map_err(|_| SftpError::ConnectFailed)?
            .ok_or(SftpError::HostNotFound)?;

        let probe = crate::adapters::ssh::handler::HostKeyProbe::new();
        let handler = crate::adapters::ssh::handler::SshClientHandler::new(
            host.address.clone(),
            host.port,
            Arc::clone(&self.db),
            probe.clone(),
        );
        let config = Arc::new(crate::adapters::ssh::config::build_client_config(
            crate::domain::keepalive::KeepaliveSchedule::candidate_default(),
        ));
        let connect = timeout(
            CONNECT_TIMEOUT,
            client::connect(config, (host.address.clone(), host.port), handler),
        )
        .await;
        let mut handle = match connect {
            Err(_) => return Err(SftpError::IoTimeout),
            Ok(Err(_)) => {
                return Err(match probe.take() {
                    Some(crate::adapters::ssh::handler::HostKeyObservation::Unknown(fp)) => {
                        SftpError::Protocol(format!("host key unknown {}", fp.sha256))
                    }
                    Some(crate::adapters::ssh::handler::HostKeyObservation::Changed { .. }) => {
                        SftpError::Protocol("host key changed".to_string())
                    }
                    _ => SftpError::ConnectFailed,
                });
            }
            Ok(Ok(handle)) => handle,
        };
        if !matches!(
            probe.take(),
            Some(crate::adapters::ssh::handler::HostKeyObservation::Trusted(
                _
            ))
        ) {
            return Err(SftpError::Protocol(
                "host key gate did not report trusted".to_string(),
            ));
        }

        match auth {
            crate::adapters::ssh::manager::ConnectAuth::Password { password } => {
                let result = handle
                    .authenticate_password(host.username.clone(), password.clone())
                    .await
                    .map_err(|_| SftpError::NotAuthenticated)?;
                if !result.success() {
                    return Err(SftpError::NotAuthenticated);
                }
            }
            _ => {
                // SFTP 首版支持密码；其余方式诚实标记不假装支持。
                return Err(SftpError::Protocol(
                    "this SFTP session type requires password auth in this build".to_string(),
                ));
            }
        }
        let channel = handle
            .channel_open_session()
            .await
            .map_err(|_| SftpError::ConnectFailed)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|_| SftpError::ConnectFailed)?;
        let sftp = SftpSession::new(channel.into_stream())
            .await
            .map_err(|_| SftpError::ConnectFailed)?;
        let root_bytes = sftp
            .canonicalize(".")
            .await
            .map_err(|_| SftpError::ConnectFailed)?;
        let root = String::from_utf8_lossy(root_bytes.as_bytes()).to_string();

        let session_id = format!(
            "sftp-{}-{}",
            now_secs(),
            self.next_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let connection = Arc::new(SftpConnection {
            session_id: session_id.clone(),
            host_id: host.id.clone(),
            list: std::sync::Mutex::new(SftpListState::new(root)),
            sftp: AsyncMutex::new(sftp),
        });
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(session_id.clone(), connection);
        Ok(session_id)
    }

    /// 供命令层访问底层连接（上传/下载文件 I/O）。
    pub fn connection_for(&self, session_id: &str) -> Result<Arc<SftpConnection>, SftpError> {
        self.connection(session_id)
    }

    fn connection(&self, session_id: &str) -> Result<Arc<SftpConnection>, SftpError> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session_id)
            .cloned()
            .ok_or(SftpError::SessionNotFound)
    }

    /// 列目录（只读当前目录，不递归；RT-10-01/06）。
    pub async fn list_dir(
        &self,
        session_id: &str,
        path: &str,
        show_hidden: bool,
    ) -> Result<(String, Vec<SftpEntry>), SftpError> {
        let connection = self.connection(session_id)?;
        let current = connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current_path
            .clone();
        let normalized = normalize_remote_path(&current, path)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let sftp = connection.sftp.lock().await;
        let read = timeout(IO_TIMEOUT, sftp.read_dir(&normalized))
            .await
            .map_err(|_| SftpError::IoTimeout)?
            .map_err(|error| map_sftp_error(&error))?;
        drop(sftp);
        let mut entries = Vec::new();
        for entry in read {
            let metadata = entry.metadata();
            let name = entry.file_name().to_string();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            entries.push(entry_from_dir_entry(
                name,
                entry.file_type(),
                metadata.size,
                metadata.mtime,
                metadata.permissions,
            ));
        }
        connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .apply_entries(&normalized, entries);
        let list = connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok((list.current_path.clone(), list.entries.clone()))
    }

    /// 创建单级目录（RT-10-02）：只接受单个目录名。
    pub async fn mkdir(&self, session_id: &str, name: &str) -> Result<String, SftpError> {
        let connection = self.connection(session_id)?;
        connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ensure_not_stale()
            .map_err(sftp_wrap)?;
        validate_single_component(name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let current = connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current_path
            .clone();
        let path = normalize_remote_path(&current, name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let sftp = connection.sftp.lock().await;
        timeout(IO_TIMEOUT, sftp.create_dir(&path))
            .await
            .map_err(|_| SftpError::IoTimeout)?
            .map_err(|error| map_sftp_error(&error))?;
        Ok(path)
    }

    /// 重命名（写前重校验目标存在性，RT-10-14）。
    pub async fn rename(
        &self,
        session_id: &str,
        old_name: &str,
        new_name: &str,
    ) -> Result<(String, String), SftpError> {
        let connection = self.connection(session_id)?;
        connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ensure_not_stale()
            .map_err(sftp_wrap)?;
        validate_single_component(old_name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        validate_single_component(new_name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let base = connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current_path
            .clone();
        let old_path = normalize_remote_path(&base, old_name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let new_path = normalize_remote_path(&base, new_name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let sftp = connection.sftp.lock().await;
        if sftp.try_exists(&new_path).await.unwrap_or(true) {
            return Err(SftpError::TargetChanged);
        }
        timeout(IO_TIMEOUT, sftp.rename(&old_path, &new_path))
            .await
            .map_err(|_| SftpError::IoTimeout)?
            .map_err(|error| map_sftp_error(&error))?;
        Ok((old_path, new_path))
    }

    /// 删除文件或空目录（写前重校验存在性，RT-10-14）。
    pub async fn delete(
        &self,
        session_id: &str,
        name: &str,
        is_dir: bool,
    ) -> Result<String, SftpError> {
        let connection = self.connection(session_id)?;
        connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ensure_not_stale()
            .map_err(sftp_wrap)?;
        validate_single_component(name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let current = connection
            .list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current_path
            .clone();
        let path = normalize_remote_path(&current, name)
            .map_err(|error| SftpError::PathInvalid(error.to_string()))?;
        let sftp = connection.sftp.lock().await;
        if !sftp.try_exists(&path).await.unwrap_or(false) {
            return Err(SftpError::NoSuchFile);
        }
        if is_dir {
            timeout(IO_TIMEOUT, sftp.remove_dir(&path))
                .await
                .map_err(|_| SftpError::IoTimeout)?
                .map_err(|error| map_sftp_error(&error))?;
        } else {
            timeout(IO_TIMEOUT, sftp.remove_file(&path))
                .await
                .map_err(|_| SftpError::IoTimeout)?
                .map_err(|error| map_sftp_error(&error))?;
        }
        Ok(path)
    }

    /// 入队上传任务（阶段 8 调度；实际 I/O 由 worker 执行）。
    pub fn enqueue_upload(
        &self,
        session_id: &str,
        host_id: &str,
        remote_path: &str,
        local_path: String,
    ) -> Result<String, SftpError> {
        let journal_local_path = local_path.clone();
        let id = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .enqueue(
                host_id,
                SftpTaskKind::Upload,
                remote_path,
                Some(local_path),
                None,
            )
            .map_err(queue_err)?;
        self.bind_task(&id, session_id);
        if let Some(journal) = &self.journal {
            journal.add(InflightTransfer {
                task_id: id.clone(),
                kind: "upload".to_string(),
                host_id: host_id.to_string(),
                session_id: Some(session_id.to_string()),
                remote_path: remote_path.to_string(),
                local_path: Some(journal_local_path),
                phase: "queued".to_string(),
            });
        }
        Ok(id)
    }

    /// 入队下载任务。
    pub fn enqueue_download(
        &self,
        session_id: &str,
        host_id: &str,
        remote_path: &str,
        local_path: String,
    ) -> Result<String, SftpError> {
        let journal_local_path = local_path.clone();
        let id = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .enqueue(
                host_id,
                SftpTaskKind::Download,
                remote_path,
                Some(local_path),
                None,
            )
            .map_err(queue_err)?;
        self.bind_task(&id, session_id);
        if let Some(journal) = &self.journal {
            journal.add(InflightTransfer {
                task_id: id.clone(),
                kind: "download".to_string(),
                host_id: host_id.to_string(),
                session_id: Some(session_id.to_string()),
                remote_path: remote_path.to_string(),
                local_path: Some(journal_local_path),
                phase: "queued".to_string(),
            });
        }
        Ok(id)
    }

    /// 绑定任务到会话并预置取消令牌。
    fn bind_task(&self, task_id: &str, session_id: &str) {
        let _ = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .bind_session(task_id, session_id);
        self.transfer_tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(
                task_id.to_string(),
                super::transfer::TransferCancelToken::default(),
            );
    }

    /// 取消任务：置位令牌（worker 协作式停止）+ 队列状态机变更。
    pub fn cancel_task(&self, task_id: &str) -> Result<(), SftpError> {
        if let Some(token) = self
            .transfer_tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(task_id)
        {
            token.cancel();
        }
        let result = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .cancel(task_id)
            .map_err(|_| SftpError::Protocol("cancel transition".to_string()));
        // 无论队列状态转换是否成功，都要清理 journal 条目：取消后不得在下次
        // 启动被误报为"未完成传输"（RT-11-15）。
        self.journal_remove(task_id);
        result
    }

    /// 任务列表快照（序列化给前端）。
    pub fn task_list(&self) -> Vec<crate::domain::sftp_queue::SftpTask> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .list()
            .into_iter()
            .cloned()
            .collect()
    }
}

fn queue_err(error: QueueError) -> SftpError {
    match error {
        QueueError::QueueFull => SftpError::QueueFull,
        _ => SftpError::Protocol("enqueue".to_string()),
    }
}

fn sftp_wrap(error: crate::storage::error::StorageError) -> SftpError {
    if let crate::storage::error::StorageError::Validation(field) = &error {
        if field == "sftp_stale_list" {
            return SftpError::StaleList;
        }
    }
    SftpError::Protocol("validation".to_string())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
