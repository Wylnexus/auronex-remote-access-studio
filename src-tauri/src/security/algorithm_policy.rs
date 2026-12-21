//! SSH algorithm allowlist (PRD §6 / RT-06-01).
//!
//! Only modern, non-deprecated algorithms are accepted. There is
//! deliberately **no** "allow weak" switch and no one-shot downgrade: a
//! server that offers nothing on the allowlist fails the handshake instead
//! of falling back to a weaker algorithm (SECURITY §2).

/// A negotiated algorithm set for one connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NegotiatedAlgorithms {
    pub kex: String,
    pub cipher: String,
    pub mac: String,
    pub host_key: String,
}

/// Allowlist-based algorithm policy.
///
/// The lists are pinned in code so a configuration mistake cannot weaken
/// them; extending a list requires an explicit code change plus review.
pub struct AlgorithmPolicy;

impl AlgorithmPolicy {
    /// Key exchange algorithms. `diffie-hellman-group1-sha1`,
    /// `diffie-hellman-group14-sha1` and SHA-1 based groups are excluded.
    pub const KEX: &'static [&'static str] = &[
        "curve25519-sha256",
        "curve25519-sha256@libssh.org",
        "ecdh-sha2-nistp256",
        "ecdh-sha2-nistp384",
        "ecdh-sha2-nistp521",
        "diffie-hellman-group16-sha512",
        "diffie-hellman-group18-sha512",
        "diffie-hellman-group14-sha256",
        "sntrup761x25519-sha512",
    ];

    /// Ciphers. CBC-mode and arcfour are excluded.
    pub const CIPHERS: &'static [&'static str] = &[
        "chacha20-poly1305@openssh.com",
        "aes256-gcm@openssh.com",
        "aes128-gcm@openssh.com",
        "aes256-ctr",
        "aes192-ctr",
        "aes128-ctr",
    ];

    /// Message authentication codes for non-AEAD ciphers. MD5/SHA-1
    /// based MACs and `-etm` variants over weak hashes are excluded.
    pub const MACS: &'static [&'static str] = &[
        "hmac-sha2-256-etm@openssh.com",
        "hmac-sha2-512-etm@openssh.com",
        "hmac-sha2-256",
        "hmac-sha2-512",
    ];

    /// Host key algorithms. `ssh-dss` (DSA) and `ssh-rsa` (SHA-1
    /// signature) are excluded; RSA keys must use the SHA-2 variants.
    pub const HOST_KEY_ALGORITHMS: &'static [&'static str] = &[
        "ssh-ed25519",
        "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521",
        "rsa-sha2-512",
        "rsa-sha2-256",
        "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256@openssh.com",
    ];

    /// Explicitly rejected algorithms, kept for diagnostics and tests so a
    /// regression that re-adds one of them fails loudly.
    pub const REJECTED: &'static [&'static str] = &[
        "diffie-hellman-group1-sha1",
        "diffie-hellman-group14-sha1",
        "diffie-hellman-group-exchange-sha1",
        "ssh-dss",
        "ssh-rsa",
        "arcfour",
        "arcfour128",
        "arcfour256",
        "3des-cbc",
        "blowfish-cbc",
        "cast128-cbc",
        "aes128-cbc",
        "aes192-cbc",
        "aes256-cbc",
        "hmac-md5",
        "hmac-md5-96",
        "hmac-sha1",
        "hmac-sha1-96",
        "none",
    ];

    /// Returns true when every member of `offered` is allowlisted and not
    /// explicitly rejected. Used as a defensive check on whatever the
    /// transport layer reports as negotiated.
    pub fn is_acceptable(algorithms: &NegotiatedAlgorithms) -> bool {
        Self::value_ok(&algorithms.kex, Self::KEX)
            && Self::value_ok(&algorithms.cipher, Self::CIPHERS)
            && Self::value_ok(&algorithms.mac, Self::MACS)
            && Self::value_ok(&algorithms.host_key, Self::HOST_KEY_ALGORITHMS)
    }

    /// Picks the first mutually supported value, honouring `preference`
    /// order for each category. Returns an error instead of falling back
    /// to anything outside the allowlist (no downgrade, RT-06-01).
    pub fn negotiate(
        server_offers: &NegotiatedAlgorithms,
        preference: &NegotiatedAlgorithms,
    ) -> Result<NegotiatedAlgorithms, AlgorithmError> {
        Ok(NegotiatedAlgorithms {
            kex: Self::pick(&server_offers.kex, &preference.kex, Self::KEX, "kex")?,
            cipher: Self::pick(
                &server_offers.cipher,
                &preference.cipher,
                Self::CIPHERS,
                "cipher",
            )?,
            mac: Self::pick(&server_offers.mac, &preference.mac, Self::MACS, "mac")?,
            host_key: Self::pick(
                &server_offers.host_key,
                &preference.host_key,
                Self::HOST_KEY_ALGORITHMS,
                "host_key",
            )?,
        })
    }

    fn pick(
        server_values: &str,
        client_values: &str,
        allowlist: &[&str],
        category: &'static str,
    ) -> Result<String, AlgorithmError> {
        for candidate in split_list(client_values) {
            if !allowlist.contains(&candidate.as_str())
                || Self::REJECTED.contains(&candidate.as_str())
            {
                continue;
            }
            if split_list(server_values)
                .iter()
                .any(|offered| offered == &candidate)
            {
                return Ok(candidate);
            }
        }
        Err(AlgorithmError { category })
    }

    fn value_ok(value: &str, allowlist: &[&str]) -> bool {
        allowlist.contains(&value) && !Self::REJECTED.contains(&value)
    }
}

