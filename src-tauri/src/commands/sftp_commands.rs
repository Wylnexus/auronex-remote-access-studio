//! SFTP IPC 命令（阶段 7/8 / PRD §10）。
//!
//! - 每会话独立 SFTP 连接（RT-10-01）；列表按会话隔离（RT-10-09）；
//! - stale 列表禁止写操作（RT-10-04）；写入/覆盖/重命名/删除前重新验证
//!   目标状态（RT-10-14）；不确定结果标记 unknown（RT-10-19）；
//! - 操作执行中防重复提交（RT-10-15）：同一会话的操作互斥（AsyncMutex）；
//! - 上传/下载经任务队列（并发上限 4，RT-10-16）。

use std::sync::Arc;

use base64::Engine as _;
use russh_sftp::protocol::OpenFlags;
use tauri::{Emitter, State};
use tokio::io::AsyncWriteExt;

use crate::app::state::AppState;
use crate::commands::credential_commands::{keychain_store, resolve_saved_connect_auth_cached};
use auronex_core::adapters::sftp::manager::SftpError;
use auronex_core::domain::transfer::partial_path;
use auronex_core::storage::HostRepository;

/// 命令错误：code + message，无秘密。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SftpCommandError {
    pub code: String,
    pub message: String,
}

impl From<SftpError> for SftpCommandError {
    fn from(error: SftpError) -> Self {
        SftpCommandError {
            code: error.code().to_string(),
            message: error.message(),
        }
    }
}

/// 数据库不可用时的统一错误：恢复模式下拒绝业务操作，不暴露路径或细节。
fn database_unavailable_error() -> SftpCommandError {
    SftpCommandError {
        code: "database_unavailable".to_string(),
        message: "本地数据库暂不可用，请先在恢复界面处理".to_string(),
    }
}

/// 校验数据库可用性（RT-11-16）；不可用时仅记录错误码。
fn require_db(state: &AppState) -> Result<(), SftpCommandError> {
    match state.require_db() {
        Ok(_) => Ok(()),
        Err(code) => {
            state.runtime.record("sftp", "failed", code);
            Err(database_unavailable_error())
        }
    }
}

/// 记录 SFTP 失败日志：仅写稳定错误码，不写路径、消息或凭据（RT-11-18）。
fn log_failure(state: &AppState, error: SftpCommandError) -> SftpCommandError {
    state.runtime.record("sftp", "failed", &error.code);
    error
}

/// 目录条目（与后端 SftpEntry 同形，camelCase）。
pub use auronex_core::adapters::sftp::SftpEntry;

/// 连接 SFTP（独立于终端的 SSH 连接；首版仅密码认证）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_connect(
    state: State<'_, AppState>,
    host_id: String,
    password: String,
    use_saved_password: Option<bool>,
) -> Result<String, SftpCommandError> {
    if use_saved_password.unwrap_or(false) {
        let db = state.require_db().map_err(|code| {
            state.runtime.record("sftp", "failed", code);
            database_unavailable_error()
        })?;
        let host = HostRepository::new(&db).get(&host_id).ok().flatten();
        let Some(host) = host else {
            return Err(log_failure(
                &state,
                SftpCommandError {
                    code: "host_not_found".to_string(),
                    message: "主机不存在".to_string(),
                },
            ));
        };
        let store = keychain_store().map_err(|error| {
            log_failure(
                &state,
                SftpCommandError {
                    code: error.code,
                    message: error.message,
                },
            )
        })?;
        let auth = resolve_saved_connect_auth_cached(&state, &store, &host).map_err(|error| {
            log_failure(
                &state,
                SftpCommandError {
                    code: error.code,
                    message: error.message,
                },
            )
        })?;
        let auronex_core::adapters::ssh::manager::ConnectAuth::Password { password } = auth else {
            return Err(log_failure(
                &state,
                SftpCommandError {
                    code: "authentication_failed".to_string(),
                    message: "已保存密码不可用".to_string(),
                },
            ));
        };
        return sftp_connect_for_state(&state, host_id, password).await;
    }
    sftp_connect_for_state(&state, host_id, password).await
}

