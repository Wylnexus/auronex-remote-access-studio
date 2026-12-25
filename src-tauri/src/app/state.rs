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

use std::sync::Arc;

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
        }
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