/// A category in which client and server share nothing acceptable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlgorithmError {
    /// `kex`, `cipher`, `mac` or `host_key`, for a short user-facing
    /// message; carries no sensitive content.
    pub category: &'static str,
}

impl std::fmt::Display for AlgorithmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no mutually supported secure {} algorithm; connection refused \
             (downgrade is disabled)",
            self.category
        )
    }
}

impl std::error::Error for AlgorithmError {}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(kex: &str, cipher: &str, mac: &str, host_key: &str) -> NegotiatedAlgorithms {
        NegotiatedAlgorithms {
            kex: kex.to_string(),
            cipher: cipher.to_string(),
            mac: mac.to_string(),
            host_key: host_key.to_string(),
        }
    }

    fn modern() -> NegotiatedAlgorithms {
        set(
            "curve25519-sha256,aes128-cbc",
            "chacha20-poly1305@openssh.com,aes256-ctr,aes128-cbc",
            "hmac-sha2-256-etm@openssh.com,hmac-sha2-256,hmac-sha1",
            "ssh-ed25519,ssh-rsa",
        )
    }

    #[test]
    fn modern_algorithms_are_acceptable() {
        let good = set(
            "curve25519-sha256",
            "chacha20-poly1305@openssh.com",
            "hmac-sha2-256-etm@openssh.com",
            "ssh-ed25519",
        );
        assert!(AlgorithmPolicy::is_acceptable(&good));
    }

    #[test]
    fn rejected_algorithms_are_never_acceptable() {
        for rejected in AlgorithmPolicy::REJECTED {
            assert!(
                !AlgorithmPolicy::is_acceptable(&set(
                    rejected,
                    "aes256-ctr",
                    "hmac-sha2-256",
                    "ssh-ed25519"
                )),
                "kex {rejected} must be rejected"
            );
            assert!(
                !AlgorithmPolicy::is_acceptable(&set(
                    "curve25519-sha256",
                    rejected,
                    "hmac-sha2-256",
                    "ssh-ed25519"
                )),
                "cipher {rejected} must be rejected"
            );
            assert!(
                !AlgorithmPolicy::is_acceptable(&set(
                    "curve25519-sha256",
                    "aes256-ctr",
                    rejected,
                    "ssh-ed25519"
                )),
                "mac {rejected} must be rejected"
            );
            assert!(
                !AlgorithmPolicy::is_acceptable(&set(
                    "curve25519-sha256",
                    "aes256-ctr",
                    "hmac-sha2-256",
                    rejected
                )),
                "host key {rejected} must be rejected"
            );
        }
    }

    #[test]
    fn rejected_and_allowlist_do_not_overlap() {
        for rejected in AlgorithmPolicy::REJECTED {
            assert!(!AlgorithmPolicy::KEX.contains(rejected));
            assert!(!AlgorithmPolicy::CIPHERS.contains(rejected));
            assert!(!AlgorithmPolicy::MACS.contains(rejected));
            assert!(!AlgorithmPolicy::HOST_KEY_ALGORITHMS.contains(rejected));
        }
    }

    #[test]
    fn negotiation_never_picks_a_weak_value_the_server_offers() {
        // The server offers only weak values first; the negotiated result
        // must skip them and land on the secure shared value.
        let server = set(
            "diffie-hellman-group1-sha1,curve25519-sha256",
            "3des-cbc,aes256-ctr",
            "hmac-sha1,hmac-sha2-256",
            "ssh-rsa,ssh-ed25519",
        );
        let negotiated = AlgorithmPolicy::negotiate(&server, &modern()).expect("negotiates");
        assert_eq!(negotiated.kex, "curve25519-sha256");
        assert_eq!(negotiated.cipher, "aes256-ctr");
        assert_eq!(negotiated.mac, "hmac-sha2-256");
        assert_eq!(negotiated.host_key, "ssh-ed25519");
        assert!(AlgorithmPolicy::is_acceptable(&negotiated));
    }

    #[test]
    fn negotiation_fails_instead_of_downgrading() {
        // The server only speaks legacy algorithms: refuse, do not fall
        // back to any of them (RT-06-01: no one-click downgrade).
        let server = set(
            "diffie-hellman-group1-sha1",
            "3des-cbc",
            "hmac-sha1",
            "ssh-dss",
        );
        let error = AlgorithmPolicy::negotiate(&server, &modern())
            .expect_err("must refuse insecure-only server");
        assert_eq!(error.category, "kex");
        assert!(error.to_string().contains("downgrade is disabled"));
    }

    #[test]
    fn negotiation_reports_the_first_missing_category() {
        let server = set(
            "curve25519-sha256",
            "aes256-ctr",
            "hmac-sha1",
            "ssh-ed25519",
        );
        let error =
            AlgorithmPolicy::negotiate(&server, &modern()).expect_err("weak-only macs must fail");
        assert_eq!(error.category, "mac");
    }

    #[test]
    fn empty_offers_are_rejected() {
        let server = set("", "", "", "");
        assert!(AlgorithmPolicy::negotiate(&server, &modern()).is_err());
        assert!(!AlgorithmPolicy::is_acceptable(&server));
    }
}
