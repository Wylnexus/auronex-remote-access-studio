//! SSH session IPC commands (PRD §6 / stage 4 transport).
//!
//! Commands validate inputs, delegate to `SshManager`, and return typed
//! errors with a stable `code` so the UI can distinguish a host-key prompt
//! or an auth block from a generic failure. Secrets (password, passphrase,
//! key contents) pass through only as command arguments, are never echoed in
//! errors or events, and are never persisted here.

use std::sync::Arc;

use tauri::{Emitter, State};

use crate::app::state::AppState;
use auronex_core::adapters::ssh::{
    ConnectAuth, SessionEventSink, SshError, SshEvent, TerminalCapabilities,
};
use auronex_core::storage::{Database, Host, HostRepository};

/// Tauri event name for connection events (output, state, prompts).
pub const SSH_EVENT: &str = "ssh://event";

/// Forwards manager events to the frontend. Output chunks are base64 so
/// arbitrary terminal bytes survive JSON transport unchanged.
pub struct TauriEventSink {
    app: tauri::AppHandle,
}

impl TauriEventSink {
    pub fn new(app: tauri::AppHandle) -> Self {
        TauriEventSink { app }
    }
}

impl SessionEventSink for TauriEventSink {
    fn emit(&self, event: SshEvent) {
        let _ = self.app.emit(SSH_EVENT, event);
    }
}

/// Host-key details attached to a `host_key_unknown` / `host_key_changed`
/// error so the UI can show the exact fingerprint(s) to confirm.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyDetails {
    pub address: String,
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_algorithm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_fingerprint: Option<String>,
}

/// Safe, typed command error. No secret-bearing field exists.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SshCommandError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_key: Option<Box<HostKeyDetails>>,
}

impl SshCommandError {
    fn from_error(error: SshError, host: Option<&Host>) -> Self {
        let host_key = match &error {
            SshError::HostKeyUnknown {
                algorithm,
                fingerprint,
            } => host
                .map(|host| HostKeyDetails {
                    address: host.address.clone(),
                    port: host.port,
                    algorithm: Some(algorithm.clone()),
                    fingerprint: Some(fingerprint.clone()),
                    stored_algorithm: None,
                    stored_fingerprint: None,
                })
                .map(Box::new),
            SshError::HostKeyChanged {
                stored_algorithm,
                stored_fingerprint,
                presented_algorithm,
                presented_fingerprint,
            } => host
                .map(|host| HostKeyDetails {
                    address: host.address.clone(),
                    port: host.port,
                    algorithm: Some(presented_algorithm.clone()),
                    fingerprint: Some(presented_fingerprint.clone()),
                    stored_algorithm: Some(stored_algorithm.clone()),
                    stored_fingerprint: Some(stored_fingerprint.clone()),
                })
                .map(Box::new),
            _ => None,
        };
        SshCommandError {
            code: error.code().to_string(),
            message: error.message(),
            host_key,
        }
    }
}

/// 数据库不可用时的统一错误：恢复模式下业务命令必须拒绝，不暴露路径或细节。
fn database_unavailable_error() -> SshCommandError {
    SshCommandError {
        code: "database_unavailable".to_string(),
        message: "本地数据库暂不可用，请先在恢复界面处理".to_string(),
        host_key: None,
    }
}

/// 校验数据库可用性（RT-11-16）；不可用时仅记录错误码并返回稳定错误。
fn require_db(state: &AppState) -> Result<Arc<Database>, SshCommandError> {
    match state.require_db() {
        Ok(db) => Ok(db),
        Err(code) => {
            state.runtime.record("ssh", "failed", code);
            Err(database_unavailable_error())
        }
    }
}

/// Connects to a stored host and opens an interactive shell. Returns the
/// new session id. The password/passphrase (if any) is used only for this
/// handshake.
#[tauri::command(rename_all = "camelCase")]
pub async fn ssh_connect(
    state: State<'_, AppState>,
    host_id: String,
    auth: ConnectAuth,
    cols: u32,
    rows: u32,
    colors_256: Option<bool>,
    use_saved_password: Option<bool>,
) -> Result<String, SshCommandError> {
    ssh_connect_for_state(
        &state,
        host_id,
        auth,
        cols,
        rows,
        colors_256,
        use_saved_password.unwrap_or(false),
    )
    .await
}

