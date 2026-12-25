//! Centralized redaction for log material (PRD §11, ARCHITECTURE §12).
//!
//! Rules:
//! - PEM private key blocks (`-----BEGIN ... PRIVATE KEY-----` through the
//!   matching `-----END ... PRIVATE KEY-----`) are replaced as a whole block.
//! - `key=value` assignments for a fixed sensitive-key list are redacted; the
//!   value extends from after `=` to the next whitespace (or end of line).
//! - `Bearer <token>` authorization values are redacted.
//! - POSIX user path fragments starting with `/Users/<name>/` or
//!   `/home/<name>/` are replaced wholesale (full user paths are never logged,
//!   SECURITY §8).
//! - Content that cannot be redacted safely (a secret value that itself
//!   contains another secret marker, or a PEM block that survives redaction)
//!   is discarded entirely via [`redact_or_discard`] (PRD §11).

/// Marker emitted when content cannot be redacted safely and is dropped
/// instead of logged.
pub const DISCARDED: &str = "[DISCARDED-UNSAFE-CONTENT]";

const REDACTED: &str = "[REDACTED]";
const PATH_REDACTED: &str = "[REDACTED PATH]";
const PEM_BLOCK_REDACTED: &str = "[REDACTED PRIVATE KEY BLOCK]";

/// Sensitive assignment keys (compared case-insensitively).
const SENSITIVE_KEYS: [&str; 7] = [
    "password=",
    "passwd=",
    "passphrase=",
    "token=",
    "secret=",
    "api_key=",
    "apikey=",
];

/// Case-insensitive byte search that never splits a UTF-8 scalar value.
fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    for i in 0..=(h.len() - n.len()) {
        if h[i..i + n.len()].eq_ignore_ascii_case(n)
            && haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + n.len())
        {
            return Some(i);
        }
    }
    None
}

fn is_ws(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\r' || b == b'\n'
}

/// End offset (exclusive) of a token that starts at `start` and ends at the
/// next whitespace or end of string.
fn token_end(s: &str, start: usize) -> usize {
    s.as_bytes()[start..]
        .iter()
        .position(|&b| is_ws(b))
        .map_or(s.len(), |rel| start + rel)
}

fn replace_span(s: &str, start: usize, end: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..start]);
    out.push_str(replacement);
    out.push_str(&s[end..]);
    out
}

fn is_pem_boundary(line: &str, kind: &str) -> bool {
    // `kind` is "-----BEGIN" or "-----END"; both must co-occur with PRIVATE KEY.
    find_ci(line, kind).is_some() && find_ci(line, "PRIVATE KEY").is_some()
}

