//! `HostRepository`: transactional CRUD over the `hosts` table.
//!
//! Concurrency rule (RT-11-10 / RT-05-09): every update carries the
//! `updated_at` value the caller read (used as an optimistic version). When
//! another writer changed the row first, the update is rejected with
//! [`StorageError::Conflict`] instead of silently overwriting. All writes
//! commit inside a transaction; only a successful commit is reported as
//! success (RT-11-05).

use rusqlite::OptionalExtension;

use crate::storage::database::Database;
use crate::storage::error::StorageError;

/// Field length caps. Candidate values to be confirmed
/// (OPEN_QUESTIONS Q-04); enforced on every write so unbounded input can
/// never reach the database.
pub const MAX_ID_LEN: usize = 64;
pub const MAX_NAME_LEN: usize = 255;
pub const MAX_ADDRESS_LEN: usize = 255;
pub const MAX_USERNAME_LEN: usize = 255;
pub const MAX_GROUP_ID_LEN: usize = MAX_ID_LEN;
pub const MAX_CREDENTIAL_REF_LEN: usize = 255;
pub const MAX_TAGS_JSON_LEN: usize = 4_096;

/// A host row. `credential_ref` is only a reference into the OS secure
/// store — the secret itself never lives in the database (RT-11-03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    pub address: String,
    pub port: u16,
    pub username: String,
    /// JSON array of tags, e.g. `["prod"]`. Kept as serialized text because
    /// the schema (candidate, OPEN_QUESTIONS Q-04) stores it that way.
    pub tags_json: String,
    pub credential_ref: Option<String>,
    /// User favourite flag (PRD §5 host list / RT-05-04).
    pub favorite: bool,
    /// Unix seconds of the last successful connection; `None` until the
    /// session layer records one. Live connection status is not stored
    /// here — it is derived from the session state machine.
    pub last_connected_at: Option<i64>,
    /// Optimistic-concurrency version (unix seconds when written).
    pub updated_at: i64,
}

impl Host {
    /// Validates field lengths and value domains before any database
    /// access. Returns the offending field name on failure.
    pub fn validate(&self) -> Result<(), StorageError> {
        let too_long = |value: usize, max: usize| value > max;
        if self.id.is_empty() || too_long(self.id.len(), MAX_ID_LEN) {
            return Err(StorageError::Validation("id".to_string()));
        }
        if self.name.is_empty() || too_long(self.name.len(), MAX_NAME_LEN) {
            return Err(StorageError::Validation("name".to_string()));
        }
        if self.address.is_empty() || too_long(self.address.len(), MAX_ADDRESS_LEN) {
            return Err(StorageError::Validation("address".to_string()));
        }
        if self.username.is_empty() || too_long(self.username.len(), MAX_USERNAME_LEN) {
            return Err(StorageError::Validation("username".to_string()));
        }
        if let Some(group) = &self.group_id {
            if group.is_empty() || too_long(group.len(), MAX_GROUP_ID_LEN) {
                return Err(StorageError::Validation("group_id".to_string()));
            }
        }
        if let Some(reference) = &self.credential_ref {
            if reference.is_empty() || too_long(reference.len(), MAX_CREDENTIAL_REF_LEN) {
                return Err(StorageError::Validation("credential_ref".to_string()));
            }
        }
        if too_long(self.tags_json.len(), MAX_TAGS_JSON_LEN) {
            return Err(StorageError::Validation("tags".to_string()));
        }
        if matches!(self.last_connected_at, Some(ts) if ts < 0) {
            return Err(StorageError::Validation("last_connected_at".to_string()));
        }
        Ok(())
    }
}

const HOST_COLUMNS: &str = "id, name, group_id, address, port, username, tags, \
     credential_ref, favorite, last_connected_at, updated_at";

/// One mutation applied to every target of a batch (RT-05-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchOperation<'a> {
    Delete,
    SetFavorite(bool),
    MoveToGroup(Option<&'a str>),
}

