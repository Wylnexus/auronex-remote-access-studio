//! Host groups (PRD §5: hosts are organized by group).
//!
//! Rules implemented here (RT-05-07 / RT-05-12):
//! - Deleting a group deletes only the group; its hosts are moved to the
//!   ungrouped area (`group_id = NULL`) inside one transaction — no host is
//!   ever deleted by a group deletion.
//! - Renaming uses the stable group id; host rows are untouched, so active
//!   connections (which reference host/profile ids) are unaffected.

use rusqlite::OptionalExtension;

use crate::storage::database::Database;
use crate::storage::error::StorageError;

/// Field caps. Candidate values (OPEN_QUESTIONS Q-04), enforced on writes.
pub const MAX_GROUP_ID_LEN: usize = 64;
pub const MAX_GROUP_NAME_LEN: usize = 255;

/// A host group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub updated_at: i64,
}

impl Group {
    /// Validates id/name before any database access.
    pub fn validate(&self) -> Result<(), StorageError> {
        if self.id.is_empty() || self.id.len() > MAX_GROUP_ID_LEN {
            return Err(StorageError::Validation("group_id".to_string()));
        }
        if self.name.is_empty() || self.name.len() > MAX_GROUP_NAME_LEN {
            return Err(StorageError::Validation("group_name".to_string()));
        }
        Ok(())
    }
}

/// Transactional CRUD over the `groups` table plus the group-deletion rule.
pub struct GroupRepository<'a> {
    db: &'a Database,
}

