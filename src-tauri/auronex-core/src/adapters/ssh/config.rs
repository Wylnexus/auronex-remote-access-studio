//! russh client configuration derived from the security policy (RT-06-01,
//! RT-06-06, RT-07-08).
//!
//! The allowlists are **not** russh defaults: `Preferred` is built from
//! `AlgorithmPolicy` so the transport negotiates exactly the policy's
//! algorithms. In particular `ssh-rsa` (SHA-1), CBC ciphers, SHA-1 MACs and
//! the mlkem/mldsa defaults are not offered. `Preferred::DEFAULT` is never
//! used directly.

use std::borrow::Cow;
use std::time::Duration;

use russh::keys::{Algorithm, EcdsaCurve, HashAlg};
use russh::{cipher, compression, kex, mac, Preferred};

use crate::domain::keepalive::KeepaliveSchedule;
use crate::security::algorithm_policy::AlgorithmPolicy;

/// KEX names in `AlgorithmPolicy::KEX` that this russh build cannot offer
/// (feature not enabled). Kept explicit so the policy/transport alignment
/// test fails if the policy list changes without updating the mapping.
pub const UNSUPPORTED_KEX: &[&str] = &["sntrup761x25519-sha512"];

/// Host-key algorithms in the policy that russh's client does not support
/// (FIDO/security-key types and host certificates are out of scope for now).
pub const UNSUPPORTED_HOST_KEY: &[&str] = &[
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

fn kex_name(name: &str) -> Option<kex::Name> {
    match name {
        "curve25519-sha256" => Some(kex::CURVE25519),
        "curve25519-sha256@libssh.org" => Some(kex::CURVE25519_PRE_RFC_8731),
        "ecdh-sha2-nistp256" => Some(kex::ECDH_SHA2_NISTP256),
        "ecdh-sha2-nistp384" => Some(kex::ECDH_SHA2_NISTP384),
        "ecdh-sha2-nistp521" => Some(kex::ECDH_SHA2_NISTP521),
        "diffie-hellman-group16-sha512" => Some(kex::DH_G16_SHA512),
        "diffie-hellman-group18-sha512" => Some(kex::DH_G18_SHA512),
        "diffie-hellman-group14-sha256" => Some(kex::DH_G14_SHA256),
        _ => None,
    }
}

fn cipher_name(name: &str) -> Option<cipher::Name> {
    match name {
        "chacha20-poly1305@openssh.com" => Some(cipher::CHACHA20_POLY1305),
        "aes256-gcm@openssh.com" => Some(cipher::AES_256_GCM),
        "aes128-gcm@openssh.com" => Some(cipher::AES_128_GCM),
        "aes256-ctr" => Some(cipher::AES_256_CTR),
        "aes192-ctr" => Some(cipher::AES_192_CTR),
        "aes128-ctr" => Some(cipher::AES_128_CTR),
        _ => None,
    }
}

fn mac_name(name: &str) -> Option<mac::Name> {
    match name {
        "hmac-sha2-256-etm@openssh.com" => Some(mac::HMAC_SHA256_ETM),
        "hmac-sha2-512-etm@openssh.com" => Some(mac::HMAC_SHA512_ETM),
        "hmac-sha2-256" => Some(mac::HMAC_SHA256),
        "hmac-sha2-512" => Some(mac::HMAC_SHA512),
        _ => None,
    }
}

fn host_key_algorithm(name: &str) -> Option<Algorithm> {
    match name {
        "ssh-ed25519" => Some(Algorithm::Ed25519),
        "ecdsa-sha2-nistp256" => Some(Algorithm::Ecdsa {
            curve: EcdsaCurve::NistP256,
        }),
        "ecdsa-sha2-nistp384" => Some(Algorithm::Ecdsa {
            curve: EcdsaCurve::NistP384,
        }),
        "ecdsa-sha2-nistp521" => Some(Algorithm::Ecdsa {
            curve: EcdsaCurve::NistP521,
        }),
        "rsa-sha2-512" => Some(Algorithm::Rsa {
            hash: Some(HashAlg::Sha512),
        }),
        "rsa-sha2-256" => Some(Algorithm::Rsa {
            hash: Some(HashAlg::Sha256),
        }),
        _ => None,
    }
}

/// Builds the client `Preferred` algorithm lists from `AlgorithmPolicy`.
///
/// Always appends the client extension pseudo-algorithms
/// (`ext-info-c`, `kex-strict-c-v00@openssh.com`) that russh needs for
/// strict key exchange; they are not negotiated algorithms of their own.
pub fn preferred_algorithms() -> Preferred {
    let mut kex_list: Vec<kex::Name> = AlgorithmPolicy::KEX
        .iter()
        .filter_map(|name| kex_name(name))
        .collect();
    kex_list.push(kex::EXTENSION_SUPPORT_AS_CLIENT);
    kex_list.push(kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT);

    let ciphers: Vec<cipher::Name> = AlgorithmPolicy::CIPHERS
        .iter()
        .filter_map(|name| cipher_name(name))
        .collect();
    let macs: Vec<mac::Name> = AlgorithmPolicy::MACS
        .iter()
        .filter_map(|name| mac_name(name))
        .collect();
    let keys: Vec<Algorithm> = AlgorithmPolicy::HOST_KEY_ALGORITHMS
        .iter()
        .filter_map(|name| host_key_algorithm(name))
        .collect();

    Preferred {
        kex: Cow::Owned(kex_list),
        key: Cow::Owned(keys),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Owned(ciphers),
        mac: Cow::Owned(macs),
        // Compression is not part of the confirmed policy set; offer none
        // rather than silently enabling zlib.
        compression: Cow::Borrowed(&[compression::NONE]),
    }
}

/// Builds the full client configuration for one connection.
///
/// Keepalive interval and max-missed come from the fixed
/// `KeepaliveSchedule` (RT-06-06); `inactivity_timeout` is disabled so an
/// idle but healthy shell is not closed — dead links are detected by the
/// keepalive budget instead.
pub fn build_client_config(schedule: KeepaliveSchedule) -> russh::client::Config {
    russh::client::Config {
        preferred: preferred_algorithms(),
        keepalive_interval: Some(schedule.interval()),
        keepalive_max: schedule.max_missed() as usize,
        inactivity_timeout: None,
        nodelay: true,
        ..Default::default()
    }
}

/// What the local terminal emulator can render. Used to pick `TERM` so
/// `xterm-256color` is only requested when the capability matches
/// (RT-07-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCapabilities {
    pub colors_256: bool,
}

