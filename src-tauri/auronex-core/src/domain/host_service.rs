//! Host list domain rules (PRD §5 / RT-05-02/03/04/06/08).
//!
//! Pure logic only: it receives `Host` values from a repository and never
//! touches the UI, the database, or the OS (PROJECT_STRUCTURE §3). Two rules
//! are structural here:
//! - Search/filter never mutates the input and never widens a selection;
//!   batch previews operate **only** on the explicitly supplied ids, so a
//!   search result or a group can never silently expand what a user acts
//!   on (RT-05-08).
//! - Copying a host clears the credential reference and the connection
//!   history, so no secret or secret handle is inherited (RT-05-06).

use std::collections::{HashMap, HashSet};

use crate::storage::error::StorageError;
use crate::storage::repositories::Host;

/// Field to order the host list by. Candidate set derived from PRD §5 list
/// fields; stable secondary ordering by `id` is always applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortField {
    Name,
    Address,
    Port,
    Username,
    LastConnected,
    Favorite,
}

impl SortField {
    pub fn as_str(self) -> &'static str {
        match self {
            SortField::Name => "name",
            SortField::Address => "address",
            SortField::Port => "port",
            SortField::Username => "username",
            SortField::LastConnected => "last_connected",
            SortField::Favorite => "favorite",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "name" => Some(SortField::Name),
            "address" => Some(SortField::Address),
            "port" => Some(SortField::Port),
            "username" => Some(SortField::Username),
            "last_connected" => Some(SortField::LastConnected),
            "favorite" => Some(SortField::Favorite),
            _ => None,
        }
    }
}

/// A requested ordering. `descending` flips the primary comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub field: SortField,
    pub descending: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec {
            field: SortField::Name,
            descending: false,
        }
    }
}

/// Search/filter parameters. All text matching is case-insensitive
/// substring matching over name, address, username, tags and port; the
/// optional `profile_labels` map passed to [`filter_hosts`] adds the
/// "配置 profile" field without making this module depend on storage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostQuery {
    pub text: String,
    pub group_id: Option<String>,
    pub favorite_only: bool,
}

/// Returns the hosts matching `query`, then ordering them by `sort`.
///
/// The input slice is never modified. Text is trimmed before matching; an
/// empty query matches everything (subject to the other filters).
pub fn filter_hosts(
    hosts: &[Host],
    query: &HostQuery,
    sort: SortSpec,
    profile_labels: &HashMap<String, String>,
) -> Vec<Host> {
    let needle = query.text.trim().to_lowercase();
    let mut result: Vec<Host> = hosts
        .iter()
        .filter(|host| {
            if let Some(group) = &query.group_id {
                match &host.group_id {
                    Some(host_group) if host_group == group => {}
                    _ => return false,
                }
            }
            if query.favorite_only && !host.favorite {
                return false;
            }
            needle.is_empty() || matches_text(host, &needle, profile_labels)
        })
        .cloned()
        .collect();

    result.sort_by(|a, b| {
        let order = compare_field(a, b, sort.field);
        let order = if sort.descending {
            order.reverse()
        } else {
            order
        };
        if order == std::cmp::Ordering::Equal {
            a.id.cmp(&b.id)
        } else {
            order
        }
    });
    result
}

fn matches_text(host: &Host, needle: &str, profile_labels: &HashMap<String, String>) -> bool {
    host.name.to_lowercase().contains(needle)
        || host.address.to_lowercase().contains(needle)
        || host.username.to_lowercase().contains(needle)
        || host.tags_json.to_lowercase().contains(needle)
        || host.port.to_string().contains(needle)
        || profile_labels
            .get(&host.id)
            .is_some_and(|label| label.to_lowercase().contains(needle))
}

fn compare_field(a: &Host, b: &Host, field: SortField) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match field {
        SortField::Name => compare_text(&a.name, &b.name),
        SortField::Address => compare_text(&a.address, &b.address),
        SortField::Port => a.port.cmp(&b.port),
        SortField::Username => compare_text(&a.username, &b.username),
        // Hosts that have never been connected sort last ascending.
        SortField::LastConnected => match (a.last_connected_at, b.last_connected_at) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
        SortField::Favorite => a.favorite.cmp(&b.favorite),
    }
}

