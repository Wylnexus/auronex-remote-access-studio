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
//! 为防止每次重连/刷新都重新读取系统钥匙串（macOS 会再次弹出钥匙串授权框），
//! 这里只保留*进程内*的已保存密码缓存：键为主机 id + 凭据引用（引用变化或
//! 删除/清除密码时立即失效），值只在内存中，绝不落盘、写日志或发事件；进程
//! 退出即消失。首次读取仍走系统凭据库（系统自身可能要求一次授权）。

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
    /// 进程内已保存密码缓存（主机 id → 凭据引用 + 密码）。仅内存，绝不落盘/日志。
    saved_passwords: Mutex<HashMap<String, CachedSavedPassword>>,
}

/// 一条进程内已保存密码缓存。`credential_ref` 防止主机引用变化后误用旧密码。
#[derive(Clone)]
struct CachedSavedPassword {
    credential_ref: String,
    password: String,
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
            saved_passwords: Mutex::new(HashMap::new()),
        }
    }

    /// 读取进程内缓存的已保存密码；仅当主机当前 `credential_ref` 与缓存一致时命中。
    /// 命中后重连/刷新/SSH+SFTP 复用都无需再次读取系统钥匙串。
    pub fn cached_saved_password(&self, host_id: &str, credential_ref: &str) -> Option<String> {
        let cache = self
            .saved_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache
            .get(host_id)
            .filter(|entry| entry.credential_ref == credential_ref)
            .map(|entry| entry.password.clone())
    }

    /// 写入进程内已保存密码缓存（保存成功或首次从钥匙串读取成功后调用）。
    pub fn remember_saved_password(&self, host_id: &str, credential_ref: &str, password: &str) {
        let mut cache = self
            .saved_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.insert(
            host_id.to_string(),
            CachedSavedPassword {
                credential_ref: credential_ref.to_string(),
                password: password.to_string(),
            },
        );
    }

    /// 清除某个主机的进程内已保存密码缓存（删除主机/清除密码/新密码保存时调用）。
    pub fn forget_saved_password(&self, host_id: &str) {
        let mut cache = self
            .saved_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.remove(host_id);
    }

    /// 清空全部进程内密码缓存（测试用）。
    #[cfg(test)]
    pub fn clear_saved_password_cache(&self) {
        let mut cache = self
            .saved_passwords
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.clear();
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