impl<'a> GroupRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        GroupRepository { db }
    }

    /// Inserts a new group inside a transaction.
    pub fn insert(&self, group: &Group) -> Result<(), StorageError> {
        group.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute(
            "INSERT INTO groups (id, name, updated_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![group.id, group.name, group.updated_at],
        )
        .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Fetches one group by id, or `None` when absent.
    pub fn get(&self, id: &str) -> Result<Option<Group>, StorageError> {
        let conn = self.db.conn();
        let mut statement = conn
            .prepare("SELECT id, name, updated_at FROM groups WHERE id = ?1")
            .map_err(StorageError::from_rusqlite)?;
        statement
            .query_row(rusqlite::params![id], |row| {
                Ok(Group {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    updated_at: row.get(2)?,
                })
            })
            .optional()
            .map_err(StorageError::from_rusqlite)
    }

    /// Lists all groups ordered by name for stable display.
    pub fn list(&self) -> Result<Vec<Group>, StorageError> {
        let conn = self.db.conn();
        let mut statement = conn
            .prepare("SELECT id, name, updated_at FROM groups ORDER BY name, id")
            .map_err(StorageError::from_rusqlite)?;
        let rows = statement
            .query_map([], |row| {
                Ok(Group {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    updated_at: row.get(2)?,
                })
            })
            .map_err(StorageError::from_rusqlite)?;
        let mut groups = Vec::new();
        for row in rows {
            groups.push(row.map_err(StorageError::from_rusqlite)?);
        }
        Ok(groups)
    }

    /// Renames a group by its stable id with optimistic-lock conflict
    /// detection (RT-05-12, RT-05-09). Host rows are not touched.
    pub fn rename(
        &self,
        id: &str,
        new_name: &str,
        expected_updated_at: i64,
        new_updated_at: i64,
    ) -> Result<(), StorageError> {
        if new_name.is_empty() || new_name.len() > MAX_GROUP_NAME_LEN {
            return Err(StorageError::Validation("group_name".to_string()));
        }
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let changed = tx
            .execute(
                "UPDATE groups SET name = ?2, updated_at = ?3 \
                 WHERE id = ?1 AND updated_at = ?4",
                rusqlite::params![id, new_name, new_updated_at, expected_updated_at],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Deletes a group and moves all of its hosts to the ungrouped area
    /// (`group_id = NULL`) in one transaction (RT-05-07).
    ///
    /// The group row is removed only after the host reassignment succeeds;
    /// any failure rolls the whole step back, so a group is never lost
    /// while its hosts still point at it.
    pub fn delete_keeping_hosts(&self, id: &str) -> Result<usize, StorageError> {
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let moved = tx
            .execute(
                "UPDATE hosts SET group_id = NULL WHERE group_id = ?1",
                rusqlite::params![id],
            )
            .map_err(StorageError::from_rusqlite)?;
        tx.execute("DELETE FROM groups WHERE id = ?1", rusqlite::params![id])
            .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)?;
        Ok(moved)
    }

    /// Counts hosts currently assigned to a group (UI listing support).
    pub fn host_count(&self, id: &str) -> Result<i64, StorageError> {
        let conn = self.db.conn();
        conn.query_row(
            "SELECT COUNT(*) FROM hosts WHERE group_id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .map_err(StorageError::from_rusqlite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::repositories::{Host, HostRepository};

    fn sample_group(id: &str) -> Group {
        Group {
            id: id.to_string(),
            name: format!("group-{id}"),
            updated_at: 100,
        }
    }

    fn sample_host(id: &str, group: Option<&str>) -> Host {
        Host {
            id: id.to_string(),
            name: format!("host-{id}"),
            group_id: group.map(str::to_string),
            address: "192.168.1.10".to_string(),
            port: 22,
            username: "deploy".to_string(),
            tags_json: "[]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at: 100,
        }
    }

    #[test]
    fn insert_then_get_returns_same_group() {
        let db = Database::open_in_memory().expect("opens");
        let repo = GroupRepository::new(&db);
        repo.insert(&sample_group("g-1")).expect("insert succeeds");
        let loaded = repo.get("g-1").expect("get succeeds").expect("exists");
        assert_eq!(loaded, sample_group("g-1"));
    }

    #[test]
    fn list_orders_groups_by_name() {
        let db = Database::open_in_memory().expect("opens");
        let repo = GroupRepository::new(&db);
        let mut zeta = sample_group("g-2");
        zeta.name = "zeta".to_string();
        let mut alpha = sample_group("g-1");
        alpha.name = "alpha".to_string();
        repo.insert(&zeta).expect("insert succeeds");
        repo.insert(&alpha).expect("insert succeeds");
        let names: Vec<String> = repo
            .list()
            .expect("list succeeds")
            .into_iter()
            .map(|group| group.name)
            .collect();
        assert_eq!(names, vec!["alpha".to_string(), "zeta".to_string()]);
    }

    #[test]
    fn rename_updates_name_without_touching_hosts() {
        let db = Database::open_in_memory().expect("opens");
        let groups = GroupRepository::new(&db);
        let hosts = HostRepository::new(&db);
        groups
            .insert(&sample_group("g-1"))
            .expect("insert succeeds");
        hosts
            .insert(&sample_host("h-1", Some("g-1")))
            .expect("host insert succeeds");

        groups
            .rename("g-1", "production", 100, 200)
            .expect("rename commits");
        let renamed = groups.get("g-1").expect("get succeeds").expect("exists");
        assert_eq!(renamed.name, "production");
        assert_eq!(renamed.updated_at, 200);
        // The stable id means the host still points at the same group.
        let host = hosts.get("h-1").expect("get succeeds").expect("exists");
        assert_eq!(host.group_id.as_deref(), Some("g-1"));
    }

    #[test]
    fn rename_with_stale_version_conflicts() {
        let db = Database::open_in_memory().expect("opens");
        let repo = GroupRepository::new(&db);
        repo.insert(&sample_group("g-1")).expect("insert succeeds");
        let error = repo
            .rename("g-1", "other", 999, 1000)
            .expect_err("stale version must conflict");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
    }

    #[test]
    fn delete_group_moves_hosts_to_ungrouped_and_keeps_them() {
        let db = Database::open_in_memory().expect("opens");
        let groups = GroupRepository::new(&db);
        let hosts = HostRepository::new(&db);
        groups
            .insert(&sample_group("g-1"))
            .expect("insert succeeds");
        hosts
            .insert(&sample_host("h-1", Some("g-1")))
            .expect("insert succeeds");
        hosts
            .insert(&sample_host("h-2", Some("g-1")))
            .expect("insert succeeds");
        hosts
            .insert(&sample_host("h-3", None))
            .expect("insert succeeds");

        let moved = groups.delete_keeping_hosts("g-1").expect("delete succeeds");
        assert_eq!(moved, 2, "both grouped hosts were reassigned");

        // The group is gone, but every host survives, ungrouped.
        assert!(groups.get("g-1").expect("get succeeds").is_none());
        for id in ["h-1", "h-2", "h-3"] {
            let host = hosts.get(id).expect("get succeeds").expect("exists");
            assert_eq!(
                host.group_id, None,
                "host {id} must be ungrouped after group deletion"
            );
        }
    }

    #[test]
    fn delete_missing_group_moves_nothing() {
        let db = Database::open_in_memory().expect("opens");
        let repo = GroupRepository::new(&db);
        let moved = repo
            .delete_keeping_hosts("missing")
            .expect("delete succeeds trivially");
        assert_eq!(moved, 0);
    }

    #[test]
    fn host_count_reflects_assignment() {
        let db = Database::open_in_memory().expect("opens");
        let groups = GroupRepository::new(&db);
        let hosts = HostRepository::new(&db);
        groups
            .insert(&sample_group("g-1"))
            .expect("insert succeeds");
        assert_eq!(groups.host_count("g-1").expect("count succeeds"), 0);
        hosts
            .insert(&sample_host("h-1", Some("g-1")))
            .expect("insert succeeds");
        assert_eq!(groups.host_count("g-1").expect("count succeeds"), 1);
    }

    #[test]
    fn oversize_group_name_is_rejected_before_write() {
        let db = Database::open_in_memory().expect("opens");
        let repo = GroupRepository::new(&db);
        let mut group = sample_group("g-1");
        group.name = "x".repeat(MAX_GROUP_NAME_LEN + 1);
        let error = repo
            .insert(&group)
            .expect_err("oversize name must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "group_name"),
            "got {error:?}"
        );
        assert!(repo.list().expect("list succeeds").is_empty());
    }
}
