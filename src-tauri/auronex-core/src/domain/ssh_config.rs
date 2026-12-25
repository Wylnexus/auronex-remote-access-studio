//! SSH config import/export (PRD §5: SSH config 双向兼容).
//!
//! Security rules (RT-05-05, SECURITY §3):
//! - Parsing accepts only a whitelisted subset of keywords; unknown
//!   keywords are skipped (forward compatibility) but secret-bearing
//!   directives are never carried into the structured result.
//! - Export serializes only non-sensitive fields. Passwords, passphrase
//!   contents, private key *contents*, and OS credential references are
//!   never emitted — a `key_reference` is a path reference (file location),
//!   which the PRD allows as "私钥引用".
//! - Input size is bounded before parsing.

/// Hard cap on accepted ssh config bytes. Candidate value.
pub const MAX_SSH_CONFIG_BYTES: usize = 1_000_000;

/// Keywords we understand. Everything else is ignored on import.
const KNOWN_KEYWORDS: [&str; 8] = [
    "host",
    "hostname",
    "port",
    "user",
    "identityfile",
    "serveraliveinterval",
    "compression",
    "identitiesonly",
];

/// One parsed host block.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SshConfigEntry {
    /// Patterns from the `Host` line, e.g. `["build-box"]`.
    pub patterns: Vec<String>,
    pub hostname: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    /// Private key *references* (paths); never file contents.
    pub identity_file_references: Vec<String>,
    pub server_alive_interval: Option<u32>,
    pub compression: Option<bool>,
    pub identities_only: Option<bool>,
}

/// One line-level parse problem. Carries a 1-based line number and a short
/// reason; never echoes the offending input text (SECURITY §8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseWarning {
    pub line: usize,
    pub reason: &'static str,
}

/// The parse result: recognized entries plus skipped-line diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ParsedSshConfig {
    pub entries: Vec<SshConfigEntry>,
    pub warnings: Vec<ParseWarning>,
}

/// Parses OpenSSH-style config text into structured entries.
///
/// Only the whitelisted keywords are interpreted; other keywords are
/// skipped with a warning. `IdentityFile` values are kept as path
/// references — this parser never reads or embeds key file contents.
pub fn parse_ssh_config(
    input: &str,
) -> Result<ParsedSshConfig, crate::storage::error::StorageError> {
    use crate::storage::error::StorageError;
    if input.len() > MAX_SSH_CONFIG_BYTES {
        return Err(StorageError::Validation("ssh_config_size".to_string()));
    }

    let mut result = ParsedSshConfig::default();
    for (index, raw_line) in input.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(raw_line).trim().to_string();
        if line.is_empty() {
            continue;
        }
        let Some((keyword, value)) = split_keyword(&line) else {
            result.warnings.push(ParseWarning {
                line: line_number,
                reason: "missing keyword separator",
            });
            continue;
        };
        let keyword_lower = keyword.to_lowercase();
        if !KNOWN_KEYWORDS.contains(&keyword_lower.as_str()) {
            result.warnings.push(ParseWarning {
                line: line_number,
                reason: "unknown keyword skipped",
            });
            continue;
        }
        match keyword_lower.as_str() {
            "host" => {
                result.entries.push(SshConfigEntry {
                    patterns: value.split_whitespace().map(str::to_string).collect(),
                    ..Default::default()
                });
            }
            "hostname" => {
                if let Some(entry) = result.entries.last_mut() {
                    entry.hostname = Some(value.to_string());
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "directive before any Host line",
                    });
                }
            }
            "port" => {
                let parsed = value.parse::<u16>().ok().filter(|port| *port > 0);
                match (parsed, result.entries.last_mut()) {
                    (Some(port), Some(entry)) => entry.port = Some(port),
                    _ => result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "invalid port or no Host block",
                    }),
                }
            }
            "user" => {
                if let Some(entry) = result.entries.last_mut() {
                    entry.user = Some(value.to_string());
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "directive before any Host line",
                    });
                }
            }
            "identityfile" => {
                if let Some(entry) = result.entries.last_mut() {
                    // Keep as a reference only; tilde expansion is left to
                    // the caller and file contents are never read here.
                    entry.identity_file_references.push(value.to_string());
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "directive before any Host line",
                    });
                }
            }
            "serveraliveinterval" => {
                if let (Some(seconds), Some(entry)) =
                    (value.parse::<u32>().ok(), result.entries.last_mut())
                {
                    entry.server_alive_interval = Some(seconds);
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "invalid interval or no Host block",
                    });
                }
            }
            "compression" => {
                if let (Some(flag), Some(entry)) = (parse_yes_no(value), result.entries.last_mut())
                {
                    entry.compression = Some(flag);
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "invalid yes/no value or no Host block",
                    });
                }
            }
            "identitiesonly" => {
                if let (Some(flag), Some(entry)) = (parse_yes_no(value), result.entries.last_mut())
                {
                    entry.identities_only = Some(flag);
                } else {
                    result.warnings.push(ParseWarning {
                        line: line_number,
                        reason: "invalid yes/no value or no Host block",
                    });
                }
            }
            _ => unreachable!("keyword is in KNOWN_KEYWORDS"),
        }
    }
    Ok(result)
}

