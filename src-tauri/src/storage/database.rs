//! `Database`: a thread-safe wrapper around a SQLite connection.
//!
//! The storage layer owns all PRAGMA configuration and migration
//! execution (ADR-005). `rusqlite::Connection` is not `Sync`, so the
//! connection lives behind a `std::sync::Mutex` and callers operate on
//! it through [`Database::conn`].

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;

use super::error::StorageError;
use super::migrations;

/// Bounded busy wait in milliseconds. Candidate value to be confirmed
/// (OPEN_QUESTIONS Q-04 / ADR-005). Re-exported from `migrations` for a
/// single source of truth.
pub const BUSY_TIMEOUT_MS: u64 = migrations::BUSY_TIMEOUT_MS;

/// A SQLite database with centralized PRAGMA handling.
///
/// No arbitrary SQL execution is exposed; the storage layer only offers
/// explicit, domain-level operations (PROJECT_STRUCTURE.md §7).
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    /// Opens (creating if needed) the database file at `path`, installs
    /// the storage layer's PRAGMAs, and runs pending migrations.
    ///
    /// Fails with [`StorageError::DatabaseTooNew`] when the file was
    /// written by a newer application version; the file is left
    /// untouched.
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        let conn = Connection::open(path).map_err(|error| {
            StorageError::Io(format!(
                "could not open database file: {}",
                coarse_io_reason(&error)
            ))
        })?;
        Self::from_connection(conn, /* in_memory */ false)
    }

    /// Opens a transient in-memory database with the same PRAGMA and
    /// migration setup. For tests only; data vanishes when the value is
    /// dropped.
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory().map_err(|error| {
            StorageError::Io(format!("could not open in-memory database: {error}"))
        })?;
        Self::from_connection(conn, /* in_memory */ true)
    }

    /// Shared constructor: PRAGMAs, compatibility check, migrations.
    fn from_connection(conn: Connection, in_memory: bool) -> Result<Self, StorageError> {
        configure_connection(&conn, in_memory)?;
        migrations::check_compatible(&conn, migrations::MAX_SUPPORTED_VERSION)?;
        migrations::run_migrations(&conn)?;
        Ok(Database {
            conn: Mutex::new(conn),
        })
    }

    /// Locks the connection for the duration of one unit of work.
    ///
    /// Keep the guard short-lived: holding it across awaits or long
    /// operations would starve other threads that share this database.
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        match self.conn.lock() {
            Ok(guard) => guard,
            // A panicked holder poisoned the mutex; the database itself
            // is still consistent, so recover rather than propagate the
            // panic forever.
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Installs the PRAGMAs every connection in this application uses.
///
/// - `foreign_keys = ON`: referential integrity is enforced per
///   connection, so it must be set after every open.
/// - `busy_timeout`: bounded wait on lock contention
///   (ARCHITECTURE.md §11.2).
/// - `journal_mode = WAL`: durable, concurrent-reader friendly; skipped
///   for in-memory connections, where SQLite does not support WAL.
fn configure_connection(conn: &Connection, in_memory: bool) -> Result<(), StorageError> {
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(StorageError::from_rusqlite)?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(StorageError::from_rusqlite)?;
    if !in_memory {
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(StorageError::from_rusqlite)?;
    }
    Ok(())
}

/// Reduces an open error to a short, non-sensitive reason (no paths or
/// credentials are embedded beyond the caller-supplied context).
fn coarse_io_reason(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(ffi_error, _) => {
            format!("sqlite error code {:?}", ffi_error.code)
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counter for unique temporary database paths per test process.
    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Builds a unique temporary file path without extra dependencies:
    /// `std::env::temp_dir()` + process id + an atomic counter.
    fn unique_temp_path(label: &str) -> std::path::PathBuf {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "auronex-storage-test-{}-{}-{}.sqlite",
            std::process::id(),
            label,
            unique
        ))
    }

    /// Deletes a temporary database and its WAL/SHM sidecars, ignoring
    /// missing files.
    fn cleanup_temp(path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn open_enables_foreign_keys_pragma() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let conn = db.conn();
        let value: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("foreign_keys readable");
        assert_eq!(value, 1, "foreign_keys must be ON after open");
    }

    #[test]
    fn open_sets_busy_timeout_to_module_constant() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let conn = db.conn();
        let value: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("busy_timeout readable");
        assert_eq!(
            value, BUSY_TIMEOUT_MS as i64,
            "busy_timeout must equal the module constant"
        );
    }

    #[test]
    fn file_database_uses_wal_journal_mode() {
        let path = unique_temp_path("wal");
        let db = Database::open(&path).expect("file database opens");
        let conn = db.conn();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .expect("journal_mode readable");
        assert_eq!(
            mode.to_ascii_lowercase(),
            "wal",
            "file-backed connections must use WAL"
        );
        drop(conn);
        drop(db);
        cleanup_temp(&path);
    }

    #[test]
    fn in_memory_database_skips_wal_without_error() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let conn = db.conn();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .expect("journal_mode readable");
        assert_ne!(
            mode.to_ascii_lowercase(),
            "wal",
            "in-memory connections cannot use WAL; configure_connection must skip it"
        );
    }

    #[test]
    fn busy_connection_times_out_with_busy_timeout_error() {
        // Two connections to the same file. Connection A holds an
        // EXCLUSIVE transaction; connection B, with a short busy
        // timeout, must fail fast with StorageError::BusyTimeout.
        let path = unique_temp_path("busy");
        let holder = Connection::open(&path).expect("holder connection opens");
        holder
            .execute_batch(
                "PRAGMA journal_mode = DELETE;
                 CREATE TABLE t (id INTEGER PRIMARY KEY);",
            )
            .expect("holder table ready");

        let db = Database::open(&path).expect("database opens under holder lock");
        holder
            .execute_batch("BEGIN EXCLUSIVE;")
            .expect("holder takes exclusive lock");

        // Shorten the wait so the test stays fast; the production value
        // stays governed by BUSY_TIMEOUT_MS. Units are milliseconds
        // (rusqlite busy_timeout).
        {
            let conn = db.conn();
            conn.busy_timeout(std::time::Duration::from_millis(60))
                .expect("short busy timeout set");
            let result = conn.execute_batch("INSERT INTO t (id) VALUES (1);");
            let error = result.expect_err("locked database must surface busy timeout");
            let mapped = StorageError::from_rusqlite(error);
            assert!(
                matches!(mapped, StorageError::BusyTimeout),
                "expected BusyTimeout, got {mapped:?}"
            );
        }

        holder.execute_batch("ROLLBACK;").expect("holder releases");
        drop(db);
        cleanup_temp(&path);
    }

    #[test]
    fn conn_guard_allows_sequential_access_across_threads() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        {
            let conn = db.conn();
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);")
                .expect("table created");
        }
        let handle = std::thread::spawn(move || {
            let conn = db.conn();
            conn.execute("INSERT INTO t (id) VALUES (7)", [])
                .expect("insert from other thread");
            let value: i64 = conn
                .query_row("SELECT id FROM t", [], |row| row.get(0))
                .expect("row readable");
            assert_eq!(value, 7);
        });
        handle.join().expect("thread succeeds");
    }

    #[test]
    fn file_open_runs_migrations_and_creates_hosts_table() {
        let path = unique_temp_path("migrate");
        let db = Database::open(&path).expect("file database opens");
        {
            let conn = db.conn();
            let name: String = conn
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'hosts'",
                    [],
                    |row| row.get(0),
                )
                .expect("hosts table exists after open");
            assert_eq!(name, "hosts");
        }
        drop(db);
        cleanup_temp(&path);
    }
}
