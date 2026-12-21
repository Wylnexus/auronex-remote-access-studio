//! Shared, process-wide application state.
//!
//! The database connection is owned here and behind a mutex in `Database`,
//! so it can safely be shared across Tauri command invocations. No secret
//! values live in this state: credentials stay in the OS secure store and
//! only opaque references are persisted in the database.

use crate::storage::Database;

pub struct AppState {
    pub db: Database,
}

impl AppState {
    pub fn new(db: Database) -> Self {
        AppState { db }
    }
}
