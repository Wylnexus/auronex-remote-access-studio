//! Whitelisted structured log entries (PRD §11, ARCHITECTURE §12).
//!
//! Only the four fields below may enter a log line. Values are routed through
//! [`crate::telemetry::redaction`] so free text cannot bypass the whitelist,
//! and each entry is rendered as a single line.
//!
//! 日志文件轮转、7 天保留与异常退出 marker 在阶段 9 由
//! [`crate::telemetry::log_store`] 与 [`crate::telemetry::exit_marker`] 实现；
//! 本模块继续负责字段白名单与单行渲染（PRD §11）。

/// The exhaustive field whitelist for structured log entries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogField {
    Timestamp,
    Category,
    Result,
    ErrorCode,
}

impl LogField {
    /// Field name as rendered in a log line.
    pub fn name(self) -> &'static str {
        match self {
            LogField::Timestamp => "timestamp",
            LogField::Category => "category",
            LogField::Result => "result",
            LogField::ErrorCode => "error_code",
        }
    }
}

/// A whitelisted log entry. `timestamp` is an ISO-8601 string formatted by the
/// caller (this module intentionally does not pull in a time library); the
/// other fields carry whitelist values supplied by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: String,
    pub category: String,
    pub result: String,
    pub error_code: String,
}

fn sanitize(value: &str) -> String {
    let redacted = crate::telemetry::redact_or_discard(value);
    redacted
        .replace(['\n', '\r'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Render an entry as a single redacted line in fixed whitelist order:
/// `timestamp=... category=... result=... error_code=...`.
pub fn format_entry(entry: &LogEntry) -> String {
    format!(
        "timestamp={} category={} result={} error_code={}",
        sanitize(&entry.timestamp),
        sanitize(&entry.category),
        sanitize(&entry.result),
        sanitize(&entry.error_code),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::DISCARDED;

    #[test]
    fn entry_fields_are_serialized_in_whitelist_order() {
        let entry = LogEntry {
            timestamp: "2026-12-17T08:00:00Z".to_string(),
            category: "auth".to_string(),
            result: "failed".to_string(),
            error_code: "AUTH_FAILED".to_string(),
        };
        assert_eq!(
            format_entry(&entry),
            "timestamp=2026-12-17T08:00:00Z category=auth result=failed error_code=AUTH_FAILED"
        );
    }

    #[test]
    fn sensitive_field_value_is_masked() {
        let entry = LogEntry {
            timestamp: "2026-12-17T08:00:00Z".to_string(),
            category: "token=abc123".to_string(),
            result: "ok".to_string(),
            error_code: "NONE".to_string(),
        };
        let out = format_entry(&entry);
        assert!(out.contains("category=token=[REDACTED]"), "out: {out}");
        assert!(!out.contains("abc123"));
    }

    #[test]
    fn unsafe_value_is_discarded() {
        let entry = LogEntry {
            timestamp: "t".to_string(),
            category: "c".to_string(),
            result: "token=password=x".to_string(),
            error_code: "e".to_string(),
        };
        let out = format_entry(&entry);
        assert!(out.contains(&format!("result={DISCARDED}")), "out: {out}");
    }

    #[test]
    fn newlines_in_values_become_spaces() {
        let entry = LogEntry {
            timestamp: "t".to_string(),
            category: "two\nlines".to_string(),
            result: "ok".to_string(),
            error_code: "e".to_string(),
        };
        let out = format_entry(&entry);
        assert_eq!(out.lines().count(), 1, "out: {out}");
        assert!(out.contains("category=two lines"), "out: {out}");
    }

    #[test]
    fn log_field_enum_is_exhaustive() {
        let all = [
            LogField::Timestamp,
            LogField::Category,
            LogField::Result,
            LogField::ErrorCode,
        ];
        let names: Vec<&'static str> = all.iter().map(|f| f.name()).collect();
        assert_eq!(names, vec!["timestamp", "category", "result", "error_code"]);
    }
}