/// Serializes entries back to OpenSSH-compatible text.
///
/// Emits only non-sensitive fields; no password, passphrase, or key
/// content can appear because the entry type has no such field
/// (RT-05-05). Round-trips through [`parse_ssh_config`].
pub fn serialize_ssh_config(entries: &[SshConfigEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let patterns = if entry.patterns.is_empty() {
            "*".to_string()
        } else {
            entry.patterns.join(" ")
        };
        out.push_str(&format!("Host {patterns}\n"));
        if let Some(hostname) = &entry.hostname {
            out.push_str(&format!("    HostName {hostname}\n"));
        }
        if let Some(port) = entry.port {
            out.push_str(&format!("    Port {port}\n"));
        }
        if let Some(user) = &entry.user {
            out.push_str(&format!("    User {user}\n"));
        }
        for reference in &entry.identity_file_references {
            out.push_str(&format!("    IdentityFile {reference}\n"));
        }
        if let Some(seconds) = entry.server_alive_interval {
            out.push_str(&format!("    ServerAliveInterval {seconds}\n"));
        }
        if let Some(flag) = entry.compression {
            out.push_str(&format!("    Compression {}\n", yes_no(flag)));
        }
        if let Some(flag) = entry.identities_only {
            out.push_str(&format!("    IdentitiesOnly {}\n", yes_no(flag)));
        }
        out.push('\n');
    }
    out
}

/// Strips an inline comment (`#` starts a comment only at line start or
/// after whitespace, matching OpenSSH behaviour).
fn strip_comment(line: &str) -> &str {
    let mut result = line;
    for (index, character) in line.char_indices() {
        if character == '#' && (index == 0 || line.as_bytes()[index - 1].is_ascii_whitespace()) {
            result = &line[..index];
            break;
        }
    }
    result
}

/// Splits `Keyword value` (any whitespace run as separator).
fn split_keyword(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let split_at = trimmed.find(char::is_whitespace)?;
    let keyword = &trimmed[..split_at];
    let value = trimmed[split_at..].trim();
    if keyword.is_empty() || value.is_empty() {
        return None;
    }
    Some((keyword, value))
}

