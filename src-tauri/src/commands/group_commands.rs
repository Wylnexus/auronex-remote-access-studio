//! Host group IPC commands (PRD §5 / RT-05-01/07/12).
//!
//! Groups are persisted in the `groups` table and exposed so the left host
//! navigation can render group sections and the host form can assign a host
//! to a group. Deleting a group never deletes hosts: they move to the
//! ungrouped area inside one transaction (RT-05-07).

use std::time::{SystemTime, UNIX_EPOCH};

use tauri::State;

use crate::app::state::AppState;
use auronex_core::domain::group::{Group, GroupRepository, MAX_GROUP_ID_LEN, MAX_GROUP_NAME_LEN};
use auronex_core::storage::error::StorageError;
use auronex_core::storage::Database;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Safe display projection of a group.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GroupView {
    pub id: String,
    pub name: String,
    pub updated_at: i64,
}

impl From<&Group> for GroupView {
    fn from(group: &Group) -> Self {
        GroupView {
            id: group.id.clone(),
            name: group.name.clone(),
            updated_at: group.updated_at,
        }
    }
}

fn validate_group_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_GROUP_ID_LEN {
        return Err(StorageError::Validation("group_id".to_string()).to_string());
    }
    Ok(())
}

fn validate_group_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_GROUP_NAME_LEN {
        return Err(StorageError::Validation("group_name".to_string()).to_string());
    }
    Ok(trimmed.to_string())
}

fn list_groups_for_db(db: &Database) -> Result<Vec<GroupView>, String> {
    let groups = GroupRepository::new(db)
        .list()
        .map_err(|error| error.to_string())?;
    Ok(groups.iter().map(GroupView::from).collect())
}

fn create_group_for_db(db: &Database, id: &str, name: &str, now: i64) -> Result<GroupView, String> {
    validate_group_id(id)?;
    let name = validate_group_name(name)?;
    let group = Group {
        id: id.to_string(),
        name,
        updated_at: now,
    };
    GroupRepository::new(db)
        .insert(&group)
        .map_err(|error| error.to_string())?;
    Ok(GroupView::from(&group))
}

fn rename_group_for_db(
    db: &Database,
    id: &str,
    name: &str,
    expected_updated_at: i64,
    now: i64,
) -> Result<GroupView, String> {
    validate_group_id(id)?;
    let name = validate_group_name(name)?;
    let repo = GroupRepository::new(db);
    let existing = repo
        .get(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| StorageError::Validation("unknown_group".to_string()).to_string())?;
    if existing.updated_at != expected_updated_at {
        return Err(StorageError::Conflict.to_string());
    }
    repo.rename(id, &name, expected_updated_at, now)
        .map_err(|error| error.to_string())?;
    Ok(GroupView {
        id: id.to_string(),
        name,
        updated_at: now,
    })
}

fn delete_group_for_db(db: &Database, id: &str, expected_updated_at: i64) -> Result<usize, String> {
    validate_group_id(id)?;
    let repo = GroupRepository::new(db);
    let existing = repo
        .get(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| StorageError::Validation("unknown_group".to_string()).to_string())?;
    if existing.updated_at != expected_updated_at {
        return Err(StorageError::Conflict.to_string());
    }
    repo.delete_keeping_hosts(id)
        .map_err(|error| error.to_string())
}

/// Lists groups ordered by name (stable id tiebreak).
#[tauri::command(rename_all = "camelCase")]
pub fn list_groups(state: State<'_, AppState>) -> Result<Vec<GroupView>, String> {
    let db = state.require_db().map_err(str::to_string)?;
    list_groups_for_db(&db)
}

/// Creates a group with a caller-supplied stable id (frontend generates a
/// UUID; validated for length, never trusted for anything else).
#[tauri::command(rename_all = "camelCase")]
pub fn create_group(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<GroupView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    create_group_for_db(&db, &id, &name, now_secs())
}

/// Renames a group with optimistic-lock conflict detection; hosts keep
/// pointing at the stable group id (RT-05-12).
#[tauri::command(rename_all = "camelCase")]
pub fn rename_group(
    state: State<'_, AppState>,
    id: String,
    name: String,
    expected_updated_at: i64,
) -> Result<GroupView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    rename_group_for_db(&db, &id, &name, expected_updated_at, now_secs())
}

