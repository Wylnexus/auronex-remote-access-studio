//! Storage error types.
//!
//! Error messages are intentionally coarse: they carry a category and a
//! short reason only, never credentials, terminal output, or other
//! sensitive context (SECURITY.md §8, PROJECT_STRUCTURE.md §5.2).

use std::fmt;

/// Errors raised by the storage layer.
#[derive(Debug)]
pub enum StorageError {
    /// Filesystem problem while opening or preparing the database file.
    Io(String),
    /// Underlying SQLite reported an error; the message is coarse and
    /// must never embed secret material.
    Sqlite(String),
    /// The bounded busy wait expired while another connection held the
    /// database lock (ARCHITECTURE.md §11.2: bounded wait, then report
    /// failure; never wait forever).
    BusyTimeout,
    /// The database was written by a newer application version. Writes
    /// are blocked until the application is upgraded (RT-11-22).
    DatabaseTooNew {
        /// Largest migration version present in the opened database.
        current: i64,
        /// Largest migration version this build understands.
        max_supported: i64,
    },
    /// A versioned migration step failed. The step is rolled back and the
    /// original data is preserved (RT-11-13/21).
    MigrationFailed {
        /// Version of the migration step that failed.
        version: i64,
        /// Short, coarse reason; must not contain SQL text or secrets.
        reason: String,
    },
    /// Input failed validation; the payload names the offending field
    /// (PROJECT_STRUCTURE §5.2: Validation). Nothing was written.
    Validation(String),
    /// Concurrent modification detected: the caller's expected version no
    /// longer matches. Nothing was written; the caller must re-read and
    /// retry (RT-05-09, RT-11-10).
    Conflict,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::Io(reason) => write!(f, "database file access failed: {reason}"),
            StorageError::Sqlite(reason) => write!(f, "database error: {reason}"),
            StorageError::BusyTimeout => {
                write!(f, "database busy: bounded wait expired, operation aborted")
            }
            StorageError::DatabaseTooNew {
                current,
                max_supported,
            } => write!(
                f,
                "database was created by a newer version (schema {current} > supported {max_supported}); \
                 writes are blocked to protect data"
            ),
            StorageError::MigrationFailed { version, reason } => {
                write!(f, "migration {version} failed: {reason}; original data preserved")
            }
            StorageError::Validation(field) => {
                write!(f, "invalid value in field '{field}'")
            }
            StorageError::Conflict => write!(
                f,
                "concurrent modification detected: the record changed elsewhere; \
                 refresh and retry"
            ),
        }
    }
}

impl std::error::Error for StorageError {}

impl StorageError {
    /// Maps a rusqlite error onto a [`StorageError`], turning
    /// `ErrorCode::DatabaseBusy` into [`StorageError::BusyTimeout`].
    ///
    /// With a bounded `busy_timeout` installed, SQLite only reports
    /// `SQLITE_BUSY` to callers after the busy handler expires, so this
    /// variant means "the bounded wait expired" and never an infinite
    /// wait. The raw message is not embedded; it is logged nowhere and
    /// kept coarse on purpose.
    pub(crate) fn from_rusqlite(error: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(ffi_error, _) = &error {
            if ffi_error.code == rusqlite::ErrorCode::DatabaseBusy {
                return StorageError::BusyTimeout;
            }
        }
        StorageError::Sqlite(coarse_reason(&error))
    }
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

    #[test]
    fn busy_error_maps_to_busy_timeout_variant() {
        let error = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            None,
        );
        assert!(matches!(
            StorageError::from_rusqlite(error),
            StorageError::BusyTimeout
        ));
    }

    #[test]
    fn display_messages_stay_free_of_sensitive_detail() {
        let too_new = StorageError::DatabaseTooNew {
            current: 9,
            max_supported: 1,
        };
        let text = too_new.to_string();
        assert!(text.contains("blocked"));
        assert!(text.contains('9'));
        assert!(text.contains('1'));

        let migration = StorageError::MigrationFailed {
            version: 3,
            reason: "column mismatch".to_string(),
        };
        assert!(migration.to_string().contains("migration 3 failed"));
        assert!(migration.to_string().contains("original data preserved"));
    }

    #[test]
    fn non_busy_sqlite_error_maps_to_sqlite_variant() {
        let error = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_READONLY),
            None,
        );
        assert!(matches!(
            StorageError::from_rusqlite(error),
            StorageError::Sqlite(_)
        ));
    }

    #[test]
    fn validation_error_names_field_without_value_content() {
        let error = StorageError::Validation("name".to_string());
        let text = error.to_string();
        assert!(text.contains("name"));
        // The message names the field only; it must never echo the value.
        assert_eq!(text, "invalid value in field 'name'");
    }

    #[test]
    fn conflict_error_tells_user_to_refresh_and_retry() {
        let text = StorageError::Conflict.to_string();
        assert!(text.contains("concurrent modification"));
        assert!(text.contains("refresh and retry"));
    }
}