/// `ssh_connect` 的实现：数据库守卫 + 已保存/本次运行密码复用 + 连接 +
/// 仅错误码日志。密码可来自用户明确保存的本机加密文件或本次运行内存缓存
/// （不使用系统钥匙串，不写日志）。认证失败时清除过期密码。
#[allow(clippy::too_many_arguments)]
async fn ssh_connect_for_state(
    state: &AppState,
    host_id: String,
    auth: ConnectAuth,
    cols: u32,
    rows: u32,
    colors_256: Option<bool>,
    use_saved_password: bool,
) -> Result<String, SshCommandError> {
    let ssh = Arc::clone(&state.ssh);
    // 恢复模式下数据库不可用：拒绝连接，避免把占位库当作真实主机数据。
    let db = require_db(state)?;
    let host = HostRepository::new(&db).get(&host_id).ok().flatten();
    let mut auth = auth;
    if use_saved_password {
        match state.resolved_password(&host_id) {
            Some(password) => {
                auth = ConnectAuth::Password { password };
            }
            None => {
                let mapped = SshCommandError {
                    code: "no_saved_password".to_string(),
                    message: "尚未保存该主机密码，请输入密码连接".to_string(),
                    host_key: None,
                };
                state.runtime.record("ssh", "failed", &mapped.code);
                return Err(mapped);
            }
        }
    }
    let capabilities = TerminalCapabilities {
        colors_256: colors_256.unwrap_or(true),
    };
    match ssh.connect(&host_id, &auth, cols, rows, capabilities).await {
        Ok(session_id) => {
            // 连接成功：记住密码供本次运行的重连/刷新复用（仅内存）。
            if let ConnectAuth::Password { password } = &auth {
                if !password.is_empty() {
                    state.remember_session_password(&host_id, password);
                }
            }
            Ok(session_id)
        }
        Err(error) => {
            // 认证失败：清除会话密码；若本次使用的是已保存密码，一并清除，
            // 避免继续用过期密码自动重连。
            if matches!(
                error,
                auronex_core::adapters::ssh::SshError::AuthenticationFailed { .. }
                    | auronex_core::adapters::ssh::SshError::AuthBlocked { .. }
            ) {
                if use_saved_password {
                    let _ = state.forget_saved_password(&host_id);
                } else {
                    state.forget_session_password(&host_id);
                }
            }
            let mapped = SshCommandError::from_error(error, host.as_ref());
            // 仅记录稳定错误码；不记录消息、密码、路径或终端内容。
            state.runtime.record("ssh", "failed", &mapped.code);
            Err(mapped)
        }
    }
}

/// 测试 SSH 连接（表单“测试连接”按钮）：直接向服务 IP/端口发起一次性 SSH
/// 握手与凭据认证，认证成功即断开；不要求先信任主机指纹、不读写 `known_hosts`、
/// 不保留活动会话、不写入终端/历史，仅返回成功或稳定错误码。
/// 正常连接的主机密钥门禁仍由 `ssh_connect` 严格执行。
#[tauri::command(rename_all = "camelCase")]
pub async fn ssh_test_connection(
    state: State<'_, AppState>,
    host_id: String,
    auth: ConnectAuth,
    use_saved_password: Option<bool>,
) -> Result<(), SshCommandError> {
    let db = require_db(&state)?;
    let host = HostRepository::new(&db).get(&host_id).ok().flatten();
    let auth = if use_saved_password.unwrap_or(false) {
        match state.resolved_password(&host_id) {
            Some(password) => ConnectAuth::Password { password },
            None => {
                let mapped = SshCommandError {
                    code: "no_saved_password".to_string(),
                    message: "尚未保存该主机密码，请输入密码测试".to_string(),
                    host_key: None,
                };
                state.runtime.record("ssh", "failed", &mapped.code);
                return Err(mapped);
            }
        }
    } else {
        auth
    };
    match state.ssh.test_connection(&host_id, &auth).await {
        Ok(()) => Ok(()),
        Err(error) => {
            let mapped = SshCommandError::from_error(error, host.as_ref());
            state.runtime.record("ssh", "failed", &mapped.code);
            Err(mapped)
        }
    }
}

