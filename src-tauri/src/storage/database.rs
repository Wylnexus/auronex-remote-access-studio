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
        let conn = Connection::open(path).map_err(StorageError::from_open_error)?;
        Self::from_connection(conn, /* in_memory */ false)
    }

    /// Opens a transient in-memory placeholder database with the same
    /// PRAGMA and migration setup. Recovery mode uses this so the UI can
    /// start when the real database cannot be opened; it never touches the
    /// file on disk (RT-11-16).
    pub fn open_placeholder() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory().map_err(StorageError::from_open_error)?;
        Self::from_connection(conn, /* in_memory */ true)
    }

    /// Opens a transient in-memory database with the same PRAGMA and
    /// migration setup (alias of [`Database::open_placeholder`], kept for
    /// existing callers and tests). Data vanishes when the value is dropped
    /// and no file is touched.
    pub fn open_in_memory() -> Result<Self, StorageError> {
        Self::open_placeholder()
    }

    /// Replaces the connection with a newly opened, configured and migrated
    /// connection to the database file at `path`.
    ///
    /// Used after recovery succeeds (placeholder → real file) and after
    /// deleting local data (placeholder → fresh empty file). The new
    /// connection is fully prepared before the old one is replaced, so a
    /// failure (corrupt file, newer schema, busy lock) leaves the existing
    /// handle untouched.
    pub fn reopen_at(&self, path: &Path) -> Result<(), StorageError> {
        let conn = Connection::open(path).map_err(StorageError::from_open_error)?;
        let conn = Self::prepare_connection(conn, /* in_memory */ false)?;
        let mut guard = self.conn();
        *guard = conn;
        Ok(())
    }

    /// Switches back to a transient in-memory placeholder and releases the
    /// file handle held by the previous connection.
    ///
    /// `delete_app_data` calls this before removing the database file so no
    /// open handle remains (notably on Windows). The file on disk is not
    /// modified by this call.
    pub fn reopen_placeholder(&self) -> Result<(), StorageError> {
        let conn = Connection::open_in_memory().map_err(StorageError::from_open_error)?;
        let conn = Self::prepare_connection(conn, /* in_memory */ true)?;
        let mut guard = self.conn();
        *guard = conn;
        Ok(())
    }

    /// Runs `PRAGMA integrity_check` on the current connection.
    ///
    /// `Ok(())` only when the first result row is exactly `"ok"`; any other
    /// result (or a SQLite error reported while checking) is
    /// [`StorageError::Corrupt`] / a mapped SQLite error. Used by the
    /// user-triggered recovery inspection and before switching to a
    /// restored database; never runs on every startup (PRD §11).
    pub fn integrity_check(&self) -> Result<(), StorageError> {
        let conn = self.conn();
        integrity_check_connection(&conn)
    }

    /// Shared constructor: PRAGMAs, compatibility check, migrations.
    fn from_connection(conn: Connection, in_memory: bool) -> Result<Self, StorageError> {
        let conn = Self::prepare_connection(conn, in_memory)?;
        Ok(Database {
            conn: Mutex::new(conn),
        })
    }

    /// Applies PRAGMAs, the schema compatibility check and pending migrations
    /// to an already-opened connection.
    fn prepare_connection(conn: Connection, in_memory: bool) -> Result<Connection, StorageError> {
        configure_connection(&conn, in_memory)?;
        migrations::check_compatible(&conn, migrations::MAX_SUPPORTED_VERSION)?;
        // 兼容性检查通过后才切换到 WAL：对"非 WAL 且疑似损坏"的既有文件，
        // 先做只读校验可避免在确认可安全打开前改写文件头（RT-11-16：
        // 疑似损坏时保留原文件字节；本应用自建库恒为 WAL）。
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(StorageError::from_rusqlite)?;
        }
        migrations::run_migrations(&conn)?;
        Ok(conn)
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