/// Deletes a group and moves its hosts to ungrouped; returns the number of
/// hosts moved (RT-05-07: hosts are never deleted with the group).
#[tauri::command(rename_all = "camelCase")]
pub fn delete_group(
    state: State<'_, AppState>,
    id: String,
    expected_updated_at: i64,
) -> Result<usize, String> {
    let db = state.require_db().map_err(str::to_string)?;
    delete_group_for_db(&db, &id, expected_updated_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auronex_core::storage::repositories::{Host, HostRepository};

    fn sample_host(id: &str, group: Option<&str>) -> Host {
        Host {
            id: id.to_string(),
            name: format!("host-{id}"),
            group_id: group.map(str::to_string),
            address: "10.0.0.1".to_string(),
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
    fn group_view_serializes_camel_case_contract() {
        let view = GroupView {
            id: "g-1".to_string(),
            name: "开发环境".to_string(),
            updated_at: 200,
        };
        let value: serde_json::Value = serde_json::to_value(&view).expect("serialize");
        assert_eq!(value["id"], "g-1");
        assert_eq!(value["name"], "开发环境");
        assert_eq!(value["updatedAt"], 200);
        assert!(value.get("updated_at").is_none());
    }

    #[test]
    fn create_list_and_rename_round_trip() {
        let db = Database::open_in_memory().expect("opens");
        let created = create_group_for_db(&db, "g-1", "  开发环境  ", 100).expect("create");
        assert_eq!(created.name, "开发环境");
        assert_eq!(created.updated_at, 100);

        create_group_for_db(&db, "g-2", "生产环境", 100).expect("create");
        let listed = list_groups_for_db(&db).expect("list");
        assert_eq!(
            listed
                .iter()
                .map(|group| group.name.as_str())
                .collect::<Vec<_>>(),
            vec!["开发环境", "生产环境"]
        );

        let renamed = rename_group_for_db(&db, "g-1", "测试环境", 100, 150).expect("rename");
        assert_eq!(renamed.name, "测试环境");
        assert_eq!(renamed.updated_at, 150);
        let fetched = GroupRepository::new(&db)
            .get("g-1")
            .expect("get")
            .expect("exists");
        assert_eq!(fetched.name, "测试环境");
    }

    #[test]
    fn create_rejects_empty_or_oversized_name_and_invalid_id() {
        let db = Database::open_in_memory().expect("opens");
        assert!(create_group_for_db(&db, "g-1", "   ", 100).is_err());
        let long = "组".repeat(MAX_GROUP_NAME_LEN + 1);
        assert!(create_group_for_db(&db, "g-2", &long, 100).is_err());
        let long_id = "g".repeat(MAX_GROUP_ID_LEN + 1);
        assert!(create_group_for_db(&db, &long_id, "ok", 100).is_err());
        assert!(create_group_for_db(&db, "", "ok", 100).is_err());
    }

    #[test]
    fn rename_unknown_and_stale_versions_fail() {
        let db = Database::open_in_memory().expect("opens");
        create_group_for_db(&db, "g-1", "开发环境", 100).expect("create");
        let unknown = rename_group_for_db(&db, "g-404", "x", 100, 200).expect_err("unknown");
        assert!(unknown.contains("unknown_group"), "got {unknown}");
        let stale = rename_group_for_db(&db, "g-1", "x", 999, 200).expect_err("stale");
        assert!(stale.to_lowercase().contains("concurrent"), "got {stale}");
    }

    #[test]
    fn delete_group_moves_hosts_to_ungrouped_and_never_deletes_them() {
        let db = Database::open_in_memory().expect("opens");
        create_group_for_db(&db, "g-1", "生产环境", 100).expect("create");
        let hosts = HostRepository::new(&db);
        hosts
            .insert(&sample_host("h-1", Some("g-1")))
            .expect("host");
        hosts
            .insert(&sample_host("h-2", Some("g-1")))
            .expect("host");
        hosts.insert(&sample_host("h-3", None)).expect("host");

        let moved = delete_group_for_db(&db, "g-1", 100).expect("delete");
        assert_eq!(moved, 2);
        assert!(list_groups_for_db(&db).expect("list").is_empty());
        let remaining = hosts.list().expect("list hosts");
        assert_eq!(
            remaining.len(),
            3,
            "hosts must not be deleted with the group"
        );
        for host in remaining {
            assert!(host.group_id.is_none(), "host {} not ungrouped", host.id);
        }
    }

    #[test]
    fn delete_unknown_or_stale_group_fails() {
        let db = Database::open_in_memory().expect("opens");
        create_group_for_db(&db, "g-1", "开发环境", 100).expect("create");
        let unknown = delete_group_for_db(&db, "g-404", 100).expect_err("unknown");
        assert!(unknown.contains("unknown_group"), "got {unknown}");
        let stale = delete_group_for_db(&db, "g-1", 50).expect_err("stale");
        assert!(stale.to_lowercase().contains("concurrent"), "got {stale}");
        assert_eq!(list_groups_for_db(&db).expect("list").len(), 1);
    }
}
