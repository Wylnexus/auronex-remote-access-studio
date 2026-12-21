//! Structured local logging with a strict field whitelist and centralized
//! redaction (stage 2).
//!
//! File rotation, 7-day retention and crash-exit markers are deferred:
//! TODO(stage 9): 日志轮转/7 天保留/异常退出 marker，见 PRD §11 与 ROADMAP 阶段 9.

pub mod local_log;
pub mod redaction;

pub use local_log::{format_entry, LogEntry, LogField};
pub use redaction::{redact, redact_or_discard, DISCARDED};
