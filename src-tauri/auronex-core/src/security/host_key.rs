//! Host key trust (PRD §6 / RT-06-05, SECURITY §2).
//!
//! Trust-on-first-use with **blocking** change detection:
//! - Unknown host: the caller must show the fingerprint and wait for the
//!   user to confirm before anything is stored or authenticated.
//! - Matching fingerprint: connect.
//! - Different fingerprint for a known address/port: `TrustDecision::Changed`
//!   — the connection must not proceed and the old value is never replaced
//!   automatically.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};

use super::algorithm_policy::AlgorithmPolicy;
use crate::storage::database::Database;
use crate::storage::error::StorageError;

/// Field caps. Candidate values (OPEN_QUESTIONS Q-04).
pub const MAX_ADDRESS_LEN: usize = 255;
pub const MAX_ALGORITHM_LEN: usize = 64;
pub const MAX_FINGERPRINT_LEN: usize = 128;

/// A host key identity: algorithm plus OpenSSH-style `SHA256:` digest of
/// the public key blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKeyFingerprint {
    pub algorithm: String,
    /// `SHA256:<unpadded base64>` — the format OpenSSH prints.
    pub sha256: String,
}

impl HostKeyFingerprint {
    /// Computes the fingerprint from raw public-key wire bytes.
    ///
    /// The key material itself is never stored or logged; only this digest
    /// leaves the function (SECURITY §2: 展示 SHA-256 指纹).
    pub fn from_key_blob(algorithm: &str, key_blob: &[u8]) -> Result<Self, StorageError> {
        if algorithm.is_empty()
            || algorithm.len() > MAX_ALGORITHM_LEN
            || !AlgorithmPolicy::HOST_KEY_ALGORITHMS.contains(&algorithm)
        {
            return Err(StorageError::Validation("host_key_algorithm".to_string()));
        }
        if key_blob.is_empty() {
            return Err(StorageError::Validation("host_key_blob".to_string()));
        }
        let digest = Sha256::digest(key_blob);
        // OpenSSH prints base64 without trailing '=' padding.
        let encoded = BASE64.encode(digest);
        let trimmed = encoded.trim_end_matches('=').to_string();
        Ok(HostKeyFingerprint {
            algorithm: algorithm.to_string(),
            sha256: format!("SHA256:{trimmed}"),
        })
    }

    /// Validates shape: an allowlisted host-key algorithm and a
    /// `SHA256:` digest of exactly 43 unpadded base64 characters.
    fn validate(&self) -> Result<(), StorageError> {
        if self.algorithm.is_empty()
            || self.algorithm.len() > MAX_ALGORITHM_LEN
            || !AlgorithmPolicy::HOST_KEY_ALGORITHMS.contains(&self.algorithm.as_str())
        {
            return Err(StorageError::Validation("host_key_algorithm".to_string()));
        }
        if self.sha256.len() > MAX_FINGERPRINT_LEN || !is_sha256_fingerprint(&self.sha256) {
            return Err(StorageError::Validation("host_key_fingerprint".to_string()));
        }
        Ok(())
    }
}

/// Outcome of comparing a presented key against the trust store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustDecision {
    /// Address/port has no record yet: ask the user, then store on confirm.
    Unknown,
    /// Exact match with the stored fingerprint: proceed.
    Trusted,
    /// A different key is presented for a known address/port. The caller
    /// must block the connection and show both values (RT-06-05).
    Changed {
        stored: HostKeyFingerprint,
        presented: HostKeyFingerprint,
    },
}

impl TrustDecision {
    /// Only `Trusted` may proceed to authentication.
    pub fn may_connect(&self) -> bool {
        matches!(self, TrustDecision::Trusted)
    }
}

/// Transactional access to the `known_hosts` trust records.
pub struct HostKeyRepository<'a> {
    db: &'a Database,
}

