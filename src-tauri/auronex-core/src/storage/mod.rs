//! SQLite storage layer.
//!
//! Owns the database connection lifecycle, PRAGMA configuration,
//! versioned migrations, and storage errors (ADR-005, PROJECT_STRUCTURE
//! §3/§7). Credentials are never stored here: the `hosts` table keeps
//! only a reference into the OS secure store, and no arbitrary SQL
//! execution is exposed to callers.

pub mod backup;
pub mod database;
pub mod error;
pub mod migrations;
pub mod recovery;
pub mod repositories;

pub use database::Database;
pub use error::StorageError;
pub use repositories::{Host, HostRepository};

/// Bounded busy wait in milliseconds. Candidate value to be confirmed
/// (OPEN_QUESTIONS Q-04 / ADR-005).
pub const BUSY_TIMEOUT_MS: u64 = database::BUSY_TIMEOUT_MS;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn unique_temp_path(label: &str) -> std::path::PathBuf {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "auronex-storage-mod-test-{}-{}-{}.sqlite",
            std::process::id(),
            label,
            unique
        ))
    }

    fn cleanup_temp(path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn hosts_table_accepts_valid_row() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let conn = db.conn();
        let inserted = conn
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-1', 'build-box', NULL, '192.168.1.10', 22, 'deploy', '[\"prod\"]', 'oskey://main', 1700000000)",
                [],
            )
            .expect("valid host row inserts");
        assert_eq!(inserted, 1);
        let (name, tags): (String, String) = conn
            .query_row("SELECT name, tags FROM hosts WHERE id = 'h-1'", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("row readable");
        assert_eq!(name, "build-box");
        assert_eq!(tags, "[\"prod\"]");
    }

    #[test]
    fn hosts_port_check_rejects_out_of_range_port() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let conn = db.conn();
        for port in [0i64, 65536, -1] {
            let result = conn.execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES (?1, 'bad-port', NULL, '10.0.0.1', ?2, 'deploy', '[]', NULL, 1700000000)",
                rusqlite::params![format!("h-bad-{port}"), port],
            );
            let error = result
                .map_err(StorageError::from_rusqlite)
                .expect_err("CHECK constraint must reject out-of-range port");
            assert!(
                matches!(error, StorageError::Sqlite(_)),
                "expected Sqlite CHECK failure, got {error:?}"
            );
        }
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM hosts", [], |row| row.get(0))
            .expect("count readable");
        assert_eq!(count, 0, "no invalid row was stored");
    }

    #[test]
    fn open_on_file_database_is_reusable_and_leaves_valid_schema() {
        let path = unique_temp_path("reuse");
        let db = Database::open(&path).expect("first open succeeds");
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-1', 'persisted', NULL, '10.0.0.5', 2222, 'ops', '[]', 'oskey://x', 1700000001)",
                [],
            )
            .expect("row inserts");
        }
        drop(db);

        // Reopen: migrations are idempotent, data survives.
        let db = Database::open(&path).expect("second open succeeds");
        let conn = db.conn();
        let name: String = conn
            .query_row("SELECT name FROM hosts WHERE id = 'h-1'", [], |row| {
                row.get(0)
            })
            .expect("row survives reopen");
        assert_eq!(name, "persisted");
        drop(conn);
        drop(db);
        cleanup_temp(&path);
    }
}
