//! Host management commands (PRD §5 / RT-05-02/03/04/06/08/09).
//!
//! These commands expose host configuration only. No password, private
//! key, passphrase, token or OS credential value is ever accepted or
//! returned; `credential_ref` (an opaque handle) is deliberately excluded
//! from the view DTO because the list UI does not need it.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::State;

use crate::app::state::AppState;
use crate::commands::credential_commands::{delete_saved_password_for_host_id, keychain_store};
use auronex_core::domain::host_service::{
    filter_hosts, preview_batch, BatchAction, HostQuery, SortField, SortSpec,
};
use auronex_core::storage::repositories::host_repository::BatchOperation;
use auronex_core::storage::{Host, HostRepository, StorageError};

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Safe, display-only projection of a host. No credential field.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostView {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub tags_json: String,
    /// 是否已在系统钥匙串保存密码（非秘密；仅用于 UI 提示/自动连接）。
    pub has_saved_password: bool,
    pub favorite: bool,
    pub last_connected_at: Option<i64>,
    pub updated_at: i64,
}

impl From<&Host> for HostView {
    fn from(host: &Host) -> Self {
        HostView {
            id: host.id.clone(),
            name: host.name.clone(),
            group_id: host.group_id.clone(),
            address: host.address.clone(),
            port: host.port,
            username: host.username.clone(),
            tags_json: host.tags_json.clone(),
            has_saved_password: host.credential_ref.is_some(),
            favorite: host.favorite,
            last_connected_at: host.last_connected_at,
            updated_at: host.updated_at,
        }
    }
}

/// Input for create/update. Only non-secret fields; there is no field for
/// a password, key content or passphrase (RT-06-03/04).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct HostInput {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub tags_json: String,
    pub favorite: bool,
}

impl HostInput {
    /// Builds a host from user-editable fields.
    ///
    /// `credential_ref` is deliberately *not* accepted from the client:
    /// callers pass the stored handle explicitly so editing unrelated
    /// fields never drops a previously saved credential reference
    /// (verifier7 issue 1). A new host starts with `None`.
    fn into_host(
        self,
        now: i64,
        last_connected_at: Option<i64>,
        credential_ref: Option<String>,
    ) -> Host {
        Host {
            id: self.id,
            name: self.name,
            group_id: self.group_id,
            address: self.address,
            port: self.port,
            username: self.username,
            tags_json: self.tags_json,
            credential_ref,
            favorite: self.favorite,
            last_connected_at,
            updated_at: now,
        }
    }
}

/// Lists all hosts, newest-stored first by stable name (RT-05-02).
#[tauri::command(rename_all = "camelCase")]
pub fn list_hosts(state: State<'_, AppState>) -> Result<Vec<HostView>, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let repo = HostRepository::new(&db);
    let hosts = repo.list().map_err(|e| e.to_string())?;
    Ok(hosts.iter().map(HostView::from).collect())
}

/// Searches/filters/sorts hosts. `text`, `group_id`, `favorite_only`,
/// `sort_field` and `descending` are all optional with safe defaults
/// (RT-05-03/04).
#[tauri::command(rename_all = "camelCase")]
pub fn search_hosts(
    state: State<'_, AppState>,
    text: Option<String>,
    group_id: Option<String>,
    favorite_only: Option<bool>,
    sort_field: Option<String>,
    descending: Option<bool>,
) -> Result<Vec<HostView>, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let repo = HostRepository::new(&db);
    let hosts = repo.list().map_err(|e| e.to_string())?;
    let field = match sort_field.as_deref() {
        None => SortField::Name,
        Some(value) => SortField::parse(value).ok_or_else(|| "invalid sort field".to_string())?,
    };
    let sort = SortSpec {
        field,
        descending: descending.unwrap_or(false),
    };
    let query = HostQuery {
        text: text.unwrap_or_default(),
        group_id,
        favorite_only: favorite_only.unwrap_or(false),
    };
    // Profile labels are not yet persisted in a dedicated profile-name
    // column; the empty map is an explicit placeholder for that search
    // facet rather than a silent omission.
    let labels: HashMap<String, String> = HashMap::new();
    let filtered = filter_hosts(&hosts, &query, sort, &labels);
    Ok(filtered.iter().map(HostView::from).collect())
}

/// Creates a host. Validation happens in `Host::validate` before any
/// write; only a successful commit returns success (RT-11-05).
#[tauri::command(rename_all = "camelCase")]
pub fn create_host(state: State<'_, AppState>, input: HostInput) -> Result<HostView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    // New hosts have no saved credential reference yet.
    let host = input.into_host(now_secs(), None, None);
    HostRepository::new(&db)
        .insert(&host)
        .map_err(|e| e.to_string())?;
    Ok(HostView::from(&host))
}