/// Case-insensitive text comparison for display, with a case-sensitive
/// tiebreak so the order stays deterministic before the `id` tiebreak.
fn compare_text(a: &str, b: &str) -> std::cmp::Ordering {
    let lower = a.to_lowercase().cmp(&b.to_lowercase());
    if lower == std::cmp::Ordering::Equal {
        a.cmp(b)
    } else {
        lower
    }
}

/// An action a user can apply to a batch of hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchAction {
    Delete,
    SetFavorite(bool),
    MoveToGroup(Option<String>),
}

impl BatchAction {
    pub fn label(&self) -> &'static str {
        match self {
            BatchAction::Delete => "delete hosts",
            BatchAction::SetFavorite(true) => "add to favorites",
            BatchAction::SetFavorite(false) => "remove from favorites",
            BatchAction::MoveToGroup(Some(_)) => "move to group",
            BatchAction::MoveToGroup(None) => "move to ungrouped",
        }
    }
}

/// What the UI must show *before* a batch action is confirmed.
///
/// `targets` contains exactly the explicitly selected ids (deduplicated),
/// never any additional hosts inferred from a search or a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchPreview {
    pub action: &'static str,
    pub targets: Vec<String>,
    pub impact: String,
}

/// Builds a confirmation preview for `action` over exactly `selected_ids`.
///
/// Unknown or duplicate ids are rejected instead of being quietly skipped,
/// so the displayed impact cannot disagree with what will actually happen.
pub fn preview_batch(
    hosts: &[Host],
    selected_ids: &[String],
    action: &BatchAction,
) -> Result<BatchPreview, StorageError> {
    if selected_ids.is_empty() {
        return Err(StorageError::Validation("selection".to_string()));
    }
    let available: HashSet<&str> = hosts.iter().map(|host| host.id.as_str()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut targets = Vec::with_capacity(selected_ids.len());
    for id in selected_ids {
        if !available.contains(id.as_str()) {
            return Err(StorageError::Validation("selection_unknown".to_string()));
        }
        if !seen.insert(id.as_str()) {
            return Err(StorageError::Validation("selection_duplicate".to_string()));
        }
        targets.push(id.clone());
    }
    let impact = format!("{} host(s) will be affected", targets.len());
    Ok(BatchPreview {
        action: action.label(),
        targets,
        impact,
    })
}

/// Copies a host to a fresh identity. The credential reference (a handle
/// into the OS secure store) and connection history are **not** copied, so
/// the duplicate starts unauthenticated and cannot inherit a secret
/// (RT-05-06). No other field is silently dropped.
pub fn copy_host(
    source: &Host,
    new_id: String,
    new_name: String,
    now: i64,
) -> Result<Host, StorageError> {
    if new_id.is_empty() || new_id == source.id {
        return Err(StorageError::Validation("id".to_string()));
    }
    if new_name.is_empty() {
        return Err(StorageError::Validation("name".to_string()));
    }
    if now < 0 {
        return Err(StorageError::Validation("updated_at".to_string()));
    }
    let mut copy = source.clone();
    copy.id = new_id;
    copy.name = new_name;
    copy.credential_ref = None;
    copy.last_connected_at = None;
    copy.updated_at = now;
    copy.validate()?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str, name: &str, address: &str, group: Option<&str>) -> Host {
        Host {
            id: id.to_string(),
            name: name.to_string(),
            group_id: group.map(str::to_string),
            address: address.to_string(),
            port: 22,
            username: "deploy".to_string(),
            tags_json: "[\"prod\"]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at: 100,
        }
    }

    fn sample_hosts() -> Vec<Host> {
        let mut alpha = host("h-1", "Alpha", "10.0.0.1", Some("g-1"));
        alpha.favorite = true;
        alpha.last_connected_at = Some(200);
        let mut beta = host("h-2", "beta", "192.168.1.5", None);
        beta.username = "viewer".to_string();
        beta.tags_json = "[\"dev\"]".to_string();
        let mut gamma = host("h-3", "Gamma box", "10.0.0.9", Some("g-1"));
        gamma.port = 2222;
        gamma.username = "operator".to_string();
        gamma.tags_json = "[\"release\"]".to_string();
        vec![alpha, beta, gamma]
    }

    #[test]
    fn sort_field_parses_only_the_whitelist() {
        for (text, field) in [
            ("name", SortField::Name),
            ("address", SortField::Address),
            ("port", SortField::Port),
            ("username", SortField::Username),
            ("last_connected", SortField::LastConnected),
            ("favorite", SortField::Favorite),
        ] {
            assert_eq!(SortField::parse(text), Some(field));
            assert_eq!(field.as_str(), text);
        }
        assert_eq!(SortField::parse("credential_ref"), None);
        assert_eq!(SortField::parse("password"), None);
        assert_eq!(SortField::parse(""), None);
    }

    #[test]
    fn search_matches_name_address_username_tags_and_port_case_insensitively() {
        let hosts = sample_hosts();
        let empty = HostQuery::default();
        assert_eq!(
            filter_hosts(&hosts, &empty, SortSpec::default(), &HashMap::new()).len(),
            3
        );
        for needle in [
            "ALPHA",
            "10.0.0.1",
            "deploy",
            "PROD",
            "2222",
            "  operator  ",
        ] {
            let query = HostQuery {
                text: needle.to_string(),
                ..HostQuery::default()
            };
            let found = filter_hosts(&hosts, &query, SortSpec::default(), &HashMap::new());
            assert_eq!(found.len(), 1, "{needle:?} must match exactly one host");
        }
    }

    #[test]
    fn search_can_include_the_profile_label_field() {
        let hosts = sample_hosts();
        let mut labels = HashMap::new();
        labels.insert("h-2".to_string(), "Staging Profile".to_string());
        let query = HostQuery {
            text: "staging".to_string(),
            ..HostQuery::default()
        };
        let found = filter_hosts(&hosts, &query, SortSpec::default(), &labels);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "h-2");
    }

    #[test]
    fn filter_by_group_and_favorite_does_not_mutate_input() {
        let hosts = sample_hosts();
        let query = HostQuery {
            group_id: Some("g-1".to_string()),
            ..HostQuery::default()
        };
        let found = filter_hosts(&hosts, &query, SortSpec::default(), &HashMap::new());
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|h| h.group_id.as_deref() == Some("g-1")));

        let favorites = filter_hosts(
            &hosts,
            &HostQuery {
                favorite_only: true,
                ..HostQuery::default()
            },
            SortSpec::default(),
            &HashMap::new(),
        );
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].id, "h-1");
        // Input untouched by any filter.
        assert_eq!(hosts.len(), 3);
        assert!(!hosts[1].favorite);
    }

    #[test]
    fn sorting_is_stable_with_an_id_tiebreak() {
        let hosts = sample_hosts();
        let ascending = filter_hosts(
            &hosts,
            &HostQuery::default(),
            SortSpec {
                field: SortField::Name,
                descending: false,
            },
            &HashMap::new(),
        );
        let names: Vec<&str> = ascending.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "beta", "Gamma box"]);

        let descending = filter_hosts(
            &hosts,
            &HostQuery::default(),
            SortSpec {
                field: SortField::Name,
                descending: true,
            },
            &HashMap::new(),
        );
        let names: Vec<&str> = descending.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["Gamma box", "beta", "Alpha"]);

        // Ties on favorite/id: never-connected sorts last ascending.
        let by_favorite = filter_hosts(
            &hosts,
            &HostQuery::default(),
            SortSpec {
                field: SortField::Favorite,
                descending: false,
            },
            &HashMap::new(),
        );
        let ids: Vec<&str> = by_favorite.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, vec!["h-2", "h-3", "h-1"]);
    }

    #[test]
    fn last_connected_sort_places_never_connected_last() {
        let hosts = sample_hosts();
        let sorted = filter_hosts(
            &hosts,
            &HostQuery::default(),
            SortSpec {
                field: SortField::LastConnected,
                descending: false,
            },
            &HashMap::new(),
        );
        let ids: Vec<&str> = sorted.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, vec!["h-1", "h-2", "h-3"]);
    }

    #[test]
    fn batch_preview_uses_exactly_the_selected_ids() {
        let hosts = sample_hosts();
        let selected = vec!["h-3".to_string()];
        let preview = preview_batch(&hosts, &selected, &BatchAction::Delete).expect("preview");
        assert_eq!(preview.targets, selected);
        assert_eq!(preview.action, "delete hosts");
        assert!(preview.impact.contains('1'));
        assert!(
            !preview.targets.iter().any(|id| id == "h-1"),
            "a search result or group must not widen the selection (RT-05-08)"
        );
    }

    #[test]
    fn batch_preview_rejects_empty_unknown_and_duplicate_selections() {
        let hosts = sample_hosts();
        assert!(matches!(
            preview_batch(&hosts, &[], &BatchAction::Delete),
            Err(StorageError::Validation(ref field)) if field == "selection"
        ));
        assert!(matches!(
            preview_batch(&hosts, &["nope".to_string()], &BatchAction::Delete),
            Err(StorageError::Validation(ref field)) if field == "selection_unknown"
        ));
        assert!(matches!(
            preview_batch(
                &hosts,
                &["h-1".to_string(), "h-1".to_string()],
                &BatchAction::Delete
            ),
            Err(StorageError::Validation(ref field)) if field == "selection_duplicate"
        ));
    }

    #[test]
    fn batch_action_labels_are_short_and_have_no_secrets() {
        let actions = [
            BatchAction::Delete,
            BatchAction::SetFavorite(true),
            BatchAction::SetFavorite(false),
            BatchAction::MoveToGroup(Some("g-1".to_string())),
            BatchAction::MoveToGroup(None),
        ];
        for action in actions {
            let label = action.label();
            assert!(!label.is_empty());
            assert!(label.len() <= 40);
            assert!(!label.to_lowercase().contains("password"));
            assert!(!label.to_lowercase().contains("secret"));
        }
    }

    #[test]
    fn copy_host_creates_a_fresh_id_without_credentials_or_history() {
        let mut source = host("h-1", "Original", "10.0.0.1", Some("g-1"));
        source.credential_ref = Some("oskey://main".to_string());
        source.favorite = true;
        source.last_connected_at = Some(1_700_000_000);
        let copy = copy_host(&source, "h-2".to_string(), "Copy".to_string(), 500).expect("copy");
        assert_eq!(copy.id, "h-2");
        assert_ne!(copy.id, source.id);
        assert_eq!(copy.name, "Copy");
        assert_eq!(copy.credential_ref, None, "secret handle never inherited");
        assert_eq!(copy.last_connected_at, None, "history never inherited");
        assert_eq!(copy.group_id, source.group_id);
        assert_eq!(copy.address, source.address);
        assert!(copy.favorite);
        assert_eq!(copy.updated_at, 500);
        // Source is unchanged.
        assert_eq!(source.credential_ref.as_deref(), Some("oskey://main"));
    }

    #[test]
    fn copy_host_rejects_same_id_empty_name_and_bad_time() {
        let source = host("h-1", "Original", "10.0.0.1", None);
        assert!(matches!(
            copy_host(&source, "h-1".to_string(), "Copy".to_string(), 1),
            Err(StorageError::Validation(ref field)) if field == "id"
        ));
        assert!(matches!(
            copy_host(&source, "".to_string(), "Copy".to_string(), 1),
            Err(StorageError::Validation(ref field)) if field == "id"
        ));
        assert!(matches!(
            copy_host(&source, "h-2".to_string(), "".to_string(), 1),
            Err(StorageError::Validation(ref field)) if field == "name"
        ));
        assert!(matches!(
            copy_host(&source, "h-2".to_string(), "Copy".to_string(), -1),
            Err(StorageError::Validation(ref field)) if field == "updated_at"
        ));
    }
}
