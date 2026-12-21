//! SSH session IPC commands (PRD §6 / stage 4 transport).
//!
//! Commands validate inputs, delegate to `SshManager`, and return typed
//! errors with a stable `code` so the UI can distinguish a host-key prompt
//! or an auth block from a generic failure. Secrets (password, passphrase,
//! key contents) pass through only as command arguments, are never echoed in
//! errors or events, and are never persisted here.

use std::sync::Arc;

use tauri::{Emitter, State};

use crate::adapters::ssh::{
    ConnectAuth, SessionEventSink, SshError, SshEvent, TerminalCapabilities,
};
use crate::app::state::AppState;
use crate::storage::{Host, HostRepository};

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
) -> Result<String, SshCommandError> {
    let ssh = Arc::clone(&state.ssh);
    let db = Arc::clone(&state.db);
    let host = HostRepository::new(&db).get(&host_id).ok().flatten();
    let capabilities = TerminalCapabilities {
        colors_256: colors_256.unwrap_or(true),
    };
    match ssh.connect(&host_id, &auth, cols, rows, capabilities).await {
        Ok(session_id) => Ok(session_id),
        Err(error) => Err(SshCommandError::from_error(error, host.as_ref())),
    }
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
    state
        .ssh
        .trust_host_key(&address, port, &algorithm, &fingerprint)
        .map_err(|error| SshCommandError::from_error(error, None))
}

/// Forgets a pinned host key (explicit action after a key change). The
/// next connection will treat the host as unknown and ask for confirmation.
#[tauri::command(rename_all = "camelCase")]
pub fn host_key_forget(
    state: State<'_, AppState>,
    address: String,
    port: u16,
) -> Result<(), SshCommandError> {
    state
        .ssh
        .forget_host_key(&address, port)
        .map_err(|error| SshCommandError::from_error(error, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::ssh::SshError;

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
        let db = Arc::new(crate::storage::Database::open_in_memory().expect("db"));
        let _manager = crate::adapters::ssh::SshManager::new(
            db,
            Arc::new(crate::adapters::ssh::NullEventSink),
        );
    }
}
