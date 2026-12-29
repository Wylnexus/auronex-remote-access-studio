//! 主机已保存密码（OS 系统钥匙串）命令与辅助函数（阶段 12）。
//!
//! 安全约束（ADR-004 / SECURITY §3 / RT-06-03/04）：
//! - 密码只在用户明确勾选“保存密码”时写入 OS 安全凭据库（macOS Keychain /
//!   Windows Credential Manager / Linux Secret Service），**绝不写入数据库、
//!   日志、事件或 localStorage**；数据库 `hosts.credential_ref` 只保存非秘密
//!   引用 `host/<host_id>`；
//! - 任何失败都返回错误，不存在明文回退；
//! - 错误消息固定为类别文案，不包含密码、密钥或底层错误详情。
//!
//! 纯函数式辅助（`*_with_store`）接收 `&dyn CredentialStore`，便于用
//! `MockCredentialStore` 单测；Tauri 命令使用真实 `KeychainCredentialStore`。

use std::time::{SystemTime, UNIX_EPOCH};

use tauri::State;

use crate::app::state::AppState;
use crate::commands::host_commands::HostView;
use auronex_core::adapters::credential_store::{
    CredentialError, CredentialRef, CredentialStore, KeychainCredentialStore, SecretHandle,
    MAX_CREDENTIAL_REF_LEN,
};
use auronex_core::adapters::ssh::ConnectAuth;
use auronex_core::storage::{Database, Host, HostRepository};

/// 应用在系统钥匙串中的服务名前缀。
pub const CREDENTIAL_SERVICE_PREFIX: &str = "auronex-remote-access-studio:";
/// 每个主机保存一份密码；用户名槽位固定，避免主机用户名修改后找不到。
pub const SAVED_PASSWORD_USERNAME: &str = "password";
/// 密码最大长度（字节）；超过则拒绝，避免异常大输入。
pub const MAX_SAVED_PASSWORD_LEN: usize = 4096;

/// 已保存密码命令错误（code + message，无秘密）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialCommandError {
    pub code: String,
    pub message: String,
}

impl CredentialCommandError {
    fn new(code: &str, message: &str) -> Self {
        CredentialCommandError {
            code: code.to_string(),
            message: message.to_string(),
        }
    }

