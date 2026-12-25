//! Connection profiles and immutable connection snapshots
//! (PRD §4.1/§5: host data and connection configuration are separate).
//!
//! Rules (RT-05-12 / ARCHITECTURE §6.1):
//! - A `ConnectionProfile` is the editable configuration; host/profile
//!   renames use stable ids and never affect running connections.
//! - A `ConnectionSnapshot` is frozen when a connection is established;
//!   later profile edits do not change active connections.

use rusqlite::OptionalExtension;

use crate::storage::database::Database;
use crate::storage::error::StorageError;

/// Authentication methods accepted by the profile whitelist (PRD §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMethod {
    Password,
    KeyReference,
    Agent,
    KeyboardInteractive,
}

impl AuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthMethod::Password => "password",
            AuthMethod::KeyReference => "key_reference",
            AuthMethod::Agent => "agent",
            AuthMethod::KeyboardInteractive => "keyboard_interactive",
        }
    }

    pub fn parse(value: &str) -> Result<Self, StorageError> {
        match value {
            "password" => Ok(AuthMethod::Password),
            "key_reference" => Ok(AuthMethod::KeyReference),
            "agent" => Ok(AuthMethod::Agent),
            "keyboard_interactive" => Ok(AuthMethod::KeyboardInteractive),
            _ => Err(StorageError::Validation("auth_method".to_string())),
        }
    }
}

/// Field caps. Candidate values (OPEN_QUESTIONS Q-04/Q-11), enforced.
pub const MAX_PROFILE_ID_LEN: usize = 64;
pub const MAX_USERNAME_LEN: usize = 255;
pub const MAX_CREDENTIAL_REF_LEN: usize = 255;
/// Default connect timeout. Candidate value (OPEN_QUESTIONS Q-11).
pub const DEFAULT_TIMEOUT_SECS: i64 = 30;
pub const MIN_TIMEOUT_SECS: i64 = 1;
pub const MAX_TIMEOUT_SECS: i64 = 300;

/// Editable connection configuration, separate from host identity data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub id: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    pub timeout_secs: i64,
    /// Reference into the OS secure store; the secret never lives here
    /// (RT-11-03). `None` when the user has not chosen to save a password.
    pub credential_ref: Option<String>,
    pub updated_at: i64,
}

impl ConnectionProfile {
    /// Validates all fields before any database access (RT-05-10).
    pub fn validate(&self) -> Result<(), StorageError> {
        if self.id.is_empty() || self.id.len() > MAX_PROFILE_ID_LEN {
            return Err(StorageError::Validation("profile_id".to_string()));
        }
        if self.username.is_empty() || self.username.len() > MAX_USERNAME_LEN {
            return Err(StorageError::Validation("username".to_string()));
        }
        if self.port == 0 {
            return Err(StorageError::Validation("port".to_string()));
        }
        if !(MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(&self.timeout_secs) {
            return Err(StorageError::Validation("timeout_secs".to_string()));
        }
        if let Some(reference) = &self.credential_ref {
            if reference.is_empty() || reference.len() > MAX_CREDENTIAL_REF_LEN {
                return Err(StorageError::Validation("credential_ref".to_string()));
            }
        }
        Ok(())
    }
}

/// Frozen configuration captured when a connection is established
/// (ARCHITECTURE §6.1: later profile edits do not change active connections).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionSnapshot {
    pub profile_id: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    pub timeout_secs: i64,
    pub credential_ref: Option<String>,
    pub captured_at: i64,
}

impl ConnectionSnapshot {
    /// Freezes the current profile values into an immutable snapshot.
    pub fn from_profile(profile: &ConnectionProfile, captured_at: i64) -> Self {
        ConnectionSnapshot {
            profile_id: profile.id.clone(),
            port: profile.port,
            username: profile.username.clone(),
            auth_method: profile.auth_method,
            timeout_secs: profile.timeout_secs,
            credential_ref: profile.credential_ref.clone(),
            captured_at,
        }
    }
}

/// Transactional CRUD over `connection_profiles`.
pub struct ProfileRepository<'a> {
    db: &'a Database,
}

