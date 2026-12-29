//! Shared, process-wide application state.
//!
//! The database connection is owned here and behind a mutex in `Database`,
//! so it can safely be shared across Tauri command invocations. Passwords
//! never enter the database; explicitly saved ones live in the app-managed
//! encrypted file ([`crate::app::credentials`]) and, for the current run,
//! in a short-lived in-memory session cache. No OS keychain is used.
//!
//! Stage 9 adds `runtime`: data/log/backup paths, the non-blocking local
//! log handle, the startup recovery report and the DB availability flag.
//! In recovery mode `db` points at an in-memory placeholder; commands that
//! need real data must call [`AppState::require_db`] first (RT-11-16).
//!
//! 密码来源分两层：
//! 1. 用户明确勾选“保存密码”后写入本机加密文件（`SavedCredentialStore`），
//!    应用重启后仍可用于自动连接；
//! 2. 本次运行中连接成功后记住在内存，供未勾选保存时的重连/刷新复用。
//!
//! 两者都不写入数据库、日志或事件，也不使用系统钥匙串。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use auronex_core::adapters::sftp::SftpManager;
use auronex_core::adapters::ssh::SshManager;
use auronex_core::runtime::AppRuntime;
use auronex_core::storage::Database;

use super::credentials::{CredentialStoreError, SavedCredentialStore};

pub struct AppState {
    /// Live database handle. In recovery mode this is an in-memory
    /// placeholder until a retry/restore succeeds (never the corrupt file).
    pub db: Arc<Database>,
    /// Live SSH connections and their trust/attempt state. Held behind an
    /// `Arc` so async command handlers can move a handle into the spawned
    /// futures without borrowing Tauri state across await points.
    pub ssh: Arc<SshManager>,
    pub sftp: Arc<SftpManager>,
    /// Runtime paths, local log, startup report and DB availability.
    pub runtime: Arc<AppRuntime>,
    /// 进程内会话密码表（主机 id → 密码）。仅内存，绝不落盘/日志。
    session_passwords: Mutex<HashMap<String, String>>,
    /// 用户明确保存的本机加密密码（应用数据目录，非系统钥匙串）。
    saved_passwords: SavedCredentialStore,
}

impl AppState {
    pub fn new(
        db: Arc<Database>,
        ssh: Arc<SshManager>,
        sftp: Arc<SftpManager>,
        runtime: Arc<AppRuntime>,
    ) -> Self {
        let (saved_passwords, load_error) =
            SavedCredentialStore::load(runtime.paths.data_dir.clone());
        if let Some(code) = load_error {
            runtime.record("credential", "load_failed", code);
        }
        AppState {
            db,
            ssh,
            sftp,
            runtime,
            session_passwords: Mutex::new(HashMap::new()),
            saved_passwords,
        }
    }

    /// 读取进程内会话密码（本次运行期间连接成功后记住的密码）。
    fn session_password(&self, host_id: &str) -> Option<String> {
        let cache = self
            .session_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.get(host_id).cloned()
    }

    /// 解析可用于自动连接的密码：优先本机已保存密码，其次本次运行内存缓存。
    pub fn resolved_password(&self, host_id: &str) -> Option<String> {
        self.saved_passwords
            .saved_password(host_id)
            .or_else(|| self.session_password(host_id))
    }

    /// 连接成功后记住主机密码（仅内存；认证失败/删除主机时清除）。
    pub fn remember_session_password(&self, host_id: &str, password: &str) {
        let mut cache = self
            .session_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.insert(host_id.to_string(), password.to_string());
    }

    /// 清除某个主机的会话密码（认证失败/删除主机/编辑主机时调用）。
    pub fn forget_session_password(&self, host_id: &str) {
        let mut cache = self
            .session_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.remove(host_id);
    }

    /// 用户明确保存密码到本机加密文件（同时记入本次运行内存缓存）。
    pub fn remember_saved_password(
        &self,
        host_id: &str,
        password: &str,
    ) -> Result<(), CredentialStoreError> {
        self.saved_passwords.save(host_id, password)?;
        self.remember_session_password(host_id, password);
        Ok(())
    }

    /// 清除主机已保存密码（本机加密文件 + 本次运行内存缓存）。
    pub fn forget_saved_password(&self, host_id: &str) -> Result<(), CredentialStoreError> {
        let result = self.saved_passwords.delete(host_id);
        self.forget_session_password(host_id);
        result
    }

    /// 清空全部已保存密码（删除本地数据时使用）；返回是否删除了本机密码文件。
    pub fn clear_saved_passwords(&self) -> Result<bool, CredentialStoreError> {
        let result = self.saved_passwords.clear();
        self.session_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        result
    }

    /// 是否已保存（本机加密）或本次运行已记住该主机密码（非秘密）。
    pub fn has_saved_password(&self, host_id: &str) -> bool {
        self.resolved_password(host_id).is_some()
    }

    /// Returns the real database handle only when it is safe to use.
    ///
    /// Recovery mode (corrupt DB, newer schema, unreadable data dir) keeps
    /// an in-memory placeholder so the recovery UI can still run; business
    /// commands must refuse to read/write that placeholder so data is not
    /// silently lost or mistaken for a fresh profile (RT-11-16).
    pub fn require_db(&self) -> Result<Arc<Database>, &'static str> {
        if self.runtime.db_available() {
            Ok(Arc::clone(&self.db))
        } else {
            Err("database_unavailable")
        }
    }
}