impl<'a> HostKeyRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        HostKeyRepository { db }
    }

    /// Compares a presented key with the stored record without modifying
    /// anything. This is the gate used before authentication.
    pub fn verify(
        &self,
        address: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<TrustDecision, StorageError> {
        validate_address(address, port)?;
        presented.validate()?;
        let stored = self.stored(address, port)?;
        Ok(match stored {
            None => TrustDecision::Unknown,
            Some(stored)
                if stored.sha256 == presented.sha256 && stored.algorithm == presented.algorithm =>
            {
                TrustDecision::Trusted
            }
            Some(stored) => TrustDecision::Changed {
                stored,
                presented: presented.clone(),
            },
        })
    }

    /// Stores a fingerprint after the user confirmed an unknown host.
    ///
    /// Refuses to overwrite an existing *different* record: changing a
    /// trusted key requires an explicit [`Self::replace_trusted`] call so
    /// a caller cannot accidentally accept a changed key (RT-06-05).
    pub fn trust_new(
        &self,
        address: &str,
        port: u16,
        fingerprint: &HostKeyFingerprint,
        trusted_at: i64,
    ) -> Result<(), StorageError> {
        validate_address(address, port)?;
        fingerprint.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        if let Some(existing) = self.stored_in_tx(&tx, address, port)? {
            if existing.sha256 != fingerprint.sha256 || existing.algorithm != fingerprint.algorithm
            {
                // Never silently replace a trusted key.
                return Err(StorageError::Conflict);
            }
            return Ok(());
        }
        tx.execute(
            "INSERT INTO known_hosts (address, port, algorithm, fingerprint, trusted_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                address,
                i64::from(port),
                fingerprint.algorithm,
                fingerprint.sha256,
                trusted_at,
            ],
        )
        .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Replaces a trusted key after the user completed out-of-band
    /// verification and explicitly confirmed the change.
    ///
    /// `expected_old` must be the fingerprint the user was shown and
    /// confirmed. It serialises the change against a concurrent update:
    /// if the stored record no longer matches what the user confirmed,
    /// the replacement is refused with `Conflict` instead of silently
    /// overwriting a value the user never saw (RT-06-05).
    pub fn replace_trusted(
        &self,
        address: &str,
        port: u16,
        expected_old: &HostKeyFingerprint,
        fingerprint: &HostKeyFingerprint,
        trusted_at: i64,
    ) -> Result<(), StorageError> {
        validate_address(address, port)?;
        expected_old.validate()?;
        fingerprint.validate()?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        let existing = self.stored_in_tx(&tx, address, port)?;
        let Some(existing) = existing else {
            // No prior record: this API is for changes only.
            return Err(StorageError::Validation("known_host".to_string()));
        };
        if existing.sha256 != expected_old.sha256 || existing.algorithm != expected_old.algorithm {
            // The stored record changed after the user confirmed the
            // replacement, so the confirmation is stale.
            return Err(StorageError::Conflict);
        }
        let changed = tx
            .execute(
                "UPDATE known_hosts SET algorithm = ?3, fingerprint = ?4, trusted_at = ?5 \
                 WHERE address = ?1 AND port = ?2 AND algorithm = ?6 AND fingerprint = ?7",
                rusqlite::params![
                    address,
                    i64::from(port),
                    fingerprint.algorithm,
                    fingerprint.sha256,
                    trusted_at,
                    expected_old.algorithm,
                    expected_old.sha256,
                ],
            )
            .map_err(StorageError::from_rusqlite)?;
        if changed == 0 {
            return Err(StorageError::Conflict);
        }
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    /// Removes a trust record (user-initiated forget).
    pub fn forget(&self, address: &str, port: u16) -> Result<(), StorageError> {
        validate_address(address, port)?;
        let mut conn = self.db.conn();
        let tx = conn.transaction().map_err(StorageError::from_rusqlite)?;
        tx.execute(
            "DELETE FROM known_hosts WHERE address = ?1 AND port = ?2",
            rusqlite::params![address, i64::from(port)],
        )
        .map_err(StorageError::from_rusqlite)?;
        tx.commit().map_err(StorageError::from_rusqlite)
    }

    fn stored(&self, address: &str, port: u16) -> Result<Option<HostKeyFingerprint>, StorageError> {
        let conn = self.db.conn();
        conn.query_row(
            "SELECT algorithm, fingerprint FROM known_hosts \
             WHERE address = ?1 AND port = ?2",
            rusqlite::params![address, i64::from(port)],
            |row| {
                Ok(HostKeyFingerprint {
                    algorithm: row.get(0)?,
                    sha256: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(StorageError::from_rusqlite)
    }

    fn stored_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        address: &str,
        port: u16,
    ) -> Result<Option<HostKeyFingerprint>, StorageError> {
        tx.query_row(
            "SELECT algorithm, fingerprint FROM known_hosts \
             WHERE address = ?1 AND port = ?2",
            rusqlite::params![address, i64::from(port)],
            |row| {
                Ok(HostKeyFingerprint {
                    algorithm: row.get(0)?,
                    sha256: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(StorageError::from_rusqlite)
    }
}

fn validate_address(address: &str, port: u16) -> Result<(), StorageError> {
    if address.is_empty() || address.len() > MAX_ADDRESS_LEN {
        return Err(StorageError::Validation("address".to_string()));
    }
    if port == 0 {
        return Err(StorageError::Validation("port".to_string()));
    }
    Ok(())
}

/// `SHA256:` followed by exactly 43 unpadded standard-base64 characters,
/// i.e. a 32-byte digest. Rejects truncated or padded values.
fn is_sha256_fingerprint(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("SHA256:") else {
        return false;
    };
    rest.len() == 43
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(algorithm: &str, seed: &[u8]) -> HostKeyFingerprint {
        HostKeyFingerprint::from_key_blob(algorithm, seed).expect("fingerprint computes")
    }

    #[test]
    fn fingerprint_is_openssh_style_sha256_without_padding() {
        let print = fp("ssh-ed25519", b"public-key-blob");
        assert!(print.sha256.starts_with("SHA256:"), "{}", print.sha256);
        assert!(!print.sha256.ends_with('='), "padding must be trimmed");
        assert_eq!(print.algorithm, "ssh-ed25519");
        // SHA-256 base64 without padding is 43 characters.
        assert_eq!(print.sha256.trim_start_matches("SHA256:").len(), 43);
    }

    #[test]
    fn fingerprint_is_deterministic_and_key_specific() {
        let a = fp("ssh-ed25519", b"blob-a");
        let b = fp("ssh-ed25519", b"blob-b");
        assert_eq!(a, fp("ssh-ed25519", b"blob-a"));
        assert_ne!(a.sha256, b.sha256);
    }

    #[test]
    fn empty_blob_or_algorithm_is_rejected() {
        assert!(HostKeyFingerprint::from_key_blob("", b"blob").is_err());
        assert!(HostKeyFingerprint::from_key_blob("ssh-ed25519", b"").is_err());
    }

    #[test]
    fn unknown_host_leaves_trust_undecided_and_blocks_auth() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let decision = repo
            .verify("192.168.1.10", 22, &fp("ssh-ed25519", b"blob"))
            .expect("verify succeeds");
        assert_eq!(decision, TrustDecision::Unknown);
        assert!(!decision.may_connect(), "unknown host must not connect");
    }

    #[test]
    fn confirming_unknown_host_then_connecting_succeeds() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let print = fp("ssh-ed25519", b"blob");
        repo.trust_new("192.168.1.10", 22, &print, 1_700_000_000)
            .expect("trust stores");
        let decision = repo
            .verify("192.168.1.10", 22, &print)
            .expect("verify succeeds");
        assert_eq!(decision, TrustDecision::Trusted);
        assert!(decision.may_connect());
    }

    #[test]
    fn changed_key_blocks_connection_and_reports_both_fingerprints() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let original = fp("ssh-ed25519", b"original-key");
        repo.trust_new("10.0.0.1", 22, &original, 1)
            .expect("trust stores");

        let attacker = fp("ssh-ed25519", b"different-key");
        let decision = repo
            .verify("10.0.0.1", 22, &attacker)
            .expect("verify succeeds");
        assert!(!decision.may_connect(), "changed key must block");
        match decision {
            TrustDecision::Changed { stored, presented } => {
                assert_eq!(stored.sha256, original.sha256);
                assert_eq!(presented.sha256, attacker.sha256);
            }
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn trust_new_refuses_to_overwrite_a_different_key() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        repo.trust_new("10.0.0.1", 22, &fp("ssh-ed25519", b"original"), 1)
            .expect("trust stores");
        // A second confirmation attempt with another key must conflict.
        let error = repo
            .trust_new("10.0.0.1", 22, &fp("ssh-ed25519", b"attacker"), 2)
            .expect_err("must not silently replace");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        // The original trust record is intact.
        let decision = repo
            .verify("10.0.0.1", 22, &fp("ssh-ed25519", b"original"))
            .expect("verify succeeds");
        assert_eq!(decision, TrustDecision::Trusted);
    }

    #[test]
    fn trust_new_is_idempotent_for_the_same_key() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let print = fp("ssh-ed25519", b"same");
        repo.trust_new("h", 22, &print, 1).expect("first store");
        repo.trust_new("h", 22, &print, 2)
            .expect("second store is a no-op");
        assert_eq!(
            repo.verify("h", 22, &print).expect("verify"),
            TrustDecision::Trusted
        );
    }

    #[test]
    fn explicit_replacement_confirmed_against_the_old_value_is_allowed() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let old = fp("ssh-ed25519", b"old");
        repo.trust_new("h", 22, &old, 1).expect("store");
        let rotated = fp("ssh-ed25519", b"rotated");
        repo.replace_trusted("h", 22, &old, &rotated, 2)
            .expect("replacement confirmed against the old key succeeds");
        assert_eq!(
            repo.verify("h", 22, &rotated).expect("verify"),
            TrustDecision::Trusted
        );
        assert_eq!(
            repo.verify("h", 22, &old).expect("verify"),
            TrustDecision::Changed {
                stored: rotated.clone(),
                presented: old,
            },
            "the old key must no longer be trusted after replacement"
        );
    }

    #[test]
    fn replacement_without_prior_record_is_rejected() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let error = repo
            .replace_trusted(
                "new-host",
                22,
                &fp("ssh-ed25519", b"whatever"),
                &fp("ssh-ed25519", b"x"),
                1,
            )
            .expect_err("no record to replace");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "known_host"),
            "got {error:?}"
        );
    }

    #[test]
    fn replacement_with_a_stale_expected_old_key_is_refused() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        repo.trust_new("h", 22, &fp("ssh-ed25519", b"current"), 1)
            .expect("store");
        // The user confirmed a replacement based on an older value that is
        // no longer what is stored (e.g. another change won the race).
        let error = repo
            .replace_trusted(
                "h",
                22,
                &fp("ssh-ed25519", b"stale-shown-value"),
                &fp("ssh-ed25519", b"rotated"),
                2,
            )
            .expect_err("stale confirmation must not overwrite");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
        assert_eq!(
            repo.verify("h", 22, &fp("ssh-ed25519", b"current"))
                .expect("verify"),
            TrustDecision::Trusted,
            "the stored value is untouched"
        );
    }

    #[test]
    fn changed_algorithm_with_the_same_key_blob_is_still_a_change() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let ed = fp("ssh-ed25519", b"same-blob");
        repo.trust_new("h", 22, &ed, 1).expect("store");
        let rsa = fp("rsa-sha2-256", b"same-blob");
        assert_eq!(ed.sha256, rsa.sha256, "digest is over the same blob");
        let decision = repo.verify("h", 22, &rsa).expect("verify");
        assert!(
            matches!(decision, TrustDecision::Changed { .. }),
            "a different algorithm name is a different identity: {decision:?}"
        );
        assert!(!decision.may_connect());
        // trust_new must not accept the same blob under a new algorithm
        // either; it is treated as a conflicting record.
        let error = repo
            .trust_new("h", 22, &rsa, 2)
            .expect_err("must not silently change the algorithm");
        assert!(matches!(error, StorageError::Conflict), "got {error:?}");
    }

    #[test]
    fn malformed_or_disallowed_fingerprints_are_rejected() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let good = fp("ssh-ed25519", b"blob");
        for bad in [
            "SHA256:",
            "SHA256:short",
            "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "MD5:0123456789abcdef",
            "not-a-fingerprint",
        ] {
            let candidate = HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_string(),
                sha256: bad.to_string(),
            };
            assert!(
                repo.verify("h", 22, &candidate).is_err(),
                "malformed fingerprint must be rejected: {bad}"
            );
            assert!(repo.trust_new("h", 22, &candidate, 1).is_err());
        }
        // A disallowed host-key algorithm (SHA-1 RSA / DSA) is rejected
        // even when the digest is well-formed.
        for bad_algorithm in ["ssh-rsa", "ssh-dss", ""] {
            let candidate = HostKeyFingerprint {
                algorithm: bad_algorithm.to_string(),
                sha256: good.sha256.clone(),
            };
            assert!(
                repo.trust_new("h", 22, &candidate, 1).is_err(),
                "algorithm {bad_algorithm:?} must be rejected"
            );
        }
        assert!(HostKeyFingerprint::from_key_blob("ssh-rsa", b"blob").is_err());
        // Nothing above was written.
        assert_eq!(
            repo.verify("h", 22, &good).expect("verify"),
            TrustDecision::Unknown
        );
    }

    #[test]
    fn forget_removes_the_record_and_host_becomes_unknown() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let print = fp("ssh-ed25519", b"blob");
        repo.trust_new("h", 22, &print, 1).expect("store");
        repo.forget("h", 22).expect("forget succeeds");
        assert_eq!(
            repo.verify("h", 22, &print).expect("verify"),
            TrustDecision::Unknown
        );
    }

    #[test]
    fn same_address_on_a_different_port_is_a_separate_identity() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let print = fp("ssh-ed25519", b"blob");
        repo.trust_new("h", 22, &print, 1).expect("store on 22");
        assert_eq!(
            repo.verify("h", 2222, &print).expect("verify"),
            TrustDecision::Unknown,
            "port is part of the host identity"
        );
    }

    #[test]
    fn invalid_address_or_port_is_rejected() {
        let db = Database::open_in_memory().expect("opens");
        let repo = HostKeyRepository::new(&db);
        let print = fp("ssh-ed25519", b"blob");
        assert!(repo.verify("", 22, &print).is_err());
        assert!(repo.verify("h", 0, &print).is_err());
        let too_long = "x".repeat(MAX_ADDRESS_LEN + 1);
        assert!(repo.verify(&too_long, 22, &print).is_err());
    }
}