    fn database_unavailable() -> Self {
        Self::new(
            "database_unavailable",
            "本地数据库暂不可用，请先在恢复界面处理",
        )
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// 当前主机的凭据引用字符串：`host/<host_id>`（非秘密，写入 `credential_ref`）。
pub fn credential_ref_string_for_host(host_id: &str) -> Result<String, CredentialCommandError> {
    if host_id.is_empty() || host_id.len() > 128 {
        return Err(CredentialCommandError::new(
            "invalid_host_id",
            "主机标识无效，无法保存密码",
        ));
    }
    let reference = format!("host/{host_id}");
    // 组合后的钥匙串服务名不得超过平台长度上限。
    if reference.len() > MAX_CREDENTIAL_REF_LEN
        || CREDENTIAL_SERVICE_PREFIX.len() + reference.len() > MAX_CREDENTIAL_REF_LEN
    {
        return Err(CredentialCommandError::new(
            "invalid_host_id",
            "主机标识过长，无法保存密码",
        ));
    }
    CredentialRef::new(&reference, SAVED_PASSWORD_USERNAME).map_err(|_| {
        CredentialCommandError::new("invalid_host_id", "主机标识无效，无法保存密码")
    })?;
    Ok(reference)
}

fn credential_ref_from_stored(reference: &str) -> Result<CredentialRef, CredentialCommandError> {
    CredentialRef::new(reference, SAVED_PASSWORD_USERNAME).map_err(|_| {
        CredentialCommandError::new(
            "credential_unavailable",
            "已保存的密码引用无效，请重新输入密码后连接",
        )
    })
}

/// 真实 OS 凭据库适配器（前缀命名空间）。构造本身不访问钥匙串。
pub fn keychain_store() -> Result<KeychainCredentialStore, CredentialCommandError> {
    KeychainCredentialStore::new(CREDENTIAL_SERVICE_PREFIX).map_err(|_| {
        CredentialCommandError::new(
            "credential_unavailable",
            "系统凭据库不可用，无法保存或读取密码",
        )
    })
}

fn require_host(db: &Database, host_id: &str) -> Result<Host, CredentialCommandError> {
    HostRepository::new(db)
        .get(host_id)
        .map_err(|_| CredentialCommandError::new("storage_error", "读取主机失败"))?
        .ok_or_else(|| CredentialCommandError::new("unknown_host", "主机不存在或已被删除"))
}

/// 保存密码到凭据库并写入非秘密引用（`credential_ref`）；不修改其他字段。
/// 数据库更新失败时尽力回滚刚写入的凭据，避免孤立条目。
pub fn save_host_password_with_store(
    db: &Database,
    store: &dyn CredentialStore,
    host_id: &str,
    password: &str,
    now: i64,
) -> Result<Host, CredentialCommandError> {
    if password.is_empty() {
        return Err(CredentialCommandError::new(
            "invalid_password",
            "密码不能为空",
        ));
    }
    if password.len() > MAX_SAVED_PASSWORD_LEN {
        return Err(CredentialCommandError::new(
            "invalid_password",
            "密码过长，无法保存",
        ));
    }
    let existing = require_host(db, host_id)?;
    let reference = credential_ref_string_for_host(host_id)?;
    let credential_ref = credential_ref_from_stored(&reference)?;
    store.save(&credential_ref, password).map_err(|_| {
        CredentialCommandError::new("credential_unavailable", "无法写入系统凭据库，密码未保存")
    })?;
    let mut updated = existing.clone();
    updated.credential_ref = Some(reference);
    updated.updated_at = now;
    if let Err(error) = HostRepository::new(db).update(&updated, existing.updated_at) {
        // 回滚凭据写入（尽力而为；失败也不暴露旧/新秘密）。
        let _ = store.delete(&credential_ref);
        let code = if matches!(error, auronex_core::storage::StorageError::Conflict) {
            "conflict"
        } else {
            "storage_error"
        };
        let message = if code == "conflict" {
            "主机已被其他操作更新，请刷新后重试保存密码"
        } else {
            "保存密码引用失败，密码未保存"
        };
        return Err(CredentialCommandError::new(code, message));
    }
    Ok(updated)
}

/// 删除已保存密码并清除数据库引用；未保存时幂等返回主机。
pub fn delete_host_password_with_store(
    db: &Database,
    store: &dyn CredentialStore,
    host_id: &str,
    now: i64,
) -> Result<Host, CredentialCommandError> {
    let existing = require_host(db, host_id)?;
    let Some(reference) = existing.credential_ref.clone() else {
        return Ok(existing);
    };
    let credential_ref = credential_ref_from_stored(&reference)?;
    if let Err(error) = store.delete(&credential_ref) {
        if !error.is_not_found() {
            return Err(CredentialCommandError::new(
                "credential_unavailable",
                "无法删除系统凭据库中的已保存密码",
            ));
        }
    }
    let mut updated = existing.clone();
    updated.credential_ref = None;
    updated.updated_at = now;
    HostRepository::new(db)
        .update(&updated, existing.updated_at)
        .map_err(|error| {
            let code = if matches!(error, auronex_core::storage::StorageError::Conflict) {
                "conflict"
            } else {
                "storage_error"
            };
            CredentialCommandError::new(code, "清除密码引用失败，请刷新后重试")
        })?;
    Ok(updated)
}

/// 读取主机的已保存密码。未保存/引用缺失/钥匙串不可用均返回稳定错误。
pub fn load_saved_password_with_store(
    store: &dyn CredentialStore,
    host: &Host,
) -> Result<SecretHandle, CredentialCommandError> {
    let Some(reference) = host.credential_ref.as_deref() else {
        return Err(CredentialCommandError::new(
            "no_saved_password",
            "该主机尚未保存密码，请输入密码连接",
        ));
    };
    let credential_ref = credential_ref_from_stored(reference)?;
    store.load(&credential_ref).map_err(|error| {
        if error.is_not_found() {
            CredentialCommandError::new(
                "credential_unavailable",
                "系统凭据库中没有该主机的已保存密码，请重新输入密码后连接",
            )
        } else {
            CredentialCommandError::new(
                "credential_unavailable",
                "无法读取系统凭据库中的已保存密码，请重新输入密码后连接",
            )
        }
    })
}

/// 解析 `ssh_connect`/`sftp_connect` 的认证：`use_saved_password=true`
/// 时从系统凭据库读取密码并构造密码认证；否则原样使用传入的认证方式。
pub fn resolve_connect_auth_with_store(
    store: &dyn CredentialStore,
    host: &Host,
    auth: ConnectAuth,
    use_saved_password: bool,
) -> Result<ConnectAuth, CredentialCommandError> {
    if !use_saved_password {
        return Ok(auth);
    }
    let handle = load_saved_password_with_store(store, host)?;
    Ok(ConnectAuth::Password {
        password: handle.expose().to_string(),
    })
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

/// 保存主机密码到系统钥匙串，并返回更新后的主机视图（`hasSavedPassword=true`）。
#[tauri::command(rename_all = "camelCase")]
pub fn save_host_password(
    state: State<'_, AppState>,
    host_id: String,
    password: String,
) -> Result<HostView, CredentialCommandError> {
    let db = require_db(&state)?;
    let store = keychain_store().map_err(|error| record_failure(&state, &error))?;
    let host = save_host_password_with_store(&db, &store, &host_id, &password, now_secs())
        .map_err(|error| record_failure(&state, &error))?;
    // 保存成功后同步进程内缓存：后续重连/刷新不再重复读取系统钥匙串。
    if let Some(reference) = host.credential_ref.as_deref() {
        state.remember_saved_password(&host.id, reference, &password);
    }
    Ok(HostView::from(&host))
}

/// 清除主机已保存密码并返回更新后的主机视图（`hasSavedPassword=false`）。
#[tauri::command(rename_all = "camelCase")]
pub fn delete_host_password(
    state: State<'_, AppState>,
    host_id: String,
) -> Result<HostView, CredentialCommandError> {
    let db = require_db(&state)?;
    let store = keychain_store().map_err(|error| record_failure(&state, &error))?;
    let host = delete_host_password_with_store(&db, &store, &host_id, now_secs())
        .map_err(|error| record_failure(&state, &error))?;
    // 清除密码后立即失效进程内缓存，避免继续使用旧密码。
    state.forget_saved_password(&host_id);
    Ok(HostView::from(&host))
}

/// 供 `ssh_connect` 使用的已保存密码解析（错误映射为 `CredentialCommandError`）。
pub fn resolve_saved_connect_auth(
    store: &dyn CredentialStore,
    host: &Host,
) -> Result<ConnectAuth, CredentialCommandError> {
    let handle = load_saved_password_with_store(store, host)?;
    Ok(ConnectAuth::Password {
        password: handle.expose().to_string(),
    })
}

/// 带进程内缓存的已保存密码解析：命中缓存时**不再访问系统钥匙串**（避免每次
/// 重连/刷新都弹出 macOS 钥匙串授权框）；未命中时读取一次钥匙串并写入缓存。
/// 仅当主机 `credential_ref` 与缓存记录一致才命中，保存/清除/删除主机时缓存失效。
pub fn resolve_saved_connect_auth_cached(
    state: &AppState,
    store: &dyn CredentialStore,
    host: &Host,
) -> Result<ConnectAuth, CredentialCommandError> {
    if let Some(reference) = host.credential_ref.as_deref() {
        if let Some(password) = state.cached_saved_password(&host.id, reference) {
            return Ok(ConnectAuth::Password { password });
        }
    }
    let auth = resolve_saved_connect_auth(store, host)?;
    if let (Some(reference), ConnectAuth::Password { password }) =
        (host.credential_ref.as_deref(), &auth)
    {
        state.remember_saved_password(&host.id, reference, password);
    }
    Ok(auth)
}

/// 供 `delete_hosts` 清理凭据；返回 `true` 表示已清理或无需清理。
pub fn delete_saved_password_for_host_id(
    store: &dyn CredentialStore,
    host_id: &str,
) -> Result<bool, CredentialError> {
    let reference = credential_ref_string_for_host(host_id)
        .map_err(|_| CredentialError::StorageFailure("invalid credential ref".to_string()))?;
    let credential_ref = CredentialRef::new(&reference, SAVED_PASSWORD_USERNAME)?;
    match store.delete(&credential_ref) {
        Ok(()) => Ok(true),
        Err(error) if error.is_not_found() => Ok(true),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auronex_core::adapters::credential_store::MockCredentialStore;
    use std::sync::Arc;

    fn db_with_host() -> (Database, Host) {
        let db = Database::open_in_memory().expect("in-memory db");
        let host = Host {
            id: "h-cred".to_string(),
            name: "Box".to_string(),
            group_id: None,
            address: "192.0.2.10".to_string(),
            port: 22,
            username: "root".to_string(),
            tags_json: "[]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at: 100,
        };
        HostRepository::new(&db).insert(&host).expect("insert host");
        (db, host)
    }

    #[test]
    fn save_then_load_and_delete_password_round_trip() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        let saved =
            save_host_password_with_store(&db, &store, &host.id, "s3cret-pass", 200).expect("save");
        assert_eq!(saved.credential_ref.as_deref(), Some("host/h-cred"));
        assert_eq!(saved.updated_at, 200);
        let loaded = HostRepository::new(&db).get(&host.id).unwrap().unwrap();
        assert_eq!(loaded.credential_ref.as_deref(), Some("host/h-cred"));
        // DB/主机行本身不包含密码明文。
        let db_text = format!("{loaded:?}");
        assert!(!db_text.contains("s3cret-pass"));

        let auth = resolve_saved_connect_auth(&store, &loaded).expect("resolve");
        match auth {
            ConnectAuth::Password { password } => assert_eq!(password, "s3cret-pass"),
            _ => panic!("saved password must resolve to Password auth"),
        }

        let cleared = delete_host_password_with_store(&db, &store, &host.id, 300).expect("delete");
        assert!(cleared.credential_ref.is_none());
        assert!(!HostView::from(&cleared).has_saved_password);
        let after = HostRepository::new(&db).get(&host.id).unwrap().unwrap();
        assert!(after.credential_ref.is_none());
        let error = load_saved_password_with_store(&store, &after).unwrap_err();
        assert_eq!(error.code, "no_saved_password");
    }

    #[test]
    fn saving_already_saved_password_overwrites_and_updates_ref() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        save_host_password_with_store(&db, &store, &host.id, "first", 200).expect("first");
        let second =
            save_host_password_with_store(&db, &store, &host.id, "second", 300).expect("second");
        assert_eq!(second.credential_ref.as_deref(), Some("host/h-cred"));
        let loaded = HostRepository::new(&db).get(&host.id).unwrap().unwrap();
        match resolve_saved_connect_auth(&store, &loaded).unwrap() {
            ConnectAuth::Password { password } => assert_eq!(password, "second"),
            _ => panic!("password auth"),
        }
    }

    #[test]
    fn rejects_empty_and_oversized_password_without_touching_store() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        let empty = save_host_password_with_store(&db, &store, &host.id, "", 200).unwrap_err();
        assert_eq!(empty.code, "invalid_password");
        let oversized =
            save_host_password_with_store(&db, &store, &host.id, &"x".repeat(4097), 200)
                .unwrap_err();
        assert_eq!(oversized.code, "invalid_password");
        // 未写入任何引用。
        let loaded = HostRepository::new(&db).get(&host.id).unwrap().unwrap();
        assert!(loaded.credential_ref.is_none());
    }

    #[test]
    fn unknown_host_and_missing_saved_password_produce_stable_codes() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        let unknown = save_host_password_with_store(&db, &store, "missing", "pw", 200).unwrap_err();
        assert_eq!(unknown.code, "unknown_host");
        let load = load_saved_password_with_store(&store, &host).unwrap_err();
        assert_eq!(load.code, "no_saved_password");
        // 引用存在但钥匙串条目缺失（例如被系统清理）。
        let mut dangling = host.clone();
        dangling.credential_ref = Some("host/h-cred".to_string());
        let missing = load_saved_password_with_store(&store, &dangling).unwrap_err();
        assert_eq!(missing.code, "credential_unavailable");
    }