/// 查询交互式 shell 的当前工作目录（同一 SSH 连接的只读 exec 通道；
/// 无法确定时返回 null）。供拖拽上传到终端当前目录使用。
#[tauri::command(rename_all = "camelCase")]
pub async fn ssh_current_dir(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<String>, SshCommandError> {
    state
        .ssh
        .current_dir(&session_id)
        .await
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// 采样远端主机资源指标（CPU/内存/磁盘/网络/负载/终端 cwd/延迟）。
/// 轮询失败不写日志（会话结束属正常情况），返回稳定错误码。
#[tauri::command(rename_all = "camelCase")]
pub async fn ssh_metrics(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<auronex_core::adapters::ssh::HostMetricsSample, SshCommandError> {
    state
        .ssh
        .sample_metrics(&session_id)
        .await
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Sends UTF-8 keyboard/paste text to a connected session. Input after the
/// session ended is refused, never queued for replay.
#[tauri::command(rename_all = "camelCase")]
pub fn ssh_send_input(
    state: State<'_, AppState>,
    session_id: String,
    data: String,
) -> Result<(), SshCommandError> {
    state
        .ssh
        .send_input(&session_id, data.into_bytes())
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Updates the remote PTY size after a terminal resize.
#[tauri::command(rename_all = "camelCase")]
pub fn ssh_resize(
    state: State<'_, AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> Result<(), SshCommandError> {
    state
        .ssh
        .resize(&session_id, cols, rows)
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Closes a session (user action). The UI must start a new session to
/// reconnect; nothing reconnects automatically.
#[tauri::command(rename_all = "camelCase")]
pub fn ssh_disconnect(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), SshCommandError> {
    state
        .ssh
        .disconnect(&session_id)
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Delivers answers to a keyboard-interactive/MFA prompt.
#[tauri::command(rename_all = "camelCase")]
pub fn ssh_auth_respond(
    state: State<'_, AppState>,
    session_id: String,
    responses: Vec<String>,
) -> Result<(), SshCommandError> {
    state
        .ssh
        .respond_auth_prompt(&session_id, responses)
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Confirms an unknown host key after the user saw its fingerprint. The
/// value must match the key that was actually presented; the UI cannot
/// pin an arbitrary fingerprint.
#[tauri::command(rename_all = "camelCase")]
pub fn host_key_trust(
    state: State<'_, AppState>,
    address: String,
    port: u16,
    algorithm: String,
    fingerprint: String,
) -> Result<(), SshCommandError> {
    host_key_trust_for_state(&state, address, port, algorithm, fingerprint)
}

fn host_key_trust_for_state(
    state: &AppState,
    address: String,
    port: u16,
    algorithm: String,
    fingerprint: String,
) -> Result<(), SshCommandError> {
    require_db(state)?;
    match state
        .ssh
        .trust_host_key(&address, port, &algorithm, &fingerprint)
    {
        Ok(()) => Ok(()),
        Err(error) => {
            let mapped = SshCommandError::from_error(error, None);
            state.runtime.record("ssh", "failed", &mapped.code);
            Err(mapped)
        }
    }
}

/// Forgets a pinned host key (explicit action after a key change). The
/// next connection will treat the host as unknown and ask for confirmation.
#[tauri::command(rename_all = "camelCase")]
pub fn host_key_forget(
    state: State<'_, AppState>,
    address: String,
    port: u16,
) -> Result<(), SshCommandError> {
    host_key_forget_for_state(&state, address, port)
}

fn host_key_forget_for_state(
    state: &AppState,
    address: String,
    port: u16,
) -> Result<(), SshCommandError> {
    require_db(state)?;
    match state.ssh.forget_host_key(&address, port) {
        Ok(()) => Ok(()),
        Err(error) => {
            let mapped = SshCommandError::from_error(error, None);
            state.runtime.record("ssh", "failed", &mapped.code);
            Err(mapped)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auronex_core::adapters::ssh::SshError;

    fn host() -> Host {
        Host {
            id: "h-1".to_string(),
            name: "Box".to_string(),
            group_id: None,
            address: "192.0.2.5".to_string(),
            port: 2222,
            username: "deploy".to_string(),
            tags_json: "[]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at: 1,
        }
    }

    #[test]
    fn host_key_unknown_error_carries_the_presented_fingerprint() {
        let error = SshError::HostKeyUnknown {
            algorithm: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:abc".to_string(),
        };
        let mapped = SshCommandError::from_error(error, Some(&host()));
        assert_eq!(mapped.code, "host_key_unknown");
        let details = mapped.host_key.expect("host key details");
        assert_eq!(details.address, "192.0.2.5");
        assert_eq!(details.port, 2222);
        assert_eq!(details.algorithm.as_deref(), Some("ssh-ed25519"));
        assert_eq!(details.fingerprint.as_deref(), Some("SHA256:abc"));
        assert!(details.stored_fingerprint.is_none());
    }

    #[test]
    fn host_key_changed_error_carries_both_fingerprints() {
        let error = SshError::HostKeyChanged {
            stored_algorithm: "ssh-ed25519".to_string(),
            stored_fingerprint: "SHA256:old".to_string(),
            presented_algorithm: "ssh-ed25519".to_string(),
            presented_fingerprint: "SHA256:new".to_string(),
        };
        let mapped = SshCommandError::from_error(error, Some(&host()));
        assert_eq!(mapped.code, "host_key_changed");
        let details = mapped.host_key.expect("details");
        assert_eq!(details.fingerprint.as_deref(), Some("SHA256:new"));
        assert_eq!(details.stored_fingerprint.as_deref(), Some("SHA256:old"));
    }

    #[test]
    fn errors_never_contain_secret_arguments() {
        // The error mapping is built from fixed messages and enum fields;
        // ensure no structured error can carry a password-like value.
        let errors = [
            SshError::HostNotFound,
            SshError::SessionNotFound,
            SshError::ConnectFailed,
            SshError::Timeout,
            SshError::AuthenticationFailed {
                remaining_attempts: 4,
            },
            SshError::AuthBlocked {
                message: "wait".to_string(),
            },
            SshError::KeyLoadFailed,
            SshError::AgentUnavailable,
            SshError::InputQueueFull,
            SshError::SessionEnded,
            SshError::Protocol,
        ];
        for error in errors {
            let mapped = SshCommandError::from_error(error, None);
            let json = serde_json::to_string(&mapped).expect("serialize");
            for forbidden in ["password", "passphrase", "PRIVATE KEY", "secret"] {
                assert!(
                    !json.to_lowercase().contains(&forbidden.to_lowercase()),
                    "{forbidden} leaked in {json}"
                );
            }
            assert!(mapped.host_key.is_none());
        }
    }

    #[test]
    fn connect_auth_deserializes_from_frontend_shape_and_hides_secrets_in_debug() {
        let password: ConnectAuth =
            serde_json::from_str(r#"{"method":"password","password":"hunter2"}"#)
                .expect("password auth");
        let debug = format!("{password:?}");
        assert!(!debug.contains("hunter2"), "Debug leaks password: {debug}");
        assert!(debug.contains("redacted"), "{debug}");

        let key: ConnectAuth = serde_json::from_str(
            r#"{"method":"key_reference","keyPath":"/home/u/.ssh/id_ed25519","passphrase":"s3cret"}"#,
        )
        .expect("key auth");
        let debug = format!("{key:?}");
        assert!(!debug.contains("s3cret"));
        assert!(!debug.contains("id_ed25519"));

        for shape in [
            r#"{"method":"agent"}"#,
            r#"{"method":"keyboard_interactive"}"#,
        ] {
            serde_json::from_str::<ConnectAuth>(shape).expect("auth variant");
        }
        assert!(
            serde_json::from_str::<ConnectAuth>(r#"{"method":"magic"}"#).is_err(),
            "unknown method refused"
        );
    }

    #[test]
    fn manager_constructor_accepts_in_memory_db_and_null_sink() {
        // Compile-time/type sanity for the app composition root.
        let db = Arc::new(auronex_core::storage::Database::open_in_memory().expect("db"));
        let _manager = auronex_core::adapters::ssh::SshManager::new(
            db,
            Arc::new(auronex_core::adapters::ssh::NullEventSink),
        );
    }

    #[test]
    fn database_unavailable_error_is_stable_and_leaks_nothing() {
        let error = database_unavailable_error();
        assert_eq!(error.code, "database_unavailable");
        assert_eq!(error.message, "本地数据库暂不可用，请先在恢复界面处理");
        assert!(error.host_key.is_none());
        let json = serde_json::to_string(&error).expect("serialize");
        assert!(!json.contains('/'), "no paths in error: {json}");
        for forbidden in ["password", "passphrase", "secret", "PRIVATE KEY"] {
            assert!(!json.contains(forbidden), "{forbidden} in {json}");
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
            "auronex-ssh-commands-{}-{}-{}",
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
    async fn ssh_connect_guard_refuses_when_database_unavailable_and_logs_code_only() {
        let state = test_state("guard", false);
        let auth = ConnectAuth::Password {
            password: "hunter2-guard-secret".to_string(),
        };
        let error = ssh_connect_for_state(&state, "h-1".to_string(), auth, 80, 24, None, false)
            .await
            .expect_err("guard must refuse when database is unavailable");
        assert_eq!(error.code, "database_unavailable");
        assert_eq!(error.message, "本地数据库暂不可用，请先在恢复界面处理");
        let logged = log_text(&state);
        assert!(
            logged.contains("category=ssh result=failed error_code=database_unavailable"),
            "log: {logged}"
        );
        assert!(!logged.contains("hunter2-guard-secret"), "log: {logged}");
        assert!(!logged.contains("/Users/"), "log: {logged}");
        let _ = std::fs::remove_dir_all(&state.runtime.paths.data_dir);
    }

    #[tokio::test]
    async fn ssh_connect_failure_logs_only_stable_error_code() {
        let state = test_state("connect-fail", true);
        let auth = ConnectAuth::Password {
            password: "hunter2-secret".to_string(),
        };
        let error = ssh_connect_for_state(
            &state,
            "missing-host".to_string(),
            auth,
            80,
            24,
            None,
            false,
        )
        .await
        .expect_err("unknown host must fail before any network I/O");
        assert_eq!(error.code, "host_not_found");
        assert!(error.host_key.is_none());
        let logged = log_text(&state);
        assert!(
            logged.contains("category=ssh result=failed error_code=host_not_found"),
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

    #[test]
    fn host_key_commands_guard_when_database_unavailable() {
        let state = test_state("hostkey-guard", false);
        let trust = host_key_trust_for_state(
            &state,
            "10.0.0.1".to_string(),
            22,
            "ssh-ed25519".to_string(),
            "SHA256:secret-fingerprint".to_string(),
        )
        .expect_err("trust guard");
        assert_eq!(trust.code, "database_unavailable");
        assert!(trust.host_key.is_none());
        let forget = host_key_forget_for_state(&state, "10.0.0.1".to_string(), 22)
            .expect_err("forget guard");
        assert_eq!(forget.code, "database_unavailable");
        let logged = log_text(&state);
        assert_eq!(
            logged
                .matches("category=ssh result=failed error_code=database_unavailable")
                .count(),
            2,
            "each guarded command must log only the error code: {logged}"
        );
        assert!(!logged.contains("SHA256:secret-fingerprint"));
        assert!(!logged.contains("10.0.0.1"));
        let _ = std::fs::remove_dir_all(&state.runtime.paths.data_dir);
    }
}