/// Updates a host only if `expected_updated_at` still matches the stored
/// version; stale edits return a conflict (RT-05-09).
#[tauri::command(rename_all = "camelCase")]
pub fn update_host(
    state: State<'_, AppState>,
    input: HostInput,
    expected_updated_at: i64,
) -> Result<HostView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let repo = HostRepository::new(&db);
    let existing = repo
        .get(&input.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| StorageError::Validation("unknown_host".to_string()).to_string())?;
    // Preserve the opaque credential handle and connection history: the
    // client cannot see or set them, so an edit must not erase them.
    let host = input.into_host(
        now_secs(),
        existing.last_connected_at,
        existing.credential_ref.clone(),
    );
    repo.update(&host, expected_updated_at)
        .map_err(|e| e.to_string())?;
    // 主机被编辑（地址/端口/用户名可能已变化）后，旧的内存缓存密码不再可靠，
    // 下次连接会重新从系统钥匙串读取并按需授权。
    state.forget_saved_password(&host.id);
    Ok(HostView::from(&host))
}

/// Marks/unmarks a host as favourite with a version check.
#[tauri::command(rename_all = "camelCase")]
pub fn set_host_favorite(
    state: State<'_, AppState>,
    id: String,
    favorite: bool,
    expected_updated_at: i64,
) -> Result<HostView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let repo = HostRepository::new(&db);
    let changed = repo
        .apply_batch(
            &[(id.clone(), expected_updated_at)],
            BatchOperation::SetFavorite(favorite),
            now_secs(),
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err(StorageError::Conflict.to_string());
    }
    let host = repo
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| StorageError::Conflict.to_string())?;
    Ok(HostView::from(&host))
}

/// Copies a host to a new id/name. The duplicate never inherits the
/// credential reference or connection history (RT-05-06).
#[tauri::command(rename_all = "camelCase")]
pub fn duplicate_host(
    state: State<'_, AppState>,
    source_id: String,
    new_id: String,
    new_name: String,
) -> Result<HostView, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let repo = HostRepository::new(&db);
    let source = repo
        .get(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| StorageError::Validation("unknown_host".to_string()).to_string())?;
    let copy = auronex_core::domain::host_service::copy_host(&source, new_id, new_name, now_secs())
        .map_err(|e| e.to_string())?;
    repo.insert(&copy).map_err(|e| e.to_string())?;
    Ok(HostView::from(&copy))
}

/// Deletes a batch of hosts given exactly the selected id/version pairs.
/// Stale or unknown targets abort the whole operation (RT-05-08/09).
#[tauri::command(rename_all = "camelCase")]
pub fn delete_hosts(
    state: State<'_, AppState>,
    targets: Vec<(String, i64)>,
) -> Result<usize, String> {
    let db = state.require_db().map_err(str::to_string)?;
    if targets.is_empty() {
        return Err(StorageError::Validation("selection".to_string()).to_string());
    }
    let repo = HostRepository::new(&db);
    // 记录将删除且保存过密码的主机，删除成功后尽力清理系统钥匙串条目。
    let target_ids: std::collections::HashSet<&str> =
        targets.iter().map(|(id, _)| id.as_str()).collect();
    let saved_host_ids: Vec<String> = repo
        .list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|host| host.credential_ref.is_some() && target_ids.contains(host.id.as_str()))
        .map(|host| host.id)
        .collect();
    if let Err(error) = repo.apply_batch(&targets, BatchOperation::Delete, now_secs()) {
        // 批量删除失败（并发冲突等）时不得清除仍存在主机的缓存。
        return Err(error.to_string());
    }
    let deleted = targets.len();
    // 删除成功后，无论是否保存过密码/钥匙串是否可用，都已失效的进程内密码缓存必须清除。
    for (host_id, _) in &targets {
        state.forget_saved_password(host_id);
    }
    if !saved_host_ids.is_empty() {
        match keychain_store() {
            Ok(store) => {
                for host_id in saved_host_ids {
                    if delete_saved_password_for_host_id(&store, &host_id).is_err() {
                        // 仅记录稳定事件；不影响已删除主机的返回，也不记录秘密。
                        state
                            .runtime
                            .record("credential", "cleanup", "delete_failed");
                    }
                }
            }
            Err(_) => {
                state
                    .runtime
                    .record("credential", "cleanup", "store_unavailable");
            }
        }
    }
    Ok(deleted)
}