/// Runs `PRAGMA integrity_check` on a raw connection.
///
/// Shared by [`Database::integrity_check`] and the read-only inspection in
/// [`crate::storage::recovery`]. Only the first result row is inspected:
/// SQLite returns `"ok"` for a healthy database and one or more problem
/// descriptions otherwise (bounded by SQLite itself; we only read the first
/// row to keep memory bounded).
pub(crate) fn integrity_check_connection(conn: &Connection) -> Result<(), StorageError> {
    let mut statement = conn
        .prepare("PRAGMA integrity_check")
        .map_err(StorageError::from_rusqlite)?;
    let mut rows = statement.query([]).map_err(StorageError::from_rusqlite)?;
    let first = match rows.next().map_err(StorageError::from_rusqlite)? {
        Some(row) => Some(
            row.get::<_, String>(0)
                .map_err(StorageError::from_rusqlite)?,
        ),
        None => None,
    };
    match first.as_deref() {
        Some("ok") => Ok(()),
        Some(_) => Err(StorageError::Corrupt("integrity_check_failed".to_string())),
        None => Err(StorageError::Corrupt("integrity_check_empty".to_string())),
    }
}

/// Installs the PRAGMAs every connection in this application uses.
///
/// - `foreign_keys = ON`: referential integrity is enforced per
///   connection, so it must be set after every open.
/// - `busy_timeout`: bounded wait on lock contention
///   (ARCHITECTURE.md §11.2).
/// - 不在此处设置 `journal_mode = WAL`：WAL 在兼容性检查通过后由
///   [`Database::prepare_connection`] 设置，避免在校验前改写疑似损坏文件。
fn configure_connection(conn: &Connection, _in_memory: bool) -> Result<(), StorageError> {
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(StorageError::from_rusqlite)?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(StorageError::from_rusqlite)?;
    Ok(())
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

    #[test]
    fn open_placeholder_has_schema_but_no_disk_file() {
        let db = Database::open_placeholder().expect("placeholder opens");
        {
            let conn = db.conn();
            let name: String = conn
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'hosts'",
                    [],
                    |row| row.get(0),
                )
                .expect("hosts table exists in placeholder");
            assert_eq!(name, "hosts");
            // 占位库不启用 WAL（内存库不支持）。
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .expect("journal_mode readable");
            assert_ne!(mode.to_ascii_lowercase(), "wal");
        }
        assert!(db.integrity_check().is_ok());
    }

    #[test]
    fn open_on_corrupt_file_returns_corrupt_and_preserves_bytes() {
        let path = unique_temp_path("corrupt-open");
        // 明显不是 SQLite 文件的随机字节。
        let garbage: Vec<u8> = (0..512u32)
            .map(|index| (index.wrapping_mul(37) % 251) as u8)
            .collect();
        std::fs::write(&path, &garbage).expect("write garbage");

        let error = match Database::open(&path) {
            Ok(_) => panic!("corrupt file must not open"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::Corrupt(_)),
            "expected Corrupt, got {error:?}"
        );
        assert_eq!(
            std::fs::read(&path).expect("read back"),
            garbage,
            "open must never modify the original corrupt file"
        );
        cleanup_temp(&path);
    }

    #[test]
    fn integrity_check_passes_on_healthy_database() {
        let path = unique_temp_path("integrity-ok");
        let db = Database::open(&path).expect("open");
        db.conn()
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-1', 'healthy', NULL, '10.0.0.1', 22, 'ops', '[]', NULL, 100)",
                [],
            )
            .expect("insert");
        db.integrity_check().expect("healthy database passes");
        drop(db);
        cleanup_temp(&path);
    }

    #[test]
    fn integrity_check_detects_corrupted_data_page() {
        let path = unique_temp_path("integrity-corrupt");
        let db = Database::open(&path).expect("open");
        {
            let conn = db.conn();
            conn.execute_batch(
                "CREATE TABLE filler (id INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
            )
            .expect("filler table");
            for index in 0..200i64 {
                conn.execute(
                    "INSERT INTO filler (id, payload) VALUES (?1, ?2)",
                    rusqlite::params![index, "x".repeat(200)],
                )
                .expect("filler row");
            }
        }
        drop(db);

        let mut bytes = std::fs::read(&path).expect("read database file");
        assert!(
            bytes.len() > 8192,
            "need multiple pages, got {}",
            bytes.len()
        );
        // 破坏最后一页（filler 数据页），保留第 1 页头部与 schema 页。
        let start = bytes.len() - 4096;
        for byte in &mut bytes[start..] {
            *byte = 0xFF;
        }
        std::fs::write(&path, &bytes).expect("write corrupted bytes");

        // 头部/schema 完整时会打开成功，随后 integrity_check 必须发现损坏。
        match Database::open(&path) {
            Ok(db) => {
                let result = db.integrity_check();
                assert!(
                    matches!(result, Err(StorageError::Corrupt(_))),
                    "expected Corrupt from integrity_check, got {result:?}"
                );
            }
            Err(error) => {
                // 某些 SQLite 版本在打开阶段就发现损坏：仍必须是 Corrupt，
                // 不能退化成 Sqlite/IO 或静默重建。
                assert!(
                    matches!(error, StorageError::Corrupt(_)),
                    "expected Corrupt from open, got {error:?}"
                );
            }
        }
        cleanup_temp(&path);
    }

    #[test]
    fn reopen_at_switches_placeholder_to_file_database() {
        let path = unique_temp_path("reopen-at");
        let db = Database::open_placeholder().expect("placeholder");
        // 重试打开损坏文件失败时，占位库仍可用。
        let corrupt_path = unique_temp_path("reopen-corrupt");
        std::fs::write(&corrupt_path, vec![0xABu8; 256]).expect("corrupt file");
        let error = db
            .reopen_at(&corrupt_path)
            .expect_err("corrupt file must fail reopen");
        assert!(matches!(error, StorageError::Corrupt(_)), "got {error:?}");
        let hosts_before: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM hosts", [], |row| row.get(0))
            .expect("placeholder still usable");
        assert_eq!(hosts_before, 0);
        cleanup_temp(&corrupt_path);

        // 成功打开真实文件后，写入落到文件；重新以 Database::open 打开可见。
        db.reopen_at(&path).expect("reopen real file");
        db.conn()
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-1', 'via-reopen', NULL, '10.0.0.9', 22, 'ops', '[]', NULL, 200)",
                [],
            )
            .expect("insert after reopen");
        assert!(path.exists(), "reopen_at created/opened the file database");
        drop(db);

        let reopened = Database::open(&path).expect("independent open");
        let name: String = reopened
            .conn()
            .query_row("SELECT name FROM hosts WHERE id = 'h-1'", [], |row| {
                row.get(0)
            })
            .expect("row persisted to file");
        assert_eq!(name, "via-reopen");
        drop(reopened);
        cleanup_temp(&path);
    }

    #[test]
    fn reopen_placeholder_switches_to_memory_and_keeps_file_data() {
        let path = unique_temp_path("reopen-placeholder");
        let db = Database::open(&path).expect("open file db");
        db.conn()
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-file', 'on-disk', NULL, '10.0.0.2', 22, 'ops', '[]', NULL, 300)",
                [],
            )
            .expect("insert into file db");
        db.reopen_placeholder().expect("switch to placeholder");

        // 当前句柄切换到内存占位库：看不到磁盘行，也写不到磁盘。
        let count: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM hosts", [], |row| row.get(0))
            .expect("placeholder query");
        assert_eq!(count, 0, "placeholder starts empty");
        db.conn()
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES ('h-memory', 'in-memory', NULL, '10.0.0.3', 22, 'ops', '[]', NULL, 301)",
                [],
            )
            .expect("insert into placeholder");
        drop(db);

        // 磁盘文件未被占位库写入影响：只有原来的 h-file。
        let reopened = Database::open(&path).expect("reopen file");
        let ids: Vec<String> = {
            let conn = reopened.conn();
            let mut statement = conn
                .prepare("SELECT id FROM hosts ORDER BY id")
                .expect("prepare");
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .expect("query");
            rows.filter_map(|row| row.ok()).collect()
        };
        assert_eq!(ids, vec!["h-file".to_string()]);
        drop(reopened);
        cleanup_temp(&path);
    }
}