impl Default for TerminalCapabilities {
    fn default() -> Self {
        TerminalCapabilities { colors_256: true }
    }
}

/// `TERM` value sent in the PTY request (RT-07-08).
pub fn terminal_name(capabilities: TerminalCapabilities) -> &'static str {
    if capabilities.colors_256 {
        "xterm-256color"
    } else {
        "xterm"
    }
}

/// Human-readable connect timeout for diagnostics.
pub fn connect_timeout(timeout_secs: i64) -> Duration {
    Duration::from_secs(timeout_secs.clamp(1, 300) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_policy_algorithm_is_mapped_or_explicitly_unsupported() {
        for name in AlgorithmPolicy::KEX {
            assert!(
                kex_name(name).is_some() || UNSUPPORTED_KEX.contains(name),
                "KEX policy entry {name} has no transport mapping"
            );
        }
        for name in AlgorithmPolicy::CIPHERS {
            assert!(cipher_name(name).is_some(), "cipher {name} unmapped");
        }
        for name in AlgorithmPolicy::MACS {
            assert!(mac_name(name).is_some(), "mac {name} unmapped");
        }
        for name in AlgorithmPolicy::HOST_KEY_ALGORITHMS {
            assert!(
                host_key_algorithm(name).is_some() || UNSUPPORTED_HOST_KEY.contains(name),
                "host key {name} has no transport mapping"
            );
        }
    }

    #[test]
    fn preferred_lists_never_offer_rejected_algorithms() {
        let preferred = preferred_algorithms();
        let kex_names: Vec<String> = preferred
            .kex
            .iter()
            .map(|k| <kex::Name as AsRef<str>>::as_ref(k).to_string())
            .collect();
        let ciphers: Vec<String> = preferred
            .cipher
            .iter()
            .map(|c| <cipher::Name as AsRef<str>>::as_ref(c).to_string())
            .collect();
        let macs: Vec<String> = preferred
            .mac
            .iter()
            .map(|m| <mac::Name as AsRef<str>>::as_ref(m).to_string())
            .collect();
        let keys: Vec<String> = preferred.key.iter().map(|k| k.to_string()).collect();

        for rejected in [
            "diffie-hellman-group1-sha1",
            "diffie-hellman-group14-sha1",
            "diffie-hellman-group-exchange-sha1",
        ] {
            assert!(!kex_names.contains(&rejected.to_string()), "{rejected}");
        }
        for rejected in [
            "arcfour",
            "3des-cbc",
            "aes128-cbc",
            "aes192-cbc",
            "aes256-cbc",
            "blowfish-cbc",
        ] {
            assert!(!ciphers.contains(&rejected.to_string()), "{rejected}");
        }
        for rejected in ["hmac-md5", "hmac-sha1", "hmac-sha1-96", "hmac-md5-96"] {
            assert!(!macs.contains(&rejected.to_string()), "{rejected}");
        }
        for rejected in ["ssh-dss", "ssh-rsa"] {
            assert!(!keys.contains(&rejected.to_string()), "{rejected}");
        }
        // Everything that is offered is on the policy allowlist.
        for key in &keys {
            assert!(
                AlgorithmPolicy::HOST_KEY_ALGORITHMS.contains(&key.as_str()),
                "unexpected offered host key {key}"
            );
        }
    }

    #[test]
    fn preferred_lists_follow_the_policy_order() {
        let preferred = preferred_algorithms();
        let first_cipher = preferred.cipher.first().expect("at least one cipher");
        assert_eq!(
            <cipher::Name as AsRef<str>>::as_ref(first_cipher),
            "chacha20-poly1305@openssh.com"
        );
        let first_key = preferred.key.first().expect("at least one host key");
        assert_eq!(first_key.to_string(), "ssh-ed25519");
        assert!(
            preferred
                .kex
                .iter()
                .any(|k| <kex::Name as AsRef<str>>::as_ref(k) == "curve25519-sha256"),
            "curve25519 offered"
        );
        // Extension pseudo-algorithms for strict kex are present.
        assert!(preferred
            .kex
            .iter()
            .any(|k| <kex::Name as AsRef<str>>::as_ref(k) == "ext-info-c"));
        assert!(preferred
            .kex
            .iter()
            .any(|k| <kex::Name as AsRef<str>>::as_ref(k) == "kex-strict-c-v00@openssh.com"));
        // No compression is offered.
        assert_eq!(preferred.compression.len(), 1);
        assert_eq!(preferred.compression[0], compression::NONE);
    }

    #[test]
    fn keepalive_and_timeout_come_from_the_fixed_schedule() {
        let schedule = KeepaliveSchedule::candidate_default();
        let config = build_client_config(schedule);
        assert_eq!(config.keepalive_interval, Some(schedule.interval()));
        assert_eq!(config.keepalive_max, schedule.max_missed() as usize);
        assert_eq!(config.inactivity_timeout, None);
        assert_eq!(connect_timeout(30), Duration::from_secs(30));
        assert_eq!(connect_timeout(0), Duration::from_secs(1));
        assert_eq!(connect_timeout(9_999), Duration::from_secs(300));
    }

    #[test]
    fn term_is_xterm_256color_only_when_supported() {
        assert_eq!(
            terminal_name(TerminalCapabilities { colors_256: true }),
            "xterm-256color"
        );
        assert_eq!(
            terminal_name(TerminalCapabilities { colors_256: false }),
            "xterm"
        );
    }
}