fn redact_pem_blocks(input: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut in_block = false;
    for line in input.lines() {
        if !in_block && is_pem_boundary(line, "-----BEGIN") {
            in_block = true;
            out.push(PEM_BLOCK_REDACTED);
        } else if in_block {
            if is_pem_boundary(line, "-----END") {
                in_block = false;
            }
        } else {
            out.push(line);
        }
    }
    // A block that starts but never ends is still fully dropped.
    if in_block {
        // `PEM_BLOCK_REDACTED` was already emitted at the BEGIN line.
    }
    let mut joined = out.join("\n");
    if input.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn redact_assignments(line: &str) -> String {
    let mut current = line.to_string();
    for key in SENSITIVE_KEYS {
        let mut search_from = 0;
        while let Some(pos) = find_ci(&current[search_from..], key) {
            let abs = search_from + pos;
            let value_start = abs + key.len();
            let value_end = token_end(&current, value_start);
            current = replace_span(&current, value_start, value_end, REDACTED);
            // Continue after the inserted marker to avoid re-matching inside it.
            search_from = value_start + REDACTED.len();
        }
    }
    current
}

fn redact_bearer(line: &str) -> String {
    let mut current = line.to_string();
    let mut search_from = 0;
    while let Some(pos) = find_ci(&current[search_from..], "Bearer ") {
        let abs = search_from + pos;
        let value_start = abs + "Bearer ".len();
        let value_end = token_end(&current, value_start);
        if value_end > value_start {
            current = replace_span(&current, value_start, value_end, REDACTED);
        }
        search_from = value_start + REDACTED.len();
    }
    current
}

fn redact_user_paths(line: &str) -> String {
    let mut current = line.to_string();
    let mut search_from = 0;
    loop {
        let users = find_ci(&current[search_from..], "/Users/");
        let home = find_ci(&current[search_from..], "/home/");
        let abs = match (users, home) {
            (Some(a), Some(b)) => search_from + a.min(b),
            (Some(a), None) => search_from + a,
            (None, Some(b)) => search_from + b,
            (None, None) => break,
        };
        let end = token_end(&current, abs);
        current = replace_span(&current, abs, end, PATH_REDACTED);
        search_from = abs + PATH_REDACTED.len();
    }
    current
}

/// Detects a secret value that itself contains another secret marker; such
/// input cannot be redacted with confidence and must be discarded.
fn contains_nested_secret(input: &str) -> bool {
    for key in SENSITIVE_KEYS {
        let mut search_from = 0;
        while let Some(pos) = find_ci(&input[search_from..], key) {
            let abs = search_from + pos;
            let value_start = abs + key.len();
            let value_end = token_end(input, value_start);
            let value = &input[value_start..value_end];
            for other in SENSITIVE_KEYS {
                if find_ci(value, other).is_some() {
                    return true;
                }
            }
            search_from = value_end.max(value_start + 1);
        }
    }
    false
}

/// The redaction result still exposes sensitive material (e.g. a PEM marker
/// that survived block removal or a key whose value was not consumed).
fn fully_redacted(result: &str) -> bool {
    if find_ci(result, "-----BEGIN").is_some() {
        return false;
    }
    for key in SENSITIVE_KEYS {
        let mut search_from = 0;
        while let Some(pos) = find_ci(&result[search_from..], key) {
            let abs = search_from + pos;
            let after = &result[abs + key.len()..];
            if !after.starts_with(REDACTED) {
                return false;
            }
            search_from = abs + key.len() + REDACTED.len();
        }
    }
    true
}

/// Redact a single line of log material.
fn redact_line(line: &str) -> String {
    let line = redact_bearer(line);
    let line = redact_assignments(&line);
    redact_user_paths(&line)
}

/// Redact sensitive material from arbitrary log text.
///
/// See the module docs for the exact rules. The function never panics on
/// non-ASCII input; boundary checks keep UTF-8 scalar values intact.
pub fn redact(input: &str) -> String {
    let without_pem = redact_pem_blocks(input);
    without_pem
        .lines()
        .map(redact_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Redact, or discard entirely when the content cannot be redacted safely.
///
/// Content is discarded when a secret value nests another secret marker, or
/// when the redaction result would still expose sensitive material (PRD §11:
/// 无法安全脱敏的原始内容直接丢弃).
pub fn redact_or_discard(input: &str) -> String {
    if contains_nested_secret(input) {
        return DISCARDED.to_string();
    }
    let redacted = redact(input);
    if fully_redacted(&redacted) {
        redacted
    } else {
        DISCARDED.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_kv_is_redacted() {
        assert_eq!(redact("password=hunter2"), "password=[REDACTED]");
    }

    #[test]
    fn all_sensitive_kv_keys_are_redacted() {
        for key in SENSITIVE_KEYS {
            let line = format!("{key}hunter2");
            let out = redact(&line);
            assert_eq!(out, format!("{key}[REDACTED]"), "key: {key}");
            assert!(!out.contains("hunter2"));
        }
    }

    #[test]
    fn bearer_token_is_redacted() {
        assert_eq!(
            redact("Authorization: Bearer abc123token"),
            "Authorization: Bearer [REDACTED]"
        );
    }

    #[test]
    fn pem_key_block_is_replaced_entirely() {
        let input = "before\n-----BEGIN RSA PRIVATE KEY-----\nMIIB\nabc\n-----END RSA PRIVATE KEY-----\nafter";
        let out = redact(input);
        assert_eq!(out, "before\n[REDACTED PRIVATE KEY BLOCK]\nafter");
        assert!(!out.contains("MIIB"));
    }

    #[test]
    fn unterminated_pem_block_is_dropped_to_end() {
        let input = "x\n-----BEGIN PRIVATE KEY-----\nMIIB\nmore";
        let out = redact(input);
        assert_eq!(out, "x\n[REDACTED PRIVATE KEY BLOCK]");
        assert!(!out.contains("MIIB"));
    }

    #[test]
    fn uppercase_key_is_redacted() {
        assert_eq!(redact("PASSWORD=x"), "PASSWORD=[REDACTED]");
    }

    #[test]
    fn user_path_is_replaced() {
        assert_eq!(
            redact("cannot read /Users/alice/secrets.txt today"),
            "cannot read [REDACTED PATH] today"
        );
        assert_eq!(
            redact("stat /home/bob/data.log ok"),
            "stat [REDACTED PATH] ok"
        );
    }

    #[test]
    fn plain_text_passes_through_unchanged() {
        assert_eq!(
            redact("connection ok result=success"),
            "connection ok result=success"
        );
    }

    #[test]
    fn empty_string_returns_empty() {
        assert_eq!(redact(""), "");
    }

    #[test]
    fn nested_sensitive_value_is_discarded() {
        assert_eq!(redact_or_discard("token=password=x"), DISCARDED);
    }

    #[test]
    fn simple_secret_is_returned_redacted_by_discard_wrapper() {
        assert_eq!(redact_or_discard("password=hunter2"), "password=[REDACTED]");
    }

    #[test]
    fn clean_text_is_returned_as_is_by_discard_wrapper() {
        assert_eq!(redact_or_discard("ok"), "ok");
    }

    #[test]
    fn non_ascii_text_passes_through() {
        assert_eq!(redact("连接成功 完成"), "连接成功 完成");
    }
}
