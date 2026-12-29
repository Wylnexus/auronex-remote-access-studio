//! 主机已保存密码（本机加密存储，**不使用系统钥匙串**）命令与辅助函数。
//!
//! - 密码仅在用户明确勾选“保存密码”后写入应用数据目录内的加密文件
//!   （见 `app::credentials`），绝不写入数据库、日志、事件或 localStorage；
//! - 本机存储不可用/损坏时返回稳定错误，不存在明文回退；
//! - 错误消息固定为类别文案，不包含密码或底层错误详情；
//! - 正常 SSH/SFTP 连接与“测试连接”从本机已保存密码或本次运行内存缓存解析。

use tauri::State;

use crate::app::credentials::{CredentialStoreError, MAX_SAVED_PASSWORD_LEN};
use crate::app::state::AppState;
use crate::commands::host_commands::HostView;
use auronex_core::adapters::ssh::ConnectAuth;
use auronex_core::storage::{Database, Host, HostRepository};

/// 已保存密码命令错误（code + message，无秘密）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialCommandError {
    pub code: String,
    pub message: String,
}

impl CredentialCommandError {
    pub fn new(code: &str, message: &str) -> Self {
        CredentialCommandError {
            code: code.to_string(),
            message: message.to_string(),
        }
    }

    fn from_store(error: CredentialStoreError) -> Self {
        CredentialCommandError::new(error.code(), error.message())
    }

    fn database_unavailable() -> Self {
        CredentialCommandError::new(
            "database_unavailable",
            "本地数据库暂不可用，请先在恢复界面处理",
        )
    }
}

fn record_failure(state: &AppState, error: &CredentialCommandError) -> CredentialCommandError {
    state.runtime.record("credential", "failed", &error.code);
    error.clone()
}

fn require_db(state: &AppState) -> Result<std::sync::Arc<Database>, CredentialCommandError> {
    state
        .require_db()
        .map_err(|_| record_failure(state, &CredentialCommandError::database_unavailable()))
}

fn require_host(db: &Database, host_id: &str) -> Result<Host, CredentialCommandError> {
    HostRepository::new(db)
        .get(host_id)
        .map_err(|_| CredentialCommandError::new("storage_error", "读取主机失败"))?
        .ok_or_else(|| CredentialCommandError::new("unknown_host", "主机不存在或已被删除"))
}

/// 供 `ssh_connect`/`sftp_connect`/`ssh_test_connection` 解析可用于自动连接
/// 的密码：优先本机加密保存的密码，其次本次运行内存缓存。
pub fn resolve_remembered_password(
    state: &AppState,
    host_id: &str,
) -> Result<String, CredentialCommandError> {
    state.resolved_password(host_id).ok_or_else(|| {
        CredentialCommandError::new("no_saved_password", "尚未保存该主机密码，请输入密码连接")
    })
}

/// 解析为密码认证（未保存/不可用时返回稳定错误码，不记录密码）。
pub fn resolve_password_auth(
    state: &AppState,
    host_id: &str,
) -> Result<ConnectAuth, CredentialCommandError> {
    resolve_remembered_password(state, host_id).map(|password| ConnectAuth::Password { password })
}

/// 保存主机密码到本机加密文件，并返回更新后的主机视图（hasSavedPassword=true）。
#[tauri::command(rename_all = "camelCase")]
pub fn save_host_password(
    state: State<'_, AppState>,
    host_id: String,
    password: String,
) -> Result<HostView, CredentialCommandError> {
    if password.is_empty() || password.len() > MAX_SAVED_PASSWORD_LEN {
        return Err(record_failure(
            &state,
            &CredentialCommandError::from_store(CredentialStoreError::InvalidPassword),
        ));
    }
    let db = require_db(&state)?;
    let _host = require_host(&db, &host_id)?;
    state
        .remember_saved_password(&host_id, &password)
        .map_err(|error| record_failure(&state, &CredentialCommandError::from_store(error)))?;
    let host = require_host(&db, &host_id)?;
    Ok(HostView::build(&host, state.has_saved_password(&host_id)))
}

/// 清除主机已保存密码（本机加密文件 + 本次运行内存缓存）。
#[tauri::command(rename_all = "camelCase")]
pub fn delete_host_password(
    state: State<'_, AppState>,
    host_id: String,
) -> Result<HostView, CredentialCommandError> {
    let db = require_db(&state)?;
    let _host = require_host(&db, &host_id)?;
    state
        .forget_saved_password(&host_id)
        .map_err(|error| record_failure(&state, &CredentialCommandError::from_store(error)))?;
    let host = require_host(&db, &host_id)?;
    Ok(HostView::build(&host, state.has_saved_password(&host_id)))
}