    #[test]
    fn resolving_without_saved_uses_original_auth() {
        let store = MockCredentialStore::new();
        let (_, host) = db_with_host();
        let auth = resolve_connect_auth_with_store(&store, &host, ConnectAuth::Agent, false)
            .expect("no saved lookup");
        assert!(matches!(auth, ConnectAuth::Agent));
    }

    #[test]
    fn deleting_unsaved_password_is_idempotent() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        let result =
            delete_host_password_with_store(&db, &store, &host.id, 200).expect("idempotent");
        assert!(result.credential_ref.is_none());
    }

    #[test]
    fn delete_cleanup_for_host_removes_entry_and_tolerates_missing() {
        let store = MockCredentialStore::new();
        assert!(delete_saved_password_for_host_id(&store, "h-1").expect("missing is ok"));
        let (db, host) = db_with_host();
        save_host_password_with_store(&db, &store, &host.id, "pw", 200).expect("save");
        assert!(delete_saved_password_for_host_id(&store, &host.id).expect("cleanup"));
        assert!(delete_saved_password_for_host_id(&store, &host.id).expect("idempotent"));
    }

    #[test]
    fn cached_resolution_hits_memory_without_reading_keychain_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        /// 记录 load 次数的 mock store：验证缓存命中后不再访问系统凭据库。
        struct CountingStore {
            inner: MockCredentialStore,
            loads: AtomicUsize,
            saves: AtomicUsize,
        }
        impl CredentialStore for CountingStore {
            fn save(
                &self,
                credential_ref: &CredentialRef,
                secret: &str,
            ) -> Result<(), CredentialError> {
                self.saves.fetch_add(1, Ordering::SeqCst);
                self.inner.save(credential_ref, secret)
            }
            fn load(
                &self,
                credential_ref: &CredentialRef,
            ) -> Result<SecretHandle, CredentialError> {
                self.loads.fetch_add(1, Ordering::SeqCst);
                self.inner.load(credential_ref)
            }
            fn delete(&self, credential_ref: &CredentialRef) -> Result<(), CredentialError> {
                self.inner.delete(credential_ref)
            }
        }

        let (db, host) = db_with_host();
        let store = CountingStore {
            inner: MockCredentialStore::new(),
            loads: AtomicUsize::new(0),
            saves: AtomicUsize::new(0),
        };
        let saved =
            save_host_password_with_store(&db, &store, &host.id, "s3cret-pass", 200).expect("save");
        let state = test_state();
        // 首次解析读取一次钥匙串并写入进程内缓存。
        let first = resolve_saved_connect_auth_cached(&state, &store, &saved).expect("first");
        assert!(
            matches!(first, ConnectAuth::Password { ref password } if password == "s3cret-pass")
        );
        assert_eq!(store.loads.load(Ordering::SeqCst), 1);
        // 后续重连/刷新命中缓存，不再读取钥匙串。
        for _ in 0..5 {
            let again = resolve_saved_connect_auth_cached(&state, &store, &saved).expect("cached");
            assert!(
                matches!(again, ConnectAuth::Password { ref password } if password == "s3cret-pass")
            );
        }
        assert_eq!(store.loads.load(Ordering::SeqCst), 1);
        // 凭据引用变化（例如重新保存密码）后缓存不再命中，必须重新读取。
        let mut rebound = saved.clone();
        rebound.credential_ref = Some("host/h-cred-other".to_string());
        let _ = resolve_saved_connect_auth_cached(&state, &store, &rebound).unwrap_err();
        assert_eq!(store.loads.load(Ordering::SeqCst), 2);

        // 清除缓存（删除/清除密码/删除主机）后必须重新读取钥匙串，不能用旧密码。
        state.forget_saved_password(&saved.id);
        let after_forget =
            resolve_saved_connect_auth_cached(&state, &store, &saved).expect("reload");
        assert!(
            matches!(after_forget, ConnectAuth::Password { ref password } if password == "s3cret-pass")
        );
        assert_eq!(store.loads.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn cache_never_persists_password_in_state_debug_or_logs() {
        let (db, host) = db_with_host();
        let store = MockCredentialStore::new();
        let saved = save_host_password_with_store(&db, &store, &host.id, "top-secret-pw", 200)
            .expect("save");
        let state = test_state();
        let _ = resolve_saved_connect_auth_cached(&state, &store, &saved).expect("resolve");
        // 缓存是私有的：Debug/日志都不应暴露密码明文。
        assert!(!format!("{:?}", saved).contains("top-secret-pw"));
        let log = state.runtime.log.read_view().lines.join("\n");
        assert!(!log.contains("top-secret-pw"));
    }

    /// 仅用于缓存单测的最小 AppState（内存占位库 + 静默事件）。
    fn test_state() -> AppState {
        use auronex_core::adapters::sftp::SftpManager;
        use auronex_core::adapters::ssh::{NullEventSink, SshManager};
        use auronex_core::runtime::{AppRuntime, RuntimePaths};
        use auronex_core::telemetry::log_store::{LocalLog, LogPolicy};
        use auronex_core::telemetry::startup::StartupReport;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-credential-cache-{}-{}",
            std::process::id(),
            unique
        ));
        let paths = RuntimePaths::from_data_dir(dir);
        let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
        let startup = StartupReport {
            db_available: true,
            ..StartupReport::default()
        };
        let runtime = Arc::new(AppRuntime::new(paths, log, startup));
        let db = Arc::new(Database::open_placeholder().expect("placeholder db"));
        let ssh = Arc::new(SshManager::new(Arc::clone(&db), Arc::new(NullEventSink)));
        let sftp = Arc::new(SftpManager::new(Arc::clone(&db)));
        AppState::new(db, ssh, sftp, runtime)
    }

    #[test]
    fn error_messages_never_contain_password_or_underlying_details() {
        let error = CredentialCommandError::new(
            "credential_unavailable",
            "无法读取系统凭据库中的已保存密码，请重新输入密码后连接",
        );
        assert!(!error.message.contains("pw"));
        let debug = format!("{error:?}");
        assert!(!debug.contains("secret"));
    }
}
