//! Maps russh's presented server key to the app's `HostKeyFingerprint`
//! (RT-06-05). The key material is only used to compute the SHA-256
//! fingerprint; it is never stored or logged.

use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};

use crate::security::host_key::HostKeyFingerprint;
use crate::storage::error::StorageError;

/// Algorithm name used for trust identity. RSA keys are identified by the
/// negotiated SHA-2 variant (`rsa-sha2-256/512`); `ssh-rsa` (SHA-1) is
/// deliberately outside the allowlist and will fail validation.
fn algorithm_name(public: &russh::keys::PublicKey, hash_alg: Option<HashAlg>) -> String {
    match public.algorithm() {
        Algorithm::Rsa { .. } => match hash_alg {
            Some(HashAlg::Sha256) => "rsa-sha2-256".to_string(),
            Some(HashAlg::Sha512) => "rsa-sha2-512".to_string(),
            _ => "ssh-rsa".to_string(),
        },
        other => other.as_str().to_string(),
    }
}

/// Computes the OpenSSH-style fingerprint for the server key presented
/// during the handshake. Host certificates are not accepted (no CA trust
/// model is configured), so they are rejected instead of pinned.
pub fn fingerprint_from_russh(
    server_key: &PublicKeyOrCertificate,
) -> Result<HostKeyFingerprint, StorageError> {
    let (public, hash_alg) = match server_key {
        PublicKeyOrCertificate::PublicKey { key, hash_alg } => (key, *hash_alg),
        PublicKeyOrCertificate::Certificate(_) => {
            return Err(StorageError::Validation(
                "host_key_certificate_unsupported".to_string(),
            ))
        }
    };
    let algorithm = algorithm_name(public, hash_alg);
    let blob = public
        .to_bytes()
        .map_err(|_| StorageError::Validation("host_key_blob".to_string()))?;
    HostKeyFingerprint::from_key_blob(&algorithm, &blob)
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::{EcdsaCurve, PrivateKey, PublicKey};

    fn ed25519_public() -> PublicKey {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key");
        key.public_key().clone()
    }

    #[test]
    fn ed25519_key_maps_to_an_allowlisted_fingerprint() {
        let public = ed25519_public();
        let presented = PublicKeyOrCertificate::PublicKey {
            key: public.clone(),
            hash_alg: None,
        };
        let fingerprint = fingerprint_from_russh(&presented).expect("fingerprint");
        assert_eq!(fingerprint.algorithm, "ssh-ed25519");
        assert!(fingerprint.sha256.starts_with("SHA256:"));
        // The fingerprint is SHA-256 over the key wire blob, matching
        // `HostKeyFingerprint::from_key_blob`.
        let expected =
            HostKeyFingerprint::from_key_blob("ssh-ed25519", &public.to_bytes().expect("bytes"))
                .expect("expected");
        assert_eq!(fingerprint, expected);
    }

    #[test]
    fn rsa_key_is_identified_by_the_negotiated_sha2_variant() {
        let key =
            PrivateKey::random(&mut rand::rng(), Algorithm::Rsa { hash: None }).expect("rsa key");
        let public = key.public_key().clone();
        let sha256 = PublicKeyOrCertificate::PublicKey {
            key: public.clone(),
            hash_alg: Some(HashAlg::Sha256),
        };
        let sha512 = PublicKeyOrCertificate::PublicKey {
            key: public.clone(),
            hash_alg: Some(HashAlg::Sha512),
        };
        let legacy = PublicKeyOrCertificate::PublicKey {
            key: public.clone(),
            hash_alg: None,
        };
        assert_eq!(
            fingerprint_from_russh(&sha256).expect("fp").algorithm,
            "rsa-sha2-256"
        );
        assert_eq!(
            fingerprint_from_russh(&sha512).expect("fp").algorithm,
            "rsa-sha2-512"
        );
        // SHA-1 RSA is outside the allowlist and must be refused, not
        // silently trusted.
        assert!(
            fingerprint_from_russh(&legacy).is_err(),
            "ssh-rsa (SHA-1) must be rejected by the allowlist"
        );
        // The digest itself is over the same key blob for all variants.
        let fp256 = fingerprint_from_russh(&sha256).expect("fp");
        let fp512 = fingerprint_from_russh(&sha512).expect("fp");
        assert_eq!(fp256.sha256, fp512.sha256);
    }

    #[test]
    fn uncertified_ecdsa_keys_map_to_allowlisted_names() {
        for (algorithm, expected) in [
            (
                Algorithm::Ecdsa {
                    curve: EcdsaCurve::NistP256,
                },
                "ecdsa-sha2-nistp256",
            ),
            (
                Algorithm::Ecdsa {
                    curve: EcdsaCurve::NistP384,
                },
                "ecdsa-sha2-nistp384",
            ),
        ] {
            let key = PrivateKey::random(&mut rand::rng(), algorithm).expect("ecdsa key");
            let presented = PublicKeyOrCertificate::PublicKey {
                key: key.public_key().clone(),
                hash_alg: None,
            };
            let fingerprint = fingerprint_from_russh(&presented).expect("fingerprint");
            assert_eq!(fingerprint.algorithm, expected);
        }
    }
}
