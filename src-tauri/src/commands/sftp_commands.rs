//! SFTP IPC 命令（阶段 7/8 / PRD §10）。
//!
//! - 每会话独立 SFTP 连接（RT-10-01）；列表按会话隔离（RT-10-09）；
//! - stale 列表禁止写操作（RT-10-04）；写入/覆盖/重命名/删除前重新验证
//!   目标状态（RT-10-14）；不确定结果标记 unknown（RT-10-19）；
//! - 操作执行中防重复提交（RT-10-15）：同一会话的操作互斥（AsyncMutex）；
//! - 上传/下载经任务队列（并发上限 4，RT-10-16）。

use std::sync::Arc;

use russh_sftp::protocol::OpenFlags;
use tauri::{Emitter, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::adapters::sftp::manager::SftpError;
use crate::app::state::AppState;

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

/// 目录条目（与后端 SftpEntry 同形，camelCase）。
pub use crate::adapters::sftp::SftpEntry;

/// 连接 SFTP（独立于终端的 SSH 连接；首版仅密码认证）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_connect(
    state: State<'_, AppState>,
    host_id: String,
    password: String,
) -> Result<String, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    let auth = crate::adapters::ssh::manager::ConnectAuth::Password { password };
    sftp.connect(&host_id, &auth)
        .await
        .map_err(SftpCommandError::from)
}

/// 列目录（只读当前目录；showHidden 默认 false，RT-10-06）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_list_dir(
    state: State<'_, AppState>,
    session_id: String,
    path: Option<String>,
    show_hidden: Option<bool>,
) -> Result<SftpDirListing, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    let (current_path, entries) = sftp
        .list_dir(
            &session_id,
            path.as_deref().unwrap_or("."),
            show_hidden.unwrap_or(false),
        )
        .await
        .map_err(SftpCommandError::from)?;
    Ok(SftpDirListing {
        currentPath: current_path,
        entries,
        stale: false,
    })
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
    sftp.mkdir(&session_id, &name)
        .await
        .map_err(SftpCommandError::from)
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
    sftp.rename(&session_id, &old_name, &new_name)
        .await
        .map(|_| ())
        .map_err(SftpCommandError::from)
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
    sftp.delete(&session_id, &name, is_dir.unwrap_or(false))
        .await
        .map_err(SftpCommandError::from)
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
    let sftp = Arc::clone(&state.sftp);
    sftp.enqueue_upload(&session_id, &host_id, &remote_path, local_path)
        .map_err(Into::into)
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
    let sftp = Arc::clone(&state.sftp);
    sftp.enqueue_download(&session_id, &host_id, &remote_path, local_path)
        .map_err(Into::into)
}

/// 任务列表（阶段 8）。
#[tauri::command(rename_all = "camelCase")]
pub fn sftp_tasks(
    state: State<'_, AppState>,
) -> Result<Vec<crate::domain::sftp_queue::SftpTask>, SftpCommandError> {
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
    sftp.cancel_task(&task_id)
        .map_err(|error| SftpCommandError {
            code: error.code().to_string(),
            message: error.message(),
        })
}

/// 启动队列中下一个任务（前端轮询或在完成时调用；并发上限 4）。
#[tauri::command(rename_all = "camelCase")]
pub fn sftp_start_next(state: State<'_, AppState>) -> Result<Option<String>, SftpCommandError> {
    let sftp = Arc::clone(&state.sftp);
    let mut queue = sftp
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok(queue.start_next())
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
        crate::adapters::sftp::transfer::pump_queue(&sftp, &sftp.transfer_tokens, |event| {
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
        Err(error) => Err(SftpCommandError::from(error)),
    }
}

/// 直接上传小文件（不经队列；单次 IPC 完成，供小文件场景）。
/// 大文件必须走 sftp_upload 队列（RT-10-16）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_put_file(
    state: State<'_, AppState>,
    session_id: String,
    remote_path: String,
    content_base64: String,
) -> Result<u64, SftpCommandError> {
    use base64::Engine as _;
    let sftp = Arc::clone(&state.sftp);
    let content = base64::engine::general_purpose::STANDARD
        .decode(content_base64)
        .map_err(|_| SftpCommandError {
            code: "sftp_path_invalid".to_string(),
            message: "invalid base64 content".to_string(),
        })?;
    let connection = sftp
        .connection_for(&session_id)
        .map_err(SftpCommandError::from)?;
    let sftp_guard = connection.sftp.lock().await;
    let mut file = sftp_guard
        .open_with_flags(
            remote_path.as_str(),
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
        )
        .await
        .map_err(|error| map_client_error(&error))?;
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
    Ok(content.len() as u64)
}

/// 直接下载小文件（base64 返回；大文件走队列）。
#[tauri::command(rename_all = "camelCase")]
pub async fn sftp_get_file(
    state: State<'_, AppState>,
    session_id: String,
    remote_path: String,
) -> Result<String, SftpCommandError> {
    use base64::Engine as _;
    let sftp = Arc::clone(&state.sftp);
    let connection = sftp
        .connection_for(&session_id)
        .map_err(SftpCommandError::from)?;
    let sftp_guard = connection.sftp.lock().await;
    let mut file = sftp_guard
        .open(remote_path.as_str())
        .await
        .map_err(|error| map_client_error(&error))?;
    let mut content = Vec::new();
    file.read_to_end(&mut content)
        .await
        .map_err(|_| SftpCommandError {
            code: "sftp_protocol_error".to_string(),
            message: "read failed".to_string(),
        })?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&content))
}

fn map_client_error(error: &russh_sftp::client::error::Error) -> SftpCommandError {
    use russh_sftp::client::error::Error as E;
    let code = match error {
        E::Status(status) => match status.status_code {
            russh_sftp::protocol::StatusCode::NoSuchFile => "sftp_no_such_file",
            russh_sftp::protocol::StatusCode::PermissionDenied => "sftp_permission_denied",
            _ => "sftp_protocol_error",
        },
        _ => "sftp_protocol_error",
    };
    SftpCommandError {
        code: code.to_string(),
        message: code.replace('_', " "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::ssh::manager::ConnectAuth;
    use crate::domain::sftp_queue::SftpTaskStatus;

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
}
