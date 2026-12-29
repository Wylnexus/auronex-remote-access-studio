//! russh client handler that enforces the host-key trust gate (RT-06-05).
//!
//! `check_server_key` is the only place a server key is judged. It compares
//! the presented key against the `known_hosts` store and records the
//! outcome for the connect orchestration:
//! - `Trusted` → accept the handshake;
//! - `Unknown` → reject now and report the fingerprint so the UI can ask
//!   the user to confirm before the first connection;
//! - `Changed` → reject now and report both fingerprints; the stored value
//!   is never replaced from here.
//!
//! There is no "accept any" path in this handler.

use std::sync::{Arc, Mutex};

use russh::client;
use russh::keys::PublicKeyOrCertificate;

use super::host_key::fingerprint_from_russh;
use crate::security::host_key::{HostKeyFingerprint, HostKeyRepository, TrustDecision};
use crate::storage::Database;

/// What `check_server_key` observed during one connection attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostKeyObservation {
    Trusted(HostKeyFingerprint),
    Unknown(HostKeyFingerprint),
    Changed {
        stored: HostKeyFingerprint,
        presented: HostKeyFingerprint,
    },
    /// Key could not be evaluated (unsupported certificate, malformed key,
    /// storage error). Treated as a rejection.
    Rejected(String),
}

/// Shared slot the handler writes and the connect orchestration reads after
/// the handshake ends.
#[derive(Clone, Debug, Default)]
pub struct HostKeyProbe {
    observation: Arc<Mutex<Option<HostKeyObservation>>>,
}

impl HostKeyProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, observation: HostKeyObservation) {
        let mut guard = self
            .observation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(observation);
    }

    pub fn take(&self) -> Option<HostKeyObservation> {
        let mut guard = self
            .observation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.take()
    }
}

/// Handler bound to one target address/port and the shared database.
pub struct SshClientHandler {
    address: String,
    port: u16,
    db: Arc<Database>,
    probe: HostKeyProbe,
}

impl SshClientHandler {
    pub fn new(address: String, port: u16, db: Arc<Database>, probe: HostKeyProbe) -> Self {
        SshClientHandler {
            address,
            port,
            db,
            probe,
        }
    }

    /// Evaluates the server key and records the result. Kept as a plain
    /// method so it can be unit-tested without a network connection.
    pub fn evaluate_server_key(&self, server_public_key: &PublicKeyOrCertificate) -> bool {
        let fingerprint = match fingerprint_from_russh(server_public_key) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                self.probe
                    .set(HostKeyObservation::Rejected(error.to_string()));
                return false;
            }
        };
        let repo = HostKeyRepository::new(&self.db);
        match repo.verify(&self.address, self.port, &fingerprint) {
            Ok(TrustDecision::Trusted) => {
                self.probe.set(HostKeyObservation::Trusted(fingerprint));
                true
            }
            Ok(TrustDecision::Unknown) => {
                self.probe.set(HostKeyObservation::Unknown(fingerprint));
                false
            }
            Ok(TrustDecision::Changed { stored, presented }) => {
                self.probe
                    .set(HostKeyObservation::Changed { stored, presented });
                false
            }
            Err(error) => {
                self.probe
                    .set(HostKeyObservation::Rejected(error.to_string()));
                false
            }
        }
    }
}

impl client::Handler for SshClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(self.evaluate_server_key(server_public_key))
    }
}

/// 一次性“测试连接”专用处理器：接受服务端公钥以完成握手，但不读取也不写入
/// `known_hosts`、不记录信任结果。仅用于 `SshManager::test_connection`，
/// 正常会话始终走上面的 `SshClientHandler` 强制门禁。
pub struct SshProbeHandler;

