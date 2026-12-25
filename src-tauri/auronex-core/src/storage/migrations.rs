//! Versioned schema migrations for the local SQLite database.
//!
//! Rules implemented here follow ADR-005 and ARCHITECTURE.md §11:
//! - Migrations run in ascending version order, one transaction per step.
//! - Each applied version is recorded in `schema_migrations`.
//! - A failing step is rolled back and the original data is preserved;
//!   the database is never rebuilt or overwritten automatically.
//! - A database written by a newer application version blocks writes.

use rusqlite::Connection;

use super::error::StorageError;

/// Candidate busy timeout in milliseconds; value to be confirmed
/// (OPEN_QUESTIONS Q-04 / ADR-005).
pub(crate) const BUSY_TIMEOUT_MS: u64 = 2000;

/// Candidate schema for the minimal `hosts` table; fields to be confirmed
/// (OPEN_QUESTIONS Q-04). The table stores only a reference to the OS
/// credential store (`credential_ref`); passwords and private keys are
/// never written to the database (PRD §11, ARCHITECTURE §11.1).
const MIGRATION_V1_SQL: &str = "
CREATE TABLE hosts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    group_id TEXT,
    address TEXT NOT NULL,
    port INTEGER NOT NULL,
    username TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT '[]',
    credential_ref TEXT,
    updated_at INTEGER NOT NULL,
    CHECK (port BETWEEN 1 AND 65535)
);
";

/// Stage 3 (PRD §5): host groups. Column names are candidate schema
/// (OPEN_QUESTIONS Q-04); added as a new migration step, never a rewrite
/// of v1 (ADR-005).
const MIGRATION_V2_SQL: &str = "
CREATE TABLE groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE connection_profiles (
    id TEXT PRIMARY KEY,
    port INTEGER NOT NULL,
    username TEXT NOT NULL,
    auth_method TEXT NOT NULL CHECK (auth_method IN ('password','key_reference','agent','keyboard_interactive')),
    timeout_secs INTEGER NOT NULL,
    credential_ref TEXT,
    updated_at INTEGER NOT NULL,
    CHECK (port BETWEEN 1 AND 65535),
    CHECK (timeout_secs > 0)
);
";

/// Stage 4 (PRD §6): trusted host keys. One row per (address, port); the
/// fingerprint is the OpenSSH-style `SHA256:<base64>` value. A different
/// value at the same address/port is a trust change and must block
/// connecting until the user re-confirms (RT-06-05).
const MIGRATION_V3_SQL: &str = "
CREATE TABLE known_hosts (
    address TEXT NOT NULL,
    port INTEGER NOT NULL,
    algorithm TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    trusted_at INTEGER NOT NULL,
    PRIMARY KEY (address, port),
    CHECK (port BETWEEN 1 AND 65535),
    CHECK (length(fingerprint) > 0)
);
";

/// Stage 3 UI wiring (PRD §5 list fields): favourites and last-connected
/// timestamps on hosts. Added as a new step so databases created by earlier
/// builds migrate in place (ADR-005: never rewrite an applied migration).
/// Both columns have safe defaults, so existing rows stay valid.
const MIGRATION_V4_SQL: &str = "
ALTER TABLE hosts ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0
    CHECK (favorite IN (0, 1));
ALTER TABLE hosts ADD COLUMN last_connected_at INTEGER
    CHECK (last_connected_at IS NULL OR last_connected_at >= 0);
";

/// One versioned migration step.
struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

/// All migrations, starting at version 1 with consecutive versions.
///
/// Never renumber or rewrite an applied migration; schema changes are
/// added as new steps (ADR-005).
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "create_hosts_table",
        sql: MIGRATION_V1_SQL,
    },
    Migration {
        version: 2,
        name: "create_groups_and_connection_profiles",
        sql: MIGRATION_V2_SQL,
    },
    Migration {
        version: 3,
        name: "create_known_hosts_table",
        sql: MIGRATION_V3_SQL,
    },
    Migration {
        version: 4,
        name: "add_favorite_and_last_connected_to_hosts",
        sql: MIGRATION_V4_SQL,
    },
];

