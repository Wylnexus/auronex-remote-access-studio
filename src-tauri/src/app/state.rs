//! Shared, process-wide application state.
//!
//! The database connection is owned here and behind a mutex in `Database`,
//! so it can safely be shared across Tauri command invocations. No secret
//! values live in this state: credentials stay in the OS secure store and
//! only opaque references are persisted in the database.

use std::sync::Arc;

use crate::adapters::sftp::SftpManager;
use crate::adapters::ssh::SshManager;
use crate::storage::Database;

pub struct AppState {
    pub db: Arc<Database>,
    /// Live SSH connections and their trust/attempt state. Held behind an
    /// `Arc` so async command handlers can move a handle into the spawned
    /// futures without borrowing Tauri state across await points.
    pub ssh: Arc<SshManager>,
    pub sftp: Arc<SftpManager>,
}

impl AppState {
    pub fn new(db: Arc<Database>, ssh: Arc<SshManager>, sftp: Arc<SftpManager>) -> Self {
        AppState { db, ssh, sftp }
    }
}