/// Transactional CRUD over `hosts`.
pub struct HostRepository<'a> {
    db: &'a Database,
}

impl<'a> HostRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        HostRepository { db }
    }

    /// Inserts a new host row inside a transaction.
    pub fn insert(&self, host: &Host) -> Result<(), StorageError> {
        host.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute(
            "INSERT INTO hosts (id, name, group_id, address, port, username, \
             tags, credential_ref, favorite, last_connected_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                host.id,
                host.name,
                host.group_id,
                host.address,
                i64::from(host.port),
                host.username,
                host.tags_json,
                host.credential_ref,
                i64::from(host.favorite),
                host.last_connected_at,
                host.updated_at,
            ],
        )
        .map_err(StorageError::from_rusqlite)?;
        // "Saved" is only claimed after the commit succeeds (RT-11-05).
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Inserts several hosts in one transaction (SSH config import).
    ///
    /// Every row is validated before the transaction starts; if any insert
    /// fails the whole batch is rolled back, so an import either lands
    /// completely or not at all.
    pub fn insert_many(&self, hosts: &[Host]) -> Result<(), StorageError> {
        for host in hosts {
            host.validate()?;
        }
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        for host in hosts {
            tx.execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, \
                 tags, credential_ref, favorite, last_connected_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                rusqlite::params![
                    host.id,
                    host.name,
                    host.group_id,
                    host.address,
                    i64::from(host.port),
                    host.username,
                    host.tags_json,
                    host.credential_ref,
                    i64::from(host.favorite),
                    host.last_connected_at,
                    host.updated_at,
                ],
            )
            .map_err(StorageError::from_rusqlite)?;
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Fetches one host by id, or `None` when absent.
    pub fn get(&self, id: &str) -> Result<Option<Host>, StorageError> {
        let conn = self.db.conn();
        let mut statement = conn
            .prepare(&format!("SELECT {HOST_COLUMNS} FROM hosts WHERE id = ?1"))
            .map_err(StorageError::from_rusqlite)?;
        statement
            .query_row(rusqlite::params![id], row_to_host)
            .optional()
            .map_err(StorageError::from_rusqlite)
    }

    /// Lists every host ordered by name for stable display.
    pub fn list(&self) -> Result<Vec<Host>, StorageError> {
        let conn = self.db.conn();
        let mut statement = conn
            .prepare(&format!(
                "SELECT {HOST_COLUMNS} FROM hosts ORDER BY name, id"
            ))
            .map_err(StorageError::from_rusqlite)?;
        let rows = statement
            .query_map([], row_to_host)
            .map_err(StorageError::from_rusqlite)?;
        let mut hosts = Vec::new();
        for row in rows {
            hosts.push(row.map_err(StorageError::from_rusqlite)?);
        }
        Ok(hosts)
    }

    /// Updates a host only when the caller's `expected_updated_at` still
    /// matches the stored version. A mismatch returns
    /// [`StorageError::Conflict`] — the caller must re-read and retry
    /// (RT-05-09: refuse silent overwrite). Runs in a transaction so the
    /// version check and the write are atomic.
    pub fn update(&self, host: &Host, expected_updated_at: i64) -> Result<(), StorageError> {
        host.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let changed = tx
            .execute(
                "UPDATE hosts SET name = ?2, group_id = ?3, address = ?4, \
                 port = ?5, username = ?6, tags = ?7, credential_ref = ?8, \
                 favorite = ?9, last_connected_at = ?10, updated_at = ?11
                 WHERE id = ?1 AND updated_at = ?12",
                rusqlite::params![
                    host.id,
                    host.name,
                    host.group_id,
                    host.address,
                    i64::from(host.port),
                    host.username,
                    host.tags_json,
                    host.credential_ref,
                    i64::from(host.favorite),
                    host.last_connected_at,
                    host.updated_at,
                    expected_updated_at,
                ],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            // Transaction drops here without commit: nothing was written.
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Deletes a host row inside a transaction.
    pub fn delete(&self, id: &str) -> Result<(), StorageError> {
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute("DELETE FROM hosts WHERE id = ?1", rusqlite::params![id])
            .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Deletes a host only when its `updated_at` still equals the version
    /// the user saw. A stale view returns [`StorageError::Conflict`]
    /// (RT-05-09: a delete based on stale data must not silently succeed).
    pub fn delete_checked(&self, id: &str, expected_updated_at: i64) -> Result<(), StorageError> {
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let changed = tx
            .execute(
                "DELETE FROM hosts WHERE id = ?1 AND updated_at = ?2",
                rusqlite::params![id, expected_updated_at],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Deletes several hosts in one transaction. All-or-nothing: if any id
    /// is absent the transaction is rolled back and [`StorageError::Conflict`]
    /// is returned, so a batch never half-applies (RT-05-08).
    pub fn delete_many(&self, ids: &[String]) -> Result<usize, StorageError> {
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let mut deleted = 0usize;
        for id in ids {
            let changed = tx
                .execute("DELETE FROM hosts WHERE id = ?1", rusqlite::params![id])
                .map_err(StorageError::from_rusqlite)?;
            if changed == 0 {
                return Err(StorageError::Conflict);
            }
            deleted += 1;
        }
        tx.commit().map_err(StorageError::from_rusqlite)?;
        Ok(deleted)
    }

    /// Records a successful connection time (session layer calls this once
    /// a session is established). Only updates the timestamp and version;
    /// other fields are untouched.
    pub fn touch_last_connected(&self, id: &str, at: i64) -> Result<(), StorageError> {
        if at < 0 {
            return Err(StorageError::Validation("last_connected_at".to_string()));
        }
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let previous: Option<i64> = tx
            .query_row(
                "SELECT updated_at FROM hosts WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(StorageError::from_rusqlite)?;
        let Some(previous) = previous else {
            return Err(StorageError::Conflict);
        };
        // The new version must strictly advance so concurrent editors with
        // the old version are detected as stale (RT-05-09).
        let new_version = at.max(previous.saturating_add(1));
        let changed = tx
            .execute(
                "UPDATE hosts SET last_connected_at = ?2, updated_at = ?3 \
                 WHERE id = ?1 AND updated_at = ?4",
                rusqlite::params![id, at, new_version, previous],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Applies `operation` to exactly `(id, expected_updated_at)` pairs, in
    /// one transaction. Every id and version is checked **before** any row
    /// is written, so a stale view or an unknown id aborts the whole batch
    /// and nothing is partially applied (RT-05-08/09).
    pub fn apply_batch(
        &self,
        targets: &[(String, i64)],
        operation: BatchOperation<'_>,
        now: i64,
    ) -> Result<usize, StorageError> {
        if targets.is_empty() {
            return Err(StorageError::Validation("selection".to_string()));
        }
        if now < 0 {
            return Err(StorageError::Validation("updated_at".to_string()));
        }
        if let BatchOperation::MoveToGroup(Some(group)) = operation {
            if group.is_empty() || group.len() > MAX_GROUP_ID_LEN {
                return Err(StorageError::Validation("group_id".to_string()));
            }
        }
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;

        // Preflight: verify every target exists and its version is current.
        for (id, expected) in targets {
            let current: Option<i64> = tx
                .query_row(
                    "SELECT updated_at FROM hosts WHERE id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StorageError::from_rusqlite)?;
            match current {
                Some(version) if version == *expected => {}
                _ => return Err(StorageError::Conflict),
            }
        }

        let mut changed = 0usize;
        for (id, expected) in targets {
            let next_version = now.max(expected.saturating_add(1));
            let affected = match operation {
                BatchOperation::Delete => tx.execute(
                    "DELETE FROM hosts WHERE id = ?1 AND updated_at = ?2",
                    rusqlite::params![id, expected],
                ),
                BatchOperation::SetFavorite(favorite) => tx.execute(
                    "UPDATE hosts SET favorite = ?3, updated_at = ?4 \
                     WHERE id = ?1 AND updated_at = ?2",
                    rusqlite::params![id, expected, i64::from(favorite), next_version],
                ),
                BatchOperation::MoveToGroup(group) => tx.execute(
                    "UPDATE hosts SET group_id = ?3, updated_at = ?4 \
                     WHERE id = ?1 AND updated_at = ?2",
                    rusqlite::params![id, expected, group, next_version],
                ),
            }
            .map_err(StorageError::from_rusqlite)?;
            if affected == 0 {
                return Err(StorageError::Conflict);
            }
            changed += 1;
        }
        tx.commit().map_err(StorageError::from_rusqlite)?;
        Ok(changed)
    }
}

fn row_to_host(row: &rusqlite::Row<'_>) -> rusqlite::Result<Host> {
    Ok(Host {
        id: row.get(0)?,
        name: row.get(1)?,
        group_id: row.get(2)?,
        address: row.get(3)?,
        port: row.get::<_, i64>(4)?.try_into().unwrap_or(0),
        username: row.get(5)?,
        tags_json: row.get(6)?,
        credential_ref: row.get(7)?,
        favorite: row.get::<_, i64>(8)? != 0,
        last_connected_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_host(id: &str, updated_at: i64) -> Host {
        Host {
            id: id.to_string(),
            name: "build-box".to_string(),
            group_id: None,
            address: "192.168.1.10".to_string(),
            port: 22,
            username: "deploy".to_string(),
            tags_json: "[\"prod\"]".to_string(),
            credential_ref: Some("oskey://main".to_string()),
            favorite: false,
            last_connected_at: None,
            updated_at,
        }
    }

    #[test]
    fn insert_then_get_returns_same_host() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        let host = sample_host("h-1", 1_700_000_000);
        repo.insert(&host).expect("insert succeeds");
        let loaded = repo.get("h-1").expect("get succeeds").expect("row exists");
        assert_eq!(loaded, host);
    }

    #[test]
    fn get_unknown_id_returns_none() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        assert!(repo.get("missing").expect("get succeeds").is_none());
    }

    #[test]
    fn list_orders_hosts_by_name() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        let mut second = sample_host("h-2", 1);
        second.name = "zeta".to_string();
        let mut first = sample_host("h-1", 1);
        first.name = "alpha".to_string();
        repo.insert(&second).expect("insert succeeds");
        repo.insert(&first).expect("insert succeeds");
        let names: Vec<String> = repo
            .list()
            .expect("list succeeds")
            .into_iter()
            .map(|host| host.name)
            .collect();
        assert_eq!(names, vec!["alpha".to_string(), "zeta".to_string()]);
    }

    #[test]
    fn update_with_stale_version_is_rejected_and_overwrites_nothing() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        let mut host = sample_host("h-1", 100);
        repo.insert(&host).expect("insert succeeds");

        // Another writer advances the version first.
        host.name = "edited-elsewhere".to_string();
        host.updated_at = 200;
        repo.update(&host, 100).expect("first writer commits");

        // A stale writer must be refused, not silently applied.
        let mut stale = sample_host("h-1", 100);
        stale.name = "stale-edit".to_string();
        let error = repo
            .update(&stale, 100)
            .expect_err("stale version must conflict");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        let current = repo.get("h-1").expect("get succeeds").expect("exists");
        assert_eq!(current.name, "edited-elsewhere");
    }

    #[test]
    fn update_with_current_version_commits() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        let host = sample_host("h-1", 100);
        repo.insert(&host).expect("insert succeeds");
        let mut edited = host.clone();
        edited.name = "renamed".to_string();
        edited.updated_at = 150;
        repo.update(&edited, 100).expect("update commits");
        let loaded = repo.get("h-1").expect("get succeeds").expect("exists");
        assert_eq!(loaded.name, "renamed");
        assert_eq!(loaded.updated_at, 150);
    }

    #[test]
    fn delete_removes_only_target_row() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 1))
            .expect("insert succeeds");
        repo.insert(&sample_host("h-2", 1))
            .expect("insert succeeds");
        repo.delete("h-1").expect("delete succeeds");
        assert!(repo.get("h-1").expect("get succeeds").is_none());
        assert!(repo.get("h-2").expect("get succeeds").is_some());
    }

    #[test]
    fn oversize_or_empty_fields_are_rejected_before_any_write() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        let repo = HostRepository::new(&db);
        let mut host = sample_host("h-1", 1);
        host.name = "x".repeat(MAX_NAME_LEN + 1);
        let error = repo
            .insert(&host)
            .expect_err("oversize name must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "name"),
            "got {error:?}"
        );
        assert!(repo.list().expect("list succeeds").is_empty());
    }

    #[test]
    fn favorite_and_last_connected_round_trip() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        let mut host = sample_host("h-1", 100);
        host.favorite = true;
        host.last_connected_at = Some(1_700_000_500);
        repo.insert(&host).expect("insert");
        let loaded = repo.get("h-1").expect("get").expect("exists");
        assert!(loaded.favorite);
        assert_eq!(loaded.last_connected_at, Some(1_700_000_500));
    }

    #[test]
    fn negative_last_connected_at_is_rejected_before_write() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        let mut host = sample_host("h-1", 100);
        host.last_connected_at = Some(-1);
        let error = repo.insert(&host).expect_err("negative timestamp refused");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "last_connected_at"),
            "got {error:?}"
        );
        assert!(repo.list().expect("list").is_empty());
    }

    #[test]
    fn insert_many_commits_all_or_nothing() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        let good = sample_host("h-1", 100);
        let mut bad = sample_host("h-2", 100);
        bad.port = 0; // passes struct validation, fails DB CHECK
                      // Use an empty name instead to fail validate() before any insert.
        bad.name = String::new();
        let error = repo
            .insert_many(&[good.clone(), bad])
            .expect_err("whole batch refused");
        assert!(
            matches!(error, StorageError::Validation(_)),
            "got {error:?}"
        );
        assert!(repo.list().expect("list").is_empty(), "no partial import");

        let second = sample_host("h-2", 100);
        repo.insert_many(&[good, second])
            .expect("valid batch commits");
        assert_eq!(repo.list().expect("list").len(), 2);
    }

    #[test]
    fn delete_checked_refuses_stale_version() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        let host = sample_host("h-1", 100);
        repo.insert(&host).expect("insert");
        let error = repo.delete_checked("h-1", 99).expect_err("stale delete");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        assert!(repo.get("h-1").expect("get").is_some(), "row untouched");
        repo.delete_checked("h-1", 100)
            .expect("fresh delete commits");
        assert!(repo.get("h-1").expect("get").is_none());
    }

    #[test]
    fn delete_many_is_all_or_nothing() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 100)).expect("insert h-1");
        repo.insert(&sample_host("h-2", 100)).expect("insert h-2");

        let error = repo
            .delete_many(&["h-1".to_string(), "missing".to_string()])
            .expect_err("missing id aborts the batch");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        assert_eq!(repo.list().expect("list").len(), 2, "nothing was deleted");

        let deleted = repo
            .delete_many(&["h-1".to_string(), "h-2".to_string()])
            .expect("valid batch commits");
        assert_eq!(deleted, 2);
        assert!(repo.list().expect("list").is_empty());
    }

    #[test]
    fn touch_last_connected_advances_the_version_and_keeps_other_fields() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 100)).expect("insert");

        // An old timestamp must not move the version backwards.
        repo.touch_last_connected("h-1", 50).expect("touch");
        let loaded = repo.get("h-1").expect("get").expect("exists");
        assert_eq!(loaded.last_connected_at, Some(50));
        assert!(loaded.updated_at > 100, "version strictly advances");
        let advanced = loaded.updated_at;

        // A stale writer is now rejected after the touch.
        let mut stale = loaded.clone();
        stale.name = "stale".to_string();
        let error = repo.update(&stale, 100).expect_err("stale version");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");

        // Updated fields other than the timestamp/version are unchanged.
        assert_eq!(loaded.name, "build-box");
        assert_eq!(loaded.address, "192.168.1.10");
        assert_eq!(loaded.credential_ref.as_deref(), Some("oskey://main"));
        assert!(advanced >= 101);
    }

    #[test]
    fn touch_unknown_host_is_reported_not_silently_ignored() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        let error = repo
            .touch_last_connected("missing", 100)
            .expect_err("unknown host is not success");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
    }

    #[test]
    fn apply_batch_updates_only_selected_rows_in_one_transaction() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 100)).expect("h-1");
        repo.insert(&sample_host("h-2", 100)).expect("h-2");

        let changed = repo
            .apply_batch(
                &[("h-1".to_string(), 100)],
                BatchOperation::SetFavorite(true),
                200,
            )
            .expect("batch commits");
        assert_eq!(changed, 1);
        assert!(repo.get("h-1").expect("get").expect("exists").favorite);
        assert!(
            !repo.get("h-2").expect("get").expect("exists").favorite,
            "an unselected host is untouched"
        );
        assert!(repo.get("h-1").expect("get").expect("exists").updated_at > 100);
    }

    #[test]
    fn apply_batch_aborts_entirely_on_a_stale_version() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 100)).expect("h-1");
        repo.insert(&sample_host("h-2", 100)).expect("h-2");

        // One stale target must abort the whole batch before any write.
        let error = repo
            .apply_batch(
                &[("h-1".to_string(), 100), ("h-2".to_string(), 99)],
                BatchOperation::Delete,
                200,
            )
            .expect_err("stale batch refused");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        assert_eq!(repo.list().expect("list").len(), 2, "nothing deleted");
    }

    #[test]
    fn apply_batch_delete_and_move_to_group_are_precise() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        repo.insert(&sample_host("h-1", 100)).expect("h-1");
        repo.insert(&sample_host("h-2", 100)).expect("h-2");

        repo.apply_batch(
            &[("h-1".to_string(), 100)],
            BatchOperation::MoveToGroup(Some("g-9")),
            200,
        )
        .expect("move commits");
        let moved = repo.get("h-1").expect("get").expect("exists");
        assert_eq!(moved.group_id.as_deref(), Some("g-9"));

        repo.apply_batch(
            &[("h-1".to_string(), moved.updated_at)],
            BatchOperation::MoveToGroup(None),
            300,
        )
        .expect("move to ungrouped");
        let ungrouped = repo.get("h-1").expect("get").expect("exists");
        assert_eq!(ungrouped.group_id, None);

        repo.apply_batch(
            &[("h-1".to_string(), ungrouped.updated_at)],
            BatchOperation::Delete,
            400,
        )
        .expect("delete commits");
        assert!(repo.get("h-1").expect("get").is_none());
        assert!(repo.get("h-2").expect("get").is_some());
    }

    #[test]
    fn apply_batch_rejects_empty_invalid_and_unknown_targets() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostRepository::new(&db);
        assert!(matches!(
            repo.apply_batch(&[], BatchOperation::Delete, 1),
            Err(StorageError::Validation(ref field)) if field == "selection"
        ));
        assert!(matches!(
            repo.apply_batch(&[("missing".to_string(), 1)], BatchOperation::Delete, 1),
            Err(StorageError::Conflict)
        ));
        assert!(matches!(
            repo.apply_batch(
                &[("h-1".to_string(), 1)],
                BatchOperation::MoveToGroup(Some("")),
                1
            ),
            Err(StorageError::Validation(ref field)) if field == "group_id"
        ));
    }
}