/// Largest migration version understood by this build.
///
/// Computed by a `const fn` because iterator adapters are not usable in
/// constants; a test below asserts it stays in sync with `MIGRATIONS`.
pub(crate) const MAX_SUPPORTED_VERSION: i64 = max_migration_version(MIGRATIONS);

const fn max_migration_version(migrations: &[Migration]) -> i64 {
    let mut max = 0;
    let mut index = 0;
    while index < migrations.len() {
        if migrations[index].version > max {
            max = migrations[index].version;
        }
        index += 1;
    }
    max
}

/// Applies all pending migrations to the database.
///
/// Reads the already-applied versions from `schema_migrations`, skips
/// them, and applies the remaining steps in ascending version order,
/// one transaction per step. Returns the number of newly applied
/// migrations. On failure the current step is rolled back and the
/// original data is preserved.
pub(crate) fn run_migrations(conn: &Connection) -> Result<usize, StorageError> {
    let mut applied = 0usize;
    for migration in MIGRATIONS {
        if version_is_applied(conn, migration.version)? {
            continue;
        }
        apply_one(conn, migration)?;
        applied += 1;
    }
    Ok(applied)
}

/// Returns true when `version` is already recorded in `schema_migrations`.
///
/// On a fresh database the bookkeeping table does not exist yet, which
/// SQLite reports as "no such table"; that case counts as "not
/// applied" rather than an error.
fn version_is_applied(conn: &Connection, version: i64) -> Result<bool, StorageError> {
    let table_exists = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |_| Ok(()),
        )
        .map(|_| true)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(false),
            other => Err(StorageError::from_rusqlite(other)),
        })?;
    if !table_exists {
        return Ok(false);
    }
    let exists = conn
        .query_row(
            "SELECT 1 FROM schema_migrations WHERE version = ?1",
            [version],
            |_| Ok(()),
        )
        .map(|_| true)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(false),
            other => Err(StorageError::from_rusqlite(other)),
        })?;
    Ok(exists)
}

/// Bookkeeping table recording every applied migration step. Created
/// before the first step runs so the version record is written in the
/// same transaction as the schema change it describes.
const SCHEMA_MIGRATIONS_SQL: &str = "
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at INTEGER NOT NULL
);
";

/// Applies a single migration step inside one transaction.
///
/// The transaction covers both the schema change and the
/// `schema_migrations` record so the version bookkeeping is atomic
/// (PRD §11: only a committed step updates the database version).
fn apply_one(conn: &Connection, migration: &Migration) -> Result<(), StorageError> {
    let tx = conn
        .unchecked_transaction()
        .map_err(StorageError::from_rusqlite)?;
    let apply_result = tx
        .execute_batch(SCHEMA_MIGRATIONS_SQL)
        .and_then(|()| tx.execute_batch(migration.sql))
        .and_then(|()| {
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![migration.version, migration.name, now_epoch_seconds()],
            )
            .map(|_| ())
        })
        .map_err(|error| StorageError::MigrationFailed {
            version: migration.version,
            reason: coarse_reason(&error),
        });
    match apply_result {
        Ok(()) => tx.commit().map_err(|error| StorageError::MigrationFailed {
            version: migration.version,
            reason: coarse_reason(&error),
        }),
        Err(stored) => {
            // Explicit rollback before the transaction drops, so a
            // commit attempt cannot surface a secondary error.
            let _ = tx.rollback();
            Err(stored)
        }
    }
}

/// Fails when the database was written by a newer application version.
///
/// A schema version above [`MAX_SUPPORTED_VERSION`] means this build
/// does not understand the data layout; writes are blocked and the user
/// is told to upgrade (RT-11-22). Compatible databases return `Ok`.
pub(crate) fn check_compatible(conn: &Connection, max_supported: i64) -> Result<(), StorageError> {
    let current = current_schema_version(conn)?;
    if current > max_supported {
        return Err(StorageError::DatabaseTooNew {
            current,
            max_supported,
        });
    }
    Ok(())
}