impl<'a> ProfileRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        ProfileRepository { db }
    }

    /// Inserts a new profile inside a transaction.
    pub fn insert(&self, profile: &ConnectionProfile) -> Result<(), StorageError> {
        profile.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute(
            "INSERT INTO connection_profiles \
             (id, port, username, auth_method, timeout_secs, credential_ref, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                profile.id,
                i64::from(profile.port),
                profile.username,
                profile.auth_method.as_str(),
                profile.timeout_secs,
                profile.credential_ref,
                profile.updated_at,
            ],
        )
        .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Fetches one profile by id, or `None` when absent.
    pub fn get(&self, id: &str) -> Result<Option<ConnectionProfile>, StorageError> {
        let conn = self.db.conn();
        let mut statement = conn
            .prepare(
                "SELECT id, port, username, auth_method, timeout_secs, \
                 credential_ref, updated_at \
                 FROM connection_profiles WHERE id = ?1",
            )
            .map_err(StorageError::from_rusqlite)?;
        statement
            .query_row(rusqlite::params![id], row_to_profile)
            .optional()
            .map_err(StorageError::from_rusqlite)
    }

    /// Updates a profile with optimistic-lock conflict detection
    /// (RT-05-09). Runs in one transaction with the version check.
    pub fn update(
        &self,
        profile: &ConnectionProfile,
        expected_updated_at: i64,
    ) -> Result<(), StorageError> {
        profile.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let changed = tx
            .execute(
                "UPDATE connection_profiles SET port = ?2, username = ?3, \
                 auth_method = ?4, timeout_secs = ?5, credential_ref = ?6, \
                 updated_at = ?7 \
                 WHERE id = ?1 AND updated_at = ?8",
                rusqlite::params![
                    profile.id,
                    i64::from(profile.port),
                    profile.username,
                    profile.auth_method.as_str(),
                    profile.timeout_secs,
                    profile.credential_ref,
                    profile.updated_at,
                    expected_updated_at,
                ],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Deletes a profile row inside a transaction.
    pub fn delete(&self, id: &str) -> Result<(), StorageError> {
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute(
            "DELETE FROM connection_profiles WHERE id = ?1",
            rusqlite::params![id],
        )
        .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }
}

fn row_to_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectionProfile> {
    let auth_text: String = row.get(3)?;
    // The database CHECK constraint already whitelists auth_method values;
    // if anything unexpected still arrives, fail loudly instead of
    // silently mapping it to a (possibly interactive) auth method.
    let auth_method = AuthMethod::parse(&auth_text).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            3,
            rusqlite::types::Type::Text,
            "unknown auth_method value in database".into(),
        )
    })?;
    Ok(ConnectionProfile {
        id: row.get(0)?,
        port: row.get::<_, i64>(1)?.try_into().unwrap_or(0),
        username: row.get(2)?,
        auth_method,
        timeout_secs: row.get(4)?,
        credential_ref: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile(id: &str, updated_at: i64) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_string(),
            port: 22,
            username: "deploy".to_string(),
            auth_method: AuthMethod::KeyReference,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            credential_ref: Some("oskey://main".to_string()),
            updated_at,
        }
    }

    #[test]
    fn insert_then_get_returns_same_profile() {
        let db = Database::open_in_memory().expect("opens");
        let repo = ProfileRepository::new(&db);
        let profile = sample_profile("p-1", 100);
        repo.insert(&profile).expect("insert succeeds");
        let loaded = repo.get("p-1").expect("get succeeds").expect("exists");
        assert_eq!(loaded, profile);
    }

    #[test]
    fn unknown_auth_method_text_is_rejected() {
        assert!(AuthMethod::parse("shell_fallback").is_err());
        // The database CHECK constraint blocks unknown values too.
        let db = Database::open_in_memory().expect("opens");
        let conn = db.conn();
        let error = conn
            .execute(
                "INSERT INTO connection_profiles \
                 (id, port, username, auth_method, timeout_secs, credential_ref, updated_at) \
                 VALUES ('p-x', 22, 'u', 'shell_fallback', 30, NULL, 1)",
                [],
            )
            .expect_err("CHECK must reject unknown auth method");
        assert!(
            format!("{error}").contains("CHECK"),
            "expected CHECK violation, got {error}"
        );
    }

    #[test]
    fn update_with_stale_version_conflicts_and_overwrites_nothing() {
        let db = Database::open_in_memory().expect("opens");
        let repo = ProfileRepository::new(&db);
        let mut profile = sample_profile("p-1", 100);
        repo.insert(&profile).expect("insert succeeds");

        // Another writer advances first.
        profile.username = "edited-elsewhere".to_string();
        profile.updated_at = 200;
        repo.update(&profile, 100).expect("first writer commits");

        let mut stale = sample_profile("p-1", 100);
        stale.username = "stale".to_string();
        let error = repo
            .update(&stale, 100)
            .expect_err("stale version must conflict");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        let current = repo.get("p-1").expect("get succeeds").expect("exists");
        assert_eq!(current.username, "edited-elsewhere");
    }

    #[test]
    fn snapshot_freezes_values_and_ignores_later_edits() {
        let db = Database::open_in_memory().expect("opens");
        let repo = ProfileRepository::new(&db);
        let profile = sample_profile("p-1", 100);
        repo.insert(&profile).expect("insert succeeds");

        let snapshot = ConnectionSnapshot::from_profile(&profile, 1_000);
        assert_eq!(snapshot.port, 22);
        assert_eq!(snapshot.credential_ref.as_deref(), Some("oskey://main"));

        // Later profile edit: the snapshot is unaffected.
        let mut edited = profile.clone();
        edited.port = 2222;
        edited.credential_ref = None;
        repo.update(&edited, 100).expect("update commits");
        assert_eq!(snapshot.port, 22, "snapshot values are frozen");
        assert_eq!(
            snapshot.credential_ref.as_deref(),
            Some("oskey://main"),
            "snapshot keeps its own reference"
        );
    }

    #[test]
    fn validation_rejects_bad_port_and_timeout() {
        let db = Database::open_in_memory().expect("opens");
        let repo = ProfileRepository::new(&db);
        let mut profile = sample_profile("p-1", 1);
        profile.port = 0;
        assert!(matches!(
            profile.validate(),
            Err(StorageError::Validation(ref field)) if field == "port",
        ));
        profile.port = 22;
        profile.timeout_secs = 0;
        assert!(matches!(
            profile.validate(),
            Err(StorageError::Validation(ref field)) if field == "timeout_secs",
        ));
        profile.timeout_secs = MAX_TIMEOUT_SECS + 1;
        assert!(profile.validate().is_err());
        // Nothing was written.
        assert!(repo.get("p-1").expect("get succeeds").is_none());
    }

    #[test]
    fn delete_removes_profile_row() {
        let db = Database::open_in_memory().expect("opens");
        let repo = ProfileRepository::new(&db);
        repo.insert(&sample_profile("p-1", 1))
            .expect("insert succeeds");
        repo.delete("p-1").expect("delete succeeds");
        assert!(repo.get("p-1").expect("get succeeds").is_none());
    }
}