/// Previews a batch operation before the user confirms it. Shows exactly
/// the explicitly supplied ids, never hosts inferred from a search/group
/// (RT-05-08). Returns a display string, never a secret.
#[tauri::command(rename_all = "camelCase")]
pub fn batch_hosts(
    state: State<'_, AppState>,
    ids: Vec<String>,
    action: String,
) -> Result<String, String> {
    let db = state.require_db().map_err(str::to_string)?;
    let hosts = HostRepository::new(&db).list().map_err(|e| e.to_string())?;
    let preview_action = match action.as_str() {
        "delete" => BatchAction::Delete,
        "favorite" => BatchAction::SetFavorite(true),
        "unfavorite" => BatchAction::SetFavorite(false),
        "ungroup" => BatchAction::MoveToGroup(None),
        other => {
            return Err(
                StorageError::Validation(format!("unknown_batch_action: {other}")).to_string(),
            )
        }
    };
    let preview = preview_batch(&hosts, &ids, &preview_action).map_err(|e| e.to_string())?;
    Ok(format!(
        "{}: {} — {}",
        preview.action,
        preview.targets.join(", "),
        preview.impact
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_view_serializes_to_the_frontend_camel_case_contract() {
        let host = Host {
            id: "h-1".to_string(),
            name: "Box".to_string(),
            group_id: Some("g-1".to_string()),
            address: "10.0.0.1".to_string(),
            port: 22,
            username: "deploy".to_string(),
            tags_json: "[\"prod\"]".to_string(),
            credential_ref: Some("oskey://secret-handle".to_string()),
            favorite: true,
            last_connected_at: Some(100),
            updated_at: 200,
        };
        let json = serde_json::to_string(&HostView::from(&host)).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
        // Frontend TS interface uses camelCase; snake_case would be a
        // silent contract break (RT-05-02/03).
        for key in [
            "id",
            "name",
            "groupId",
            "address",
            "port",
            "username",
            "tagsJson",
            "favorite",
            "lastConnectedAt",
            "updatedAt",
        ] {
            assert!(value.get(key).is_some(), "missing contract field {key}");
        }
        assert!(value.get("group_id").is_none());
        assert!(value.get("tags_json").is_none());
        // Most importantly: the credential reference never crosses IPC.
        let text = value.to_string();
        assert!(!text.contains("credential"), "{text}");
        assert!(!text.contains("oskey"), "{text}");
    }

    #[test]
    fn host_input_deserializes_from_the_frontend_camel_case_contract() {
        let input: HostInput = serde_json::from_str(
            r#"{
                "id": "h-1", "name": "Box", "groupId": null,
                "address": "10.0.0.1", "port": 22, "username": "deploy",
                "tagsJson": "[]", "favorite": false
            }"#,
        )
        .expect("frontend-shaped input deserializes");
        assert_eq!(input.tags_json, "[]");
        assert_eq!(input.group_id, None);
        assert_eq!(input.port, 22);
        // There is no password/key field in the DTO at all.
        let rejected: Result<HostInput, _> = serde_json::from_str(
            r#"{
                "id": "h-1", "name": "Box", "groupId": null,
                "address": "10.0.0.1", "port": 22, "username": "deploy",
                "tagsJson": "[]", "favorite": false,
                "password": "should-not-be-accepted"
            }"#,
        );
        // A client attempting to push a password (or any unknown field)
        // must be rejected outright rather than silently accepted
        // (RT-06-03/04: no secret values cross the IPC boundary).
        assert!(rejected.is_err(), "secret-bearing input must be rejected");
    }

    #[test]
    fn into_host_preserves_the_stored_credential_reference_on_update() {
        // Editing an unrelated field must not drop a previously saved OS
        // credential handle (verifier7 issue 1). The handle is opaque and
        // not itself a secret value, but losing it breaks future logins.
        let input: HostInput = serde_json::from_str(
            r#"{
                "id": "h-1", "name": "Renamed", "groupId": null,
                "address": "10.0.0.1", "port": 22, "username": "deploy",
                "tagsJson": "[]", "favorite": false
            }"#,
        )
        .expect("valid input");
        let stored_ref = Some("oskey://saved-handle".to_string());
        let host = input.into_host(300, Some(100), stored_ref.clone());
        assert_eq!(host.credential_ref, stored_ref);
        assert_eq!(host.last_connected_at, Some(100));
        assert_eq!(host.name, "Renamed");
        assert_eq!(host.updated_at, 300);

        // A brand-new host starts without any handle.
        let new_input: HostInput = serde_json::from_str(
            r#"{
                "id": "h-2", "name": "New", "groupId": null,
                "address": "10.0.0.2", "port": 22, "username": "deploy",
                "tagsJson": "[]", "favorite": false
            }"#,
        )
        .expect("valid input");
        let new_host = new_input.into_host(400, None, None);
        assert_eq!(new_host.credential_ref, None);
    }
}