impl client::Handler for SshProbeHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::host_key::HostKeyFingerprint;
    use crate::storage::HostRepository;
    use russh::client::Handler as _;
    use russh::keys::{Algorithm, PrivateKey};

    fn public_key() -> PublicKeyOrCertificate {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key");
        PublicKeyOrCertificate::PublicKey {
            key: key.public_key().clone(),
            hash_alg: None,
        }
    }

    #[tokio::test]
    async fn probe_handler_accepts_unknown_and_changed_keys_without_touching_store() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let key = public_key();
        let mut probe = SshProbeHandler;
        // 未知指纹：临时探测直接接受，且不写入 known_hosts。
        assert!(probe.check_server_key(&key).await.expect("probe accept"));
        assert_eq!(
            HostKeyRepository::new(&db)
                .verify("192.0.2.10", 22, &fingerprint_from_russh(&key).expect("fp"))
                .expect("verify"),
            TrustDecision::Unknown,
            "probe must not trust or store an unknown key"
        );

        // 已有信任指纹时，临时探测也不改变存储记录。
        let (handler, key_probe) = handler(db.clone());
        assert!(!handler.evaluate_server_key(&key));
        let fingerprint = match key_probe.take().expect("observation") {
            HostKeyObservation::Unknown(fp) => fp,
            other => panic!("expected Unknown, got {other:?}"),
        };
        HostKeyRepository::new(&db)
            .trust_new("192.0.2.10", 22, &fingerprint, 1)
            .expect("trust");
        let rotated = public_key();
        assert!(probe
            .check_server_key(&rotated)
            .await
            .expect("probe accept"));
        assert_eq!(
            HostKeyRepository::new(&db)
                .verify("192.0.2.10", 22, &fingerprint)
                .expect("verify"),
            TrustDecision::Trusted,
            "probe must never replace a pinned key"
        );
        // 正常连接处理器仍严格阻断变更后的密钥。
        assert!(!handler.evaluate_server_key(&rotated));
        assert!(matches!(
            key_probe.take(),
            Some(HostKeyObservation::Changed { .. })
        ));
    }

    fn handler(db: Arc<Database>) -> (SshClientHandler, HostKeyProbe) {
        let probe = HostKeyProbe::new();
        let handler = SshClientHandler::new("192.0.2.10".to_string(), 22, db, probe.clone());
        (handler, probe)
    }

    #[test]
    fn unknown_host_is_rejected_and_reported_for_confirmation() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let (handler, probe) = handler(db);
        let key = public_key();
        assert!(!handler.evaluate_server_key(&key));
        match probe.take().expect("observation") {
            HostKeyObservation::Unknown(fingerprint) => {
                assert_eq!(fingerprint.algorithm, "ssh-ed25519");
                assert!(fingerprint.sha256.starts_with("SHA256:"));
            }
            other => panic!("expected Unknown, got {other:?}"),
        }
    }

    #[test]
    fn trusted_host_is_accepted() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let (handler, probe) = handler(db.clone());
        let key = public_key();
        // First evaluation records Unknown; the user then trusts it.
        assert!(!handler.evaluate_server_key(&key));
        let fingerprint = match probe.take().expect("observation") {
            HostKeyObservation::Unknown(fp) => fp,
            other => panic!("expected Unknown, got {other:?}"),
        };
        HostKeyRepository::new(&db)
            .trust_new("192.0.2.10", 22, &fingerprint, 1)
            .expect("trust");
        assert!(handler.evaluate_server_key(&key));
        assert_eq!(probe.take(), Some(HostKeyObservation::Trusted(fingerprint)));
    }

    #[test]
    fn changed_host_key_is_blocked_and_both_fingerprints_are_reported() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let (handler, probe) = handler(db.clone());
        let original = public_key();
        assert!(!handler.evaluate_server_key(&original));
        let stored = match probe.take().expect("observation") {
            HostKeyObservation::Unknown(fp) => fp,
            other => panic!("expected Unknown, got {other:?}"),
        };
        HostKeyRepository::new(&db)
            .trust_new("192.0.2.10", 22, &stored, 1)
            .expect("trust");

        // Another key is now presented for the same address/port.
        let attacker = public_key();
        assert!(
            !handler.evaluate_server_key(&attacker),
            "changed key must block"
        );
        match probe.take().expect("observation") {
            HostKeyObservation::Changed {
                stored: s,
                presented: p,
            } => {
                assert_eq!(s, stored);
                assert_ne!(p.sha256, stored.sha256);
                assert!(p.sha256.starts_with("SHA256:"));
            }
            other => panic!("expected Changed, got {other:?}"),
        }
        // The stored record was not overwritten.
        let after = HostKeyRepository::new(&db)
            .verify("192.0.2.10", 22, &stored)
            .expect("verify");
        assert_eq!(after, TrustDecision::Trusted);
    }

    #[test]
    fn handler_never_writes_to_the_trust_store() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let (handler, probe) = handler(db.clone());
        let original = public_key();
        assert!(!handler.evaluate_server_key(&original));
        let stored = match probe.take().expect("obs") {
            HostKeyObservation::Unknown(fp) => fp,
            other => panic!("{other:?}"),
        };
        HostKeyRepository::new(&db)
            .trust_new("192.0.2.10", 22, &stored, 1)
            .expect("trust");
        let rotated = public_key();
        assert!(!handler.evaluate_server_key(&rotated));
        let _ = probe.take();
        assert!(
            HostRepository::new(&db).list().expect("list").is_empty(),
            "hosts table untouched"
        );
        let pinned = HostKeyFingerprint {
            algorithm: stored.algorithm.clone(),
            sha256: stored.sha256.clone(),
        };
        assert_eq!(
            HostKeyRepository::new(&db)
                .verify("192.0.2.10", 22, &pinned)
                .expect("verify"),
            TrustDecision::Trusted,
            "stored key stays pinned after a blocked change"
        );
    }
}
