//! Backup export and restore with a strict, secret-free schema
//! (RT-11-12/13, PRD §11, ARCHITECTURE §11.1).
//!
//! - Export writes a versioned JSON document containing **only** whitelisted
//!   host fields. The credential *reference* (e.g. `oskey://main`) may be
//!   exported; credential secret values never exist in the database, so they
//!   can never leak into a backup (ADR-005).
//! - Restore parses input under the same whitelist (unknown top-level keys
//!   are rejected), validates every field, and swaps data inside a single
//!   transaction: any failure rolls back and the original rows are
//!   untouched (RT-11-13: keep the original data, never auto-overwrite).
//! - Input size is bounded before parsing; oversize input is rejected
//!   (AI_AGENT_RULES §3: every input has an upper bound).

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::storage::database::Database;
use crate::storage::error::StorageError;
use crate::storage::repositories::host_repository::{
    MAX_ADDRESS_LEN, MAX_CREDENTIAL_REF_LEN, MAX_GROUP_ID_LEN, MAX_ID_LEN, MAX_NAME_LEN,
    MAX_TAGS_JSON_LEN, MAX_USERNAME_LEN,
};

/// Backup document format version. Restores reject anything else so a
/// future format change cannot silently reinterpret old data.
pub const BACKUP_SCHEMA_VERSION: i64 = 1;

/// Hard cap on accepted backup input bytes. Candidate value; documented so
/// the bound is visible rather than assumed.
pub const MAX_BACKUP_BYTES: usize = 10_000_000;

/// One whitelisted host record inside a backup. Deliberately mirrors the
/// `hosts` table; no secret-bearing field exists to export. Unknown fields
/// are rejected so the whitelist cannot be smuggled around.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct BackupHost {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub tags: String,
    pub credential_ref: Option<String>,
    /// Favourite flag; defaults to `false` so backups written before the
    /// v4 schema migration still restore.
    #[serde(default)]
    pub favorite: bool,
    /// Last successful connection time; defaults to `None` for old backups.
    #[serde(default)]
    pub last_connected_at: Option<i64>,
    pub updated_at: i64,
}

/// Versioned backup document.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct BackupDocument {
    pub schema_version: i64,
    pub hosts: Vec<BackupHost>,
}

/// Exports every host row to `writer` as a versioned JSON document.
///
/// Only whitelisted fields are serialized; the result never contains a
/// credential secret value because the database does not hold any
/// (RT-11-03/12).
pub fn export_backup<W: Write>(db: &Database, writer: &mut W) -> Result<usize, StorageError> {
    let repo = crate::storage::repositories::HostRepository::new(db);
    let hosts = repo.list()?;
    let backup_hosts: Vec<BackupHost> = hosts
        .into_iter()
        .map(|host| BackupHost {
            id: host.id,
            name: host.name,
            group_id: host.group_id,
            address: host.address,
            port: host.port,
            username: host.username,
            tags: host.tags_json,
            credential_ref: host.credential_ref,
            favorite: host.favorite,
            last_connected_at: host.last_connected_at,
            updated_at: host.updated_at,
        })
        .collect();
    let count = backup_hosts.len();
    let document = BackupDocument {
        schema_version: BACKUP_SCHEMA_VERSION,
        hosts: backup_hosts,
    };
    let serialized = serde_json::to_string_pretty(&document).map_err(coarse_serde_reason)?;
    writer
        .write_all(serialized.as_bytes())
        .map_err(|error| StorageError::Io(coarse_io_reason(&error)))?;
    Ok(count)
}

