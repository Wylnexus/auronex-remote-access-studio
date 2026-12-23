//! 结构化本地日志、异常退出 marker 与启动恢复报告（阶段 9）。
//!
//! - `local_log`：字段/类型白名单与固定顺序渲染；
//! - `redaction`：集中脱敏，无法安全脱敏的原始内容直接丢弃；
//! - `log_store`：本地日志文件轮转、7 天保留、总量上限与低磁盘优先清理；
//! - `exit_marker`：正常/异常退出标记；
//! - `startup`：启动恢复报告（异常退出、数据库状态、未完成 SFTP 传输）。
//!
//! 日志仅本地保存，失败不得阻塞 SSH/SFTP；不记录终端输出、命令、
//! 凭据、token 或完整用户路径（PRD §11 / RT-11-17/18/19）。

pub mod exit_marker;
pub mod local_log;
pub mod log_store;
pub mod redaction;
pub mod startup;

pub use local_log::{format_entry, LogEntry, LogField};
pub use redaction::{redact, redact_or_discard, DISCARDED};