/// Returns the largest migration version recorded in the database.
///
/// An empty or not-yet-migrated database reports version 0.
fn current_schema_version(conn: &Connection) -> Result<i64, StorageError> {
    let has_table = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |_| Ok(()),
        )
        .map(|_| true)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(false),
            other => Err(StorageError::from_rusqlite(other)),
        })?;
    if !has_table {
        return Ok(0);
    }
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0usize),
    )
    .map_err(StorageError::from_rusqlite)
}

/// Seconds since the Unix epoch, used as `applied_at`.
fn now_epoch_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Reduces a rusqlite error to a short, non-sensitive reason string.
fn coarse_reason(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(ffi_error, _) => {
            format!("sqlite error code {:?}", ffi_error.code)
        }
        other => format!("sqlite error: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    /// Shared helper: migrations run cleanly on an empty database.
    fn migrated_in_memory() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory database opens");
        configure_pragmas_for_tests(&conn);
        let applied = run_migrations(&conn).expect("migrations apply");
        assert_eq!(applied, MIGRATIONS.len());
        conn
    }

    /// Applies the PRAGMAs a real `Database::open` would set. Kept in the
    /// test module so migration tests exercise the same connection state.
    fn configure_pragmas_for_tests(conn: &Connection) {
        conn.pragma_update(None, "foreign_keys", "ON")
            .expect("foreign_keys");
        conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))
            .expect("busy timeout");
    }

    #[test]
    fn empty_database_applies_all_migrations_and_records_versions() {
        let conn = Connection::open_in_memory().expect("in-memory database opens");
        let applied = run_migrations(&conn).expect("migrations apply on empty database");
        assert_eq!(applied, MIGRATIONS.len());
        assert!(applied >= 1);

        let mut statement = conn
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .expect("schema_migrations readable");
        let rows: Vec<(i64, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query maps")
            .collect::<Result<_, _>>()
            .expect("rows valid");
        assert_eq!(rows.len(), MIGRATIONS.len());
        assert_eq!(rows[0].0, 1, "first recorded version is 1");
        assert!(!rows[0].1.is_empty());
        // Versions are consecutive from 1.
        for (expected, (version, _)) in rows.iter().enumerate() {
            assert_eq!(*version, expected as i64 + 1);
        }
    }

    #[test]
    fn rerunning_migrations_is_idempotent_and_applies_nothing() {
        let conn = migrated_in_memory();
        let applied_again = run_migrations(&conn).expect("second run is idempotent");
        assert_eq!(applied_again, 0, "no migration re-applies after success");

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("count readable");
        assert_eq!(count, MIGRATIONS.len() as i64);
    }

    #[test]
    fn migration_failure_preserves_original_data() {
        let conn = Connection::open_in_memory().expect("in-memory database opens");

        // Simulate a database that already recorded version 1 but whose
        // `hosts` table does not match the v1 definition (a schema drift
        // or partially restored backup). The pending step must fail
        // because a same-named table with incompatible columns exists.
        conn.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 applied_at INTEGER NOT NULL
             );
             INSERT INTO schema_migrations (version, name, applied_at)
                 VALUES (1, 'create_hosts_table', 0);
             CREATE TABLE hosts (id TEXT PRIMARY KEY);
             INSERT INTO hosts (id) VALUES ('preset-host');",
        )
        .expect("preset schema built");

        // A distinct pending migration (simulated through a fresh
        // definition of v2 on the same helpers is not possible because
        // MIGRATIONS is fixed; instead force v1 to re-run by removing its
        // record while keeping the drifted table, which makes v1's CREATE
        // TABLE fail deterministically).
        conn.execute("DELETE FROM schema_migrations WHERE version = 1", [])
            .expect("version 1 record removed");

        let result = run_migrations(&conn);
        let error = result.expect_err("incompatible table must fail the migration");
        assert!(
            matches!(error, StorageError::MigrationFailed { version: 1, .. }),
            "expected MigrationFailed, got {error:?}"
        );

        // The drifted table's original data is intact and the failed
        // step left no new version record committed.
        let host_id: String = conn
            .query_row("SELECT id FROM hosts WHERE id = 'preset-host'", [], |row| {
                row.get(0)
            })
            .expect("original row preserved");
        assert_eq!(host_id, "preset-host");

        let version_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("schema_migrations readable");
        assert_eq!(version_count, 0, "failed step must not record a version");
    }

    #[test]
    fn check_compatible_rejects_newer_database_and_accepts_current_one() {
        // A database whose recorded version exceeds what this build
        // supports is rejected as too new.
        let newer = Connection::open_in_memory().expect("in-memory database opens");
        newer
            .execute_batch(
                "CREATE TABLE schema_migrations (
                     version INTEGER PRIMARY KEY,
                     name TEXT NOT NULL,
                     applied_at INTEGER NOT NULL
                 );
                 INSERT INTO schema_migrations (version, name, applied_at)
                     VALUES (999, 'future', 0);",
            )
            .expect("future schema built");
        let too_new = check_compatible(&newer, MAX_SUPPORTED_VERSION)
            .expect_err("newer database must be rejected");
        match too_new {
            StorageError::DatabaseTooNew {
                current,
                max_supported,
            } => {
                assert_eq!(current, 999);
                assert_eq!(max_supported, MAX_SUPPORTED_VERSION);
            }
            other => panic!("expected DatabaseTooNew, got {other:?}"),
        }

        // A database at or below the supported maximum is fine.
        let conn = migrated_in_memory();
        check_compatible(&conn, MAX_SUPPORTED_VERSION).expect("migrated database is compatible");
        check_compatible(&conn, MAX_SUPPORTED_VERSION + 1)
            .expect("older builds accepting fewer versions still open safely");
    }

    #[test]
    fn migration_versions_are_consecutive_from_one() {
        let mut expected = 1;
        for migration in MIGRATIONS {
            assert_eq!(migration.version, expected, "versions stay consecutive");
            assert!(!migration.name.is_empty());
            assert!(!migration.sql.trim().is_empty());
            expected += 1;
        }
        assert!(expected > 1, "at least one migration exists");
    }

    #[test]
    fn max_supported_version_matches_highest_migration() {
        let expected = MIGRATIONS
            .iter()
            .map(|migration| migration.version)
            .max()
            .unwrap_or(0);
        assert_eq!(MAX_SUPPORTED_VERSION, expected);
    }

    #[test]
    fn v4_migration_adds_favorite_and_last_connected_with_safe_defaults() {
        let conn = migrated_in_memory();
        // A row inserted before the new columns were known still reads back
        // with favorite=0 and last_connected_at=NULL (defaults in v4 SQL).
        conn.execute(
            "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
             VALUES ('h-legacy', 'legacy', NULL, '10.0.0.1', 22, 'u', '[]', NULL, 100)",
            [],
        )
        .expect("legacy-shaped insert still works");
        let (favorite, last_connected): (i64, Option<i64>) = conn
            .query_row(
                "SELECT favorite, last_connected_at FROM hosts WHERE id = 'h-legacy'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("new columns readable");
        assert_eq!(favorite, 0, "favorite defaults to false");
        assert_eq!(last_connected, None, "last connected defaults to unknown");

        // Values written explicitly round-trip.
        conn.execute(
            "UPDATE hosts SET favorite = 1, last_connected_at = 1700000000 WHERE id = 'h-legacy'",
            [],
        )
        .expect("update new columns");
        let (favorite, last_connected): (i64, Option<i64>) = conn
            .query_row(
                "SELECT favorite, last_connected_at FROM hosts WHERE id = 'h-legacy'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read back");
        assert_eq!(favorite, 1);
        assert_eq!(last_connected, Some(1_700_000_000));

        // CHECK constraints guard the column domains.
        assert!(conn
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, favorite, updated_at)
                 VALUES ('h-bad', 'bad', NULL, '10.0.0.2', 22, 'u', '[]', NULL, 2, 100)",
                [],
            )
            .is_err(), "favorite must be 0 or 1");
    }
}