/// Restores hosts from `reader` inside one transaction.
///
/// On any parse, validation, or write failure the transaction is rolled
/// back and the original rows are preserved untouched (RT-11-13). On
/// success the pre-restore copy is dropped within the same transaction.
/// Returns the number of restored rows.
pub fn restore_backup<R: Read>(db: &Database, reader: &mut R) -> Result<usize, StorageError> {
    // Bound the input before parsing: oversize input is refused outright.
    let mut raw = String::new();
    let mut limited = reader.take(MAX_BACKUP_BYTES as u64 + 1);
    limited
        .read_to_string(&mut raw)
        .map_err(|error| StorageError::Io(coarse_io_reason(&error)))?;
    if raw.len() > MAX_BACKUP_BYTES {
        return Err(StorageError::Validation("backup_size".to_string()));
    }

    // Strict parse: unknown fields are rejected by `deny_unknown_fields`.
    let document: BackupDocument = serde_json::from_str(&raw).map_err(coarse_serde_reason)?;
    if document.schema_version != BACKUP_SCHEMA_VERSION {
        return Err(StorageError::Validation("schema_version".to_string()));
    }
    // Validate every record before touching the database.
    for host in &document.hosts {
        validate_backup_host(host)?;
    }

    let mut conn = db.conn();
    let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;

    // Keep the original data inside the transaction: a full copy first, so
    // rollback (or a crash before commit) leaves the original rows intact.
    tx.execute(
        "CREATE TABLE hosts_restore_backup AS SELECT * FROM hosts",
        [],
    )
    .map_err(StorageError::from_rusqlite)?;
    tx.execute("DELETE FROM hosts", [])
        .map_err(StorageError::from_rusqlite)?;

    let mut restored = 0usize;
    for host in &document.hosts {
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
                host.tags,
                host.credential_ref,
                i64::from(host.favorite),
                host.last_connected_at,
                host.updated_at,
            ],
        )
        .map_err(StorageError::from_rusqlite)?;
        restored += 1;
    }

    // Everything validated and inserted: drop the safety copy and commit.
    tx.execute("DROP TABLE hosts_restore_backup", [])
        .map_err(StorageError::from_rusqlite)?;
    tx.commit().map_err(StorageError::from_rusqlite)?;
    Ok(restored)
}

/// Re-checks field caps for restored records. Mirrors the repository rules
/// so a crafted backup cannot smuggle unbounded fields past the whitelist
/// (AI_AGENT_RULES §3, SECURITY §8).
fn validate_backup_host(host: &BackupHost) -> Result<(), StorageError> {
    let check_len =
        |field: &'static str, value: &Option<String>, max: usize| -> Result<(), StorageError> {
            match value {
                Some(text) if text.is_empty() || text.len() > max => {
                    Err(StorageError::Validation(field.to_string()))
                }
                _ => Ok(()),
            }
        };
    let required = |field: &'static str, value: &str, max: usize| -> Result<(), StorageError> {
        if value.is_empty() || value.len() > max {
            Err(StorageError::Validation(field.to_string()))
        } else {
            Ok(())
        }
    };
    let checks = [
        required("id", &host.id, MAX_ID_LEN),
        required("name", &host.name, MAX_NAME_LEN),
        required("address", &host.address, MAX_ADDRESS_LEN),
        required("username", &host.username, MAX_USERNAME_LEN),
        check_len("group_id", &host.group_id, MAX_GROUP_ID_LEN),
        check_len(
            "credential_ref",
            &host.credential_ref,
            MAX_CREDENTIAL_REF_LEN,
        ),
    ];
    for check in checks {
        check?;
    }
    if host.tags.len() > MAX_TAGS_JSON_LEN {
        return Err(StorageError::Validation("tags".to_string()));
    }
    if matches!(host.last_connected_at, Some(ts) if ts < 0) {
        return Err(StorageError::Validation("last_connected_at".to_string()));
    }
    Ok(())
}

fn coarse_serde_reason(error: serde_json::Error) -> StorageError {
    // The JSON error text can echo input fragments; keep it coarse so no
    // unvetted content flows into error paths (SECURITY §8).
    let category = match error.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "data",
        serde_json::error::Category::Eof => "eof",
    };
    StorageError::Validation(format!("backup_format ({category})"))
}