fn parse_yes_no(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::error::StorageError;

    #[test]
    fn parses_basic_host_block() {
        let input = "Host build-box\n    HostName 192.168.1.10\n    Port 2222\n    User deploy\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.warnings.len(), 0);
        assert_eq!(parsed.entries.len(), 1);
        let entry = &parsed.entries[0];
        assert_eq!(entry.patterns, vec!["build-box".to_string()]);
        assert_eq!(entry.hostname.as_deref(), Some("192.168.1.10"));
        assert_eq!(entry.port, Some(2222));
        assert_eq!(entry.user.as_deref(), Some("deploy"));
    }

    #[test]
    fn parses_identity_file_as_reference_only() {
        let input = "Host a\n    IdentityFile ~/.ssh/id_ed25519\n    IdentitiesOnly yes\n";
        let parsed = parse_ssh_config(input).expect("parses");
        let entry = &parsed.entries[0];
        assert_eq!(
            entry.identity_file_references,
            vec!["~/.ssh/id_ed25519".to_string()]
        );
        assert_eq!(entry.identities_only, Some(true));
    }

    #[test]
    fn unknown_keywords_are_skipped_with_warning() {
        let input = "Host a\n    ProxyCommand nc %h %p\n    Port 22\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.entries[0].port, Some(22));
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].reason, "unknown keyword skipped");
    }

    #[test]
    fn multiple_host_blocks_are_split_correctly() {
        let input = "Host a\n    User alpha\nHost b\n    User beta\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].user.as_deref(), Some("alpha"));
        assert_eq!(parsed.entries[1].user.as_deref(), Some("beta"));
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let input = "# top comment\n\nHost a # trailing\n    User u # inline\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].patterns, vec!["a".to_string()]);
        assert_eq!(parsed.entries[0].user.as_deref(), Some("u"));
    }

    #[test]
    fn directives_before_host_line_produce_warnings_not_panics() {
        let input = "    Port 22\nHost a\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.entries.len(), 1);
        // A port directive with no preceding Host block is reported as
        // "invalid port or no Host block"; the parse never panics.
        assert!(
            parsed
                .warnings
                .iter()
                .any(|w| w.reason == "invalid port or no Host block"),
            "warnings: {:?}",
            parsed.warnings
        );
    }

    #[test]
    fn invalid_port_is_a_warning_not_an_error() {
        let input = "Host a\n    Port not-a-port\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert!(parsed.entries[0].port.is_none());
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.reason == "invalid port or no Host block"));
    }

    #[test]
    fn oversize_input_is_rejected() {
        let input = "x".repeat(MAX_SSH_CONFIG_BYTES + 1);
        let error = parse_ssh_config(&input).expect_err("oversize must fail");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field.contains("ssh_config_size")),
            "got {error:?}"
        );
    }

    #[test]
    fn round_trip_preserves_recognized_fields() {
        let original = "Host build-box\n    HostName 192.168.1.10\n    Port 2222\n    User deploy\n    IdentityFile ~/.ssh/id_ed25519\n    ServerAliveInterval 30\n    Compression yes\n    IdentitiesOnly no\n";
        let parsed = parse_ssh_config(original).expect("parses");
        let serialized = serialize_ssh_config(&parsed.entries);
        let reparsed = parse_ssh_config(&serialized).expect("reparses");
        assert_eq!(parsed.entries, reparsed.entries);
    }

    #[test]
    fn serialized_output_cannot_contain_secret_material() {
        // The entry type has no secret-bearing field, so even a hostile
        // entry cannot produce password/passphrase/key-content output.
        let entry = SshConfigEntry {
            patterns: vec!["a".to_string()],
            hostname: Some("h".to_string()),
            port: Some(22),
            user: Some("u".to_string()),
            identity_file_references: vec!["~/.ssh/id".to_string()],
            server_alive_interval: Some(30),
            compression: Some(false),
            identities_only: Some(true),
        };
        let out = serialize_ssh_config(&[entry]);
        for forbidden in ["password", "passphrase", "BEGIN", "PRIVATE KEY", "token"] {
            assert!(
                !out.to_lowercase().contains(&forbidden.to_lowercase()),
                "output must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn case_insensitive_keywords_are_recognized() {
        let input = "host a\n    hostname example.com\n    USER u\n";
        let parsed = parse_ssh_config(input).expect("parses");
        assert_eq!(parsed.entries[0].hostname.as_deref(), Some("example.com"));
        assert_eq!(parsed.entries[0].user.as_deref(), Some("u"));
        assert_eq!(parsed.warnings.len(), 0);
    }
}
