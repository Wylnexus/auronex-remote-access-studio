//! Shared, process-wide application state.
//!
//! The database connection is owned here and behind a mutex in `Database`,
//! so it can safely be shared across Tauri command invocations. No secret
//! values live in this state: credentials stay in the OS secure store and
//! only opaque references are persisted in the database.
//!
//! Stage 9 adds `runtime`: data/log/backup paths, the non-blocking local
//! log handle, the startup recovery report and the DB availability flag.
//! In recovery mode `db` points at an in-memory placeholder; commands that
//! need real data must call [`AppState::require_db`] first (RT-11-16).
//!
//! 这里只保留*进程内*的会话密码表：SSH/SFTP 连接成功后记住主机密码，供本次
//! 运行期间的重连/刷新/新建子标签自动复用；应用退出即消失，绝不落盘、写日志
//! 或发事件，也不使用系统钥匙串。认证失败时立即清除对应条目。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use auronex_core::adapters::sftp::SftpManager;
use auronex_core::adapters::ssh::SshManager;
use auronex_core::runtime::AppRuntime;
use auronex_core::storage::Database;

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
}

impl AppState {
    pub fn new(
        db: Arc<Database>,
        ssh: Arc<SshManager>,
        sftp: Arc<SftpManager>,
        runtime: Arc<AppRuntime>,
    ) -> Self {
        AppState {
            db,
            ssh,
            sftp,
            runtime,
            session_passwords: Mutex::new(HashMap::new()),
        }
    }

    /// 读取进程内会话密码（本次运行期间连接成功后记住的密码）。
    pub fn session_password(&self, host_id: &str) -> Option<String> {
        let cache = self
            .session_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.get(host_id).cloned()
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

    /// 是否已在本次运行中记住该主机密码（非秘密；用于 UI 自动连接提示）。
    pub fn has_session_password(&self, host_id: &str) -> bool {
        self.session_password(host_id).is_some()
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