fn coarse_io_reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "file not found".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => "io error".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::repositories::HostRepository;

    fn sample_host(id: &str, updated_at: i64) -> crate::storage::repositories::Host {
        crate::storage::repositories::Host {
            id: id.to_string(),
            name: format!("host-{id}"),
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

    fn seed_two_hosts(db: &Database) {
        let repo = HostRepository::new(db);
        repo.insert(&sample_host("h-1", 100)).expect("insert h-1");
        repo.insert(&sample_host("h-2", 200)).expect("insert h-2");
    }

    #[test]
    fn export_then_restore_round_trips_all_hosts() {
        let db = Database::open_in_memory().expect("in-memory database opens");
        seed_two_hosts(&db);

        let mut exported: Vec<u8> = Vec::new();
        let exported_count = export_backup(&db, &mut exported).expect("export succeeds");
        assert_eq!(exported_count, 2);

        // Fresh database: restore everything back.
        let restored_db = Database::open_in_memory().expect("opens");
        let mut reader: &[u8] = &exported;
        let restored_count = restore_backup(&restored_db, &mut reader).expect("restore succeeds");
        assert_eq!(restored_count, 2);

        let repo = HostRepository::new(&restored_db);
        assert_eq!(repo.list().expect("list succeeds").len(), 2);
        let loaded = repo.get("h-1").expect("get").expect("exists");
        assert_eq!(loaded.name, "host-h-1");
        assert_eq!(loaded.updated_at, 100);
        assert_eq!(loaded.credential_ref.as_deref(), Some("oskey://main"));
    }

    #[test]
    fn favorite_and_last_connected_round_trip_through_backup() {
        let db = Database::open_in_memory().expect("opens");
        let mut host = sample_host("h-1", 100);
        host.favorite = true;
        host.last_connected_at = Some(1_700_000_500);
        HostRepository::new(&db).insert(&host).expect("insert");

        let mut exported: Vec<u8> = Vec::new();
        export_backup(&db, &mut exported).expect("export");
        let restored_db = Database::open_in_memory().expect("opens");
        let mut reader: &[u8] = &exported;
        restore_backup(&restored_db, &mut reader).expect("restore");

        let loaded = HostRepository::new(&restored_db)
            .get("h-1")
            .expect("get")
            .expect("exists");
        assert!(loaded.favorite);
        assert_eq!(loaded.last_connected_at, Some(1_700_000_500));
    }

    #[test]
    fn old_backup_without_new_fields_restores_with_defaults() {
        // A backup produced before the v4 host columns existed has no
        // `favorite` / `last_connected_at` keys. `serde(default)` must let
        // it restore without losing data (RT-11-13 forward compatibility).
        let db = Database::open_in_memory().expect("opens");
        let old = r#"{
            "schema_version": 1,
            "hosts": [
                {"id":"h-1","name":"legacy","group_id":null,"address":"10.0.0.1",
                 "port":22,"username":"u","tags":"[]","credential_ref":null,
                 "updated_at":1}
            ]
        }"#;
        let mut reader = old.as_bytes();
        let restored = restore_backup(&db, &mut reader).expect("old backup restores");
        assert_eq!(restored, 1);
        let loaded = HostRepository::new(&db)
            .get("h-1")
            .expect("get")
            .expect("exists");
        assert_eq!(loaded.name, "legacy");
        assert!(!loaded.favorite);
        assert_eq!(loaded.last_connected_at, None);
    }

    #[test]
    fn negative_last_connected_in_backup_is_refused() {
        let db = Database::open_in_memory().expect("opens");
        let bad = r#"{
            "schema_version": 1,
            "hosts": [
                {"id":"h-1","name":"x","group_id":null,"address":"10.0.0.1",
                 "port":22,"username":"u","tags":"[]","credential_ref":null,
                 "favorite":false,"last_connected_at":-5,"updated_at":1}
            ]
        }"#;
        let mut reader = bad.as_bytes();
        let error = restore_backup(&db, &mut reader).expect_err("negative timestamp refused");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "last_connected_at"),
            "got {error:?}"
        );
        assert!(
            HostRepository::new(&db).list().expect("list").is_empty(),
            "no partial restore"
        );
    }

    #[test]
    fn export_contains_no_secret_like_content() {
        let db = Database::open_in_memory().expect("opens");
        seed_two_hosts(&db);
        let mut exported: Vec<u8> = Vec::new();
        export_backup(&db, &mut exported).expect("export succeeds");
        let text = String::from_utf8(exported).expect("utf-8 backup");
        for forbidden in [
            "password",
            "passphrase",
            "token",
            "secret",
            "-----BEGIN",
            "PRIVATE KEY",
        ] {
            assert!(
                !text.to_lowercase().contains(&forbidden.to_lowercase()),
                "backup must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn restore_failure_preserves_original_rows() {
        let db = Database::open_in_memory().expect("opens");
        seed_two_hosts(&db);

        // A payload with a duplicate primary key makes the second insert
        // fail mid-transaction.
        let bad = r#"{
            "schema_version": 1,
            "hosts": [
                {"id":"x-1","name":"a","group_id":null,"address":"10.0.0.1",
                 "port":22,"username":"u","tags":"[]","credential_ref":null,
                 "updated_at":1},
                {"id":"x-1","name":"b","group_id":null,"address":"10.0.0.2",
                 "port":22,"username":"u","tags":"[]","credential_ref":null,
                 "updated_at":2}
            ]
        }"#;
        let mut reader = bad.as_bytes();
        let error =
            restore_backup(&db, &mut reader).expect_err("duplicate id must fail the restore");
        assert!(
            matches!(error, StorageError::Sqlite(_)),
            "expected sqlite failure, got {error:?}"
        );

        // Original rows are intact: the transaction rolled back.
        let repo = HostRepository::new(&db);
        let hosts = repo.list().expect("list succeeds");
        assert_eq!(hosts.len(), 2, "original two hosts preserved");
        assert_eq!(hosts[0].name, "host-h-1");
        assert_eq!(hosts[1].name, "host-h-2");
    }

    #[test]
    fn restore_rejects_oversize_input_before_parsing() {
        let db = Database::open_in_memory().expect("opens");
        let oversized = "x".repeat(MAX_BACKUP_BYTES + 1);
        let mut reader = oversized.as_bytes();
        let error = restore_backup(&db, &mut reader).expect_err("oversize input must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field.contains("backup_size")),
            "got {error:?}"
        );
    }

    #[test]
    fn restore_rejects_unknown_top_level_fields() {
        let db = Database::open_in_memory().expect("opens");
        seed_two_hosts(&db);
        // A smuggled field outside the whitelist is refused outright.
        let smuggled = r#"{"schema_version":1,"hosts":[],"extra_field":true}"#;
        let mut reader = smuggled.as_bytes();
        let error = restore_backup(&db, &mut reader).expect_err("unknown fields must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field.contains("backup_format")),
            "got {error:?}"
        );
        // Original data untouched.
        assert_eq!(
            HostRepository::new(&db)
                .list()
                .expect("list succeeds")
                .len(),
            2
        );
    }

    #[test]
    fn restore_rejects_unsupported_schema_version() {
        let db = Database::open_in_memory().expect("opens");
        seed_two_hosts(&db);
        let future = r#"{"schema_version":99,"hosts":[]}"#;
        let mut reader = future.as_bytes();
        let error = restore_backup(&db, &mut reader)
            .expect_err("unsupported schema version must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field.contains("schema_version")),
            "got {error:?}"
        );
        assert_eq!(
            HostRepository::new(&db)
                .list()
                .expect("list succeeds")
                .len(),
            2
        );
    }

    #[test]
    fn restore_rejects_oversize_fields() {
        let db = Database::open_in_memory().expect("opens");
        let long_name = "x".repeat(MAX_NAME_LEN + 1);
        let payload = format!(
            r#"{{"schema_version":1,"hosts":[{{"id":"x-1","name":"{long_name}",
                "group_id":null,"address":"10.0.0.1","port":22,"username":"u",
                "tags":"[]","credential_ref":null,"updated_at":1}}]}}"#
        );
        let mut reader = payload.as_bytes();
        let error = restore_backup(&db, &mut reader).expect_err("oversize field must be rejected");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field.contains("name")),
            "got {error:?}"
        );
    }

    #[test]
    fn restore_empty_host_list_clears_table_and_succeeds() {
        let db = Database::open_in_memory().expect("opens");
        seed_two_hosts(&db);
        let empty = r#"{"schema_version":1,"hosts":[]}"#;
        let mut reader = empty.as_bytes();
        let restored = restore_backup(&db, &mut reader).expect("empty restore succeeds");
        assert_eq!(restored, 0);
        assert_eq!(
            HostRepository::new(&db)
                .list()
                .expect("list succeeds")
                .len(),
            0
        );
    }
}