async fn sftp_connect_for_state(
    state: &AppState,
    host_id: String,
    password: String,
) -> Result<String, SftpCommandError> {
    // 恢复模式下数据库不可用：拒绝连接（不把占位库当作真实主机数据）。
    require_db(state)?;
    let sftp = Arc::clone(&state.sftp);
    let auth = auronex_core::adapters::ssh::manager::ConnectAuth::Password { password };
    match sftp.connect(&host_id, &auth).await {
        Ok(session_id) => Ok(session_id),
        Err(error) => Err(log_failure(state, SftpCommandError::from(error))),
    }
}

/// 列目录（只读当前目录；showHidden 默认 false，RT-10-06）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_list_dir(
    state: State<'_, AppState>,
    session_id: String,
    path: Option<String>,
    show_hidden: Option<bool>,
) -> Result<SftpDirListing, SftpCommandError> {
    sftp_list_dir_for_state(&state, session_id, path, show_hidden).await
}

async fn sftp_list_dir_for_state(
    state: &AppState,
    session_id: String,
    path: Option<String>,
    show_hidden: Option<bool>,
) -> Result<SftpDirListing, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    let result = sftp
        .list_dir(
            &session_id,
            path.as_deref().unwrap_or("."),
            show_hidden.unwrap_or(false),
        )
        .await;
    match result {
        Ok((current_path, entries)) => Ok(SftpDirListing {
            currentPath: current_path,
            entries,
            stale: false,
        }),
        Err(error) => Err(log_failure(state, SftpCommandError::from(error))),
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpDirListing {
    #[allow(non_snake_case)]
    pub currentPath: String,
    pub entries: Vec<SftpEntry>,
    #[allow(non_snake_case)]
    pub stale: bool,
}

/// 创建单级目录（RT-10-02）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_mkdir(
    state: State<'_, AppState>,
    session_id: String,
    name: String,
) -> Result<String, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    match sftp.mkdir(&session_id, &name).await {
        Ok(path) => Ok(path),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 重命名（写前重校验目标，RT-10-14）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_rename(
    state: State<'_, AppState>,
    session_id: String,
    old_name: String,
    new_name: String,
) -> Result<(), SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    match sftp.rename(&session_id, &old_name, &new_name).await {
        Ok(_) => Ok(()),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 删除文件或空目录（写前重校验，RT-10-14）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_delete(
    state: State<'_, AppState>,
    session_id: String,
    name: String,
    is_dir: Option<bool>,
) -> Result<String, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    match sftp
        .delete(&session_id, &name, is_dir.unwrap_or(false))
        .await
    {
        Ok(path) => Ok(path),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 入队上传任务（阶段 8 队列，并发上限 4）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload(
    state: State<'_, AppState>,
    session_id: String,
    host_id: String,
    remote_path: String,
    local_path: String,
) -> Result<String, SftpCommandError> {
    // 恢复模式下无真实会话、也不应把任务写入未完成传输日志（RT-11-16）。
    require_db(&state)?;
    let sftp = Arc::clone(&state.sftp);
    match sftp.enqueue_upload(&session_id, &host_id, &remote_path, local_path) {
        Ok(task_id) => Ok(task_id),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 入队下载任务。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_download(
    state: State<'_, AppState>,
    session_id: String,
    host_id: String,
    remote_path: String,
    local_path: String,
) -> Result<String, SftpCommandError> {
    require_db(&state)?;
    let sftp = Arc::clone(&state.sftp);
    match sftp.enqueue_download(&session_id, &host_id, &remote_path, local_path) {
        Ok(task_id) => Ok(task_id),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 任务列表（阶段 8）。
#[tauri::command(rename_all = "camelCase")]
pub fn sftp_tasks(
    state: State<'_, AppState>,
) -> Result<Vec<auronex_core::domain::sftp_queue::SftpTask>, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    Ok(sftp.task_list())
}

/// 取消任务（RT-10-18）。
#[tauri::command(rename_all = "camelCase")]
pub fn sftp_cancel_task(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    match sftp.cancel_task(&task_id) {
        Ok(()) => Ok(()),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// SFTP 进度事件名（与 `ssh://event` 分离，前端分别订阅）。
pub const SFTP_EVENT: &str = "sftp://event";

/// 驱动队列执行传输任务：取出下一个 queued 任务、执行真实分块
/// 上传/下载、更新进度与终态，并向前端推送进度事件。
/// 前端可循环调用直到返回 None（队列空/并发满）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_pump(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<bool, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    let result =
        auronex_core::adapters::sftp::transfer::pump_queue(&sftp, &sftp.transfer_tokens, |event| {
            let _ = app.emit(SFTP_EVENT, event);
        })
        .await;
    match result {
        Ok(Some((task_id, status))) => {
            // 终态事件：前端据此刷新列表/提示。
            let _ = app.emit(
                SFTP_EVENT,
                serde_json::json!({
                    "taskId": task_id,
                    "status": status,
                    "type": "finished",
                }),
            );
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(error) => Err(log_failure(&state, SftpCommandError::from(error))),
    }
}

/// 上限：单次拖拽直传内容（base64 解码前 64 MiB），防止 IPC 载荷无界。
pub const MAX_INLINE_UPLOAD_BYTES: usize = 64 * 1024 * 1024;

/// 浏览器 DOM 拖放直传：`File` 内容以 base64 传给后端，直接写入远端当前目录。
///
/// - 不覆盖已有远端目标：目标已存在返回 `sftp_target_changed`（与队列上传语义一致）；
/// - 先写 `<目标>.auronex-part` 临时文件，写入成功后核对长度再原子改名；
/// - 校验/写入失败保留临时文件，绝不冒充完整文件；
/// - 错误只含稳定 code 与类别文案，不记录路径/内容。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_upload_bytes(
    state: State<'_, AppState>,
    session_id: String,
    host_id: String,
    remote_path: String,
    file_name: String,
    content_base64: String,
) -> Result<u64, SftpCommandError> {
    require_db(&state)?;
    sftp_upload_bytes_for_state(
        &state,
        session_id,
        host_id,
        remote_path,
        file_name,
        content_base64,
    )
    .await
}

async fn sftp_upload_bytes_for_state(
    state: &AppState,
    session_id: String,
    host_id: String,
    remote_path: String,
    file_name: String,
    content_base64: String,
) -> Result<u64, SftpCommandError> {
    match upload_bytes_inner(
        &state.sftp,
        &session_id,
        &host_id,
        &remote_path,
        &file_name,
        &content_base64,
    )
    .await
    {
        Ok(written) => Ok(written),
        Err(error) => Err(log_failure(state, error)),
    }
}

async fn upload_bytes_inner(
    sftp: &auronex_core::adapters::sftp::SftpManager,
    session_id: &str,
    host_id: &str,
    remote_path: &str,
    file_name: &str,
    content_base64: &str,
) -> Result<u64, SftpCommandError> {
    if !remote_path.starts_with('/') || remote_path.contains('\0') || file_name.trim().is_empty() {
        return Err(SftpCommandError {
            code: "sftp_path_invalid".to_string(),
            message: "invalid remote path".to_string(),
        });
    }
    let content = base64::engine::general_purpose::STANDARD
        .decode(content_base64)
        .map_err(|_| SftpCommandError {
            code: "sftp_path_invalid".to_string(),
            message: "invalid base64 content".to_string(),
        })?;
    if content.is_empty() || content.len() > MAX_INLINE_UPLOAD_BYTES {
        return Err(SftpCommandError {
            code: "sftp_path_invalid".to_string(),
            message: "content size out of range".to_string(),
        });
    }
    let connection = sftp
        .connection_for(session_id)
        .map_err(SftpCommandError::from)?;
    if connection.host_id != host_id {
        return Err(SftpCommandError::from(SftpError::HostNotFound));
    }
    let sftp_guard = connection.sftp.lock().await;
    // 不覆盖已有远端目标（RT-10-14/23）。
    if sftp_guard.try_exists(remote_path).await.unwrap_or(true) {
        return Err(SftpCommandError::from(SftpError::TargetChanged));
    }
    let remote_partial = partial_path(remote_path);
    if sftp_guard
        .try_exists(&remote_partial)
        .await
        .unwrap_or(false)
    {
        let _ = sftp_guard.remove_file(&remote_partial).await;
    }
    let mut file = sftp_guard
        .open_with_flags(
            remote_partial.as_str(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
        )
        .await
        .map_err(|error| {
            SftpCommandError::from(auronex_core::adapters::sftp::manager::map_sftp_error(
                &error,
            ))
        })?;
    file.write_all(&content)
        .await
        .map_err(|_| SftpCommandError {
            code: "sftp_protocol_error".to_string(),
            message: "write failed".to_string(),
        })?;
    file.flush().await.map_err(|_| SftpCommandError {
        code: "sftp_protocol_error".to_string(),
        message: "flush failed".to_string(),
    })?;
    file.shutdown().await.map_err(|_| SftpCommandError {
        code: "sftp_protocol_error".to_string(),
        message: "close failed".to_string(),
    })?;
    // 完整性校验：临时文件大小必须等于写入长度。
    let partial_size = sftp_guard
        .metadata(&remote_partial)
        .await
        .map_err(|_| SftpCommandError {
            code: "sftp_protocol_error".to_string(),
            message: "metadata failed".to_string(),
        })?
        .size
        .unwrap_or(0);
    if partial_size != content.len() as u64 {
        return Err(SftpCommandError {
            code: "sftp_integrity_failed".to_string(),
            message: "upload size mismatch".to_string(),
        });
    }
    sftp_guard
        .rename(remote_partial.as_str(), remote_path)
        .await
        .map_err(|error| {
            SftpCommandError::from(auronex_core::adapters::sftp::manager::map_sftp_error(
                &error,
            ))
        })?;
    Ok(content.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auronex_core::adapters::ssh::manager::ConnectAuth;
    use auronex_core::domain::sftp_queue::SftpTaskStatus;

    #[test]
    fn sftp_command_error_has_stable_codes() {
        let error: SftpCommandError = SftpError::StaleList.into();
        assert_eq!(error.code, "sftp_stale_list");
        assert!(error.message.contains("stale"));
        let error: SftpCommandError = SftpError::QueueFull.into();
        assert_eq!(error.code, "sftp_queue_full");
        let error: SftpCommandError = SftpError::TargetChanged.into();
        assert_eq!(error.code, "sftp_target_changed");
    }

    #[test]
    fn errors_never_contain_secrets() {
        for error in [
            SftpError::ConnectFailed,
            SftpError::NotAuthenticated,
            SftpError::StaleList,
            SftpError::IoTimeout,
            SftpError::QueueFull,
        ] {
            let mapped: SftpCommandError = error.into();
            let json = serde_json::to_string(&mapped).expect("serialize");
            assert!(!json.to_lowercase().contains("password"));
            assert!(!json.to_lowercase().contains("secret"));
        }
    }

    #[test]
    fn password_auth_shape_is_expected() {
        let auth = ConnectAuth::Password {
            password: "x".to_string(),
        };
        assert!(matches!(auth, ConnectAuth::Password { .. }));
    }

    #[test]
    fn task_status_serializes_snake_case_for_frontend() {
        assert_eq!(
            serde_json::to_string(&SftpTaskStatus::IntegrityFailed).unwrap(),
            "\"integrity_failed\""
        );
        assert_eq!(
            serde_json::to_string(&SftpTaskStatus::Queued).unwrap(),
            "\"queued\""
        );
    }

    #[test]
    fn database_unavailable_error_is_stable_and_leaks_nothing() {
        let error = database_unavailable_error();
        assert_eq!(error.code, "database_unavailable");
        assert_eq!(error.message, "本地数据库暂不可用，请先在恢复界面处理");
        let json = serde_json::to_string(&error).expect("serialize");
        assert!(!json.contains('/'), "no paths in error: {json}");
        for forbidden in ["password", "passphrase", "secret", "PRIVATE KEY"] {
            assert!(!json.contains(forbidden), "{forbidden} in {json}");
        }
    }

    #[test]
    fn sftp_failure_codes_are_stable_whitelist_tokens() {
        // 日志只写错误码；这些 code 必须是固定短标识，不含路径/空格/秘密。
        for error in [
            SftpError::HostNotFound,
            SftpError::SessionNotFound,
            SftpError::StaleList,
            SftpError::PathInvalid("x".to_string()),
            SftpError::TargetChanged,
            SftpError::NoSuchFile,
            SftpError::PermissionDenied,
            SftpError::IoTimeout,
            SftpError::ConnectFailed,
            SftpError::NotAuthenticated,
            SftpError::Protocol("x".to_string()),
            SftpError::QueueFull,
        ] {
            let mapped: SftpCommandError = error.into();
            assert!(!mapped.code.is_empty());
            assert!(mapped
                .code
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_'));
            assert!(!mapped.code.contains('/'));
        }
    }

    fn test_state(label: &str, db_available: bool) -> AppState {
        use auronex_core::adapters::sftp::SftpManager;
        use auronex_core::adapters::ssh::{NullEventSink, SshManager};
        use auronex_core::runtime::{AppRuntime, RuntimePaths};
        use auronex_core::storage::Database;
        use auronex_core::telemetry::log_store::{LocalLog, LogPolicy};
        use auronex_core::telemetry::startup::StartupReport;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-sftp-commands-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = RuntimePaths::from_data_dir(dir);
        let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
        let startup = StartupReport {
            db_available,
            db_failure_code: if db_available {
                None
            } else {
                Some("database_corrupt".to_string())
            },
            ..StartupReport::default()
        };
        let runtime = Arc::new(AppRuntime::new(paths, log, startup));
        let db = Arc::new(Database::open_placeholder().expect("placeholder db"));
        let ssh = Arc::new(SshManager::new(Arc::clone(&db), Arc::new(NullEventSink)));
        let sftp = Arc::new(SftpManager::new(Arc::clone(&db)));
        AppState::new(db, ssh, sftp, runtime)
    }

    fn log_text(state: &AppState) -> String {
        state.runtime.log.flush();
        state.runtime.log.read_view().lines.join("\n")
    }

    #[tokio::test]
    async fn sftp_connect_guard_refuses_when_database_unavailable_and_logs_code_only() {
        let state = test_state("guard", false);
        let error = sftp_connect_for_state(&state, "h-1".to_string(), "hunter2-guard".to_string())
            .await
            .expect_err("guard must refuse when database is unavailable");
        assert_eq!(error.code, "database_unavailable");
        assert_eq!(error.message, "本地数据库暂不可用，请先在恢复界面处理");
        let logged = log_text(&state);
        assert!(
            logged.contains("category=sftp result=failed error_code=database_unavailable"),
            "log: {logged}"
        );
        assert!(!logged.contains("hunter2-guard"), "log: {logged}");
        let _ = std::fs::remove_dir_all(&state.runtime.paths.data_dir);
    }

    #[tokio::test]
    async fn sftp_connect_failure_logs_only_error_code_not_password() {
        let state = test_state("connect-fail", true);
        let error = sftp_connect_for_state(
            &state,
            "missing-host".to_string(),
            "hunter2-secret".to_string(),
        )
        .await
        .expect_err("unknown host fails before any network I/O");
        assert_eq!(error.code, "host_not_found");
        let logged = log_text(&state);
        assert!(
            logged.contains("category=sftp result=failed error_code=host_not_found"),
            "log: {logged}"
        );
        for forbidden in ["hunter2-secret", "missing-host", "password", "/Users/"] {
            assert!(
                !logged.contains(forbidden),
                "{forbidden} leaked in: {logged}"
            );
        }
        let _ = std::fs::remove_dir_all(&state.runtime.paths.data_dir);
    }

    #[tokio::test]
    async fn list_error_logs_only_error_code_and_never_paths() {
        let state = test_state("ops-fail", true);
        let list_error = sftp_list_dir_for_state(
            &state,
            "missing-session".to_string(),
            Some("/srv/secret-dir".to_string()),
            None,
        )
        .await
        .expect_err("missing session");
        assert_eq!(list_error.code, "sftp_session_not_found");
        let logged = log_text(&state);
        assert_eq!(
            logged
                .matches("category=sftp result=failed error_code=sftp_session_not_found")
                .count(),
            1,
            "each failed command logs one code-only line: {logged}"
        );
        for forbidden in ["secret-dir", "missing-session", "/Users/"] {
            assert!(
                !logged.contains(forbidden),
                "{forbidden} leaked in: {logged}"
            );
        }
        let _ = std::fs::remove_dir_all(&state.runtime.paths.data_dir);
    }
}
