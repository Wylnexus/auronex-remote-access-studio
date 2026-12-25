//! 启动恢复报告（阶段 9 / RT-11-14、RT-11-15）。
//!
//! 启动时由 `lib.rs` 汇总一次：上次是否异常退出、数据库是否可用、上次
//! 异常退出时未完成的 SFTP 传输。报告只包含安全字段：版本、时间、
//! 状态与传输目标；不包含任何凭据、终端输出或日志原文。前端通过
//! `startup_status` 命令读取。

use serde::{Deserialize, Serialize};

/// 上次运行未正常退出时，异常退出 marker 里保留的安全信息。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AbnormalExitInfo {
    /// marker 写入时间（UTC ISO-8601）；marker 损坏时为空串。
    pub marker_started_at: String,
    /// 上次运行的应用版本；marker 损坏时为 "unknown"。
    pub marker_version: String,
    /// 上次运行的进程号；marker 损坏时为 0。
    pub marker_pid: u32,
}

/// 异常退出后遗留的未完成 SFTP 传输（RT-11-15）。
///
/// 异常退出后不恢复 SSH 会话、不自动续传；未完成任务只标记为中断，
/// 不完整文件（`.auronex-part`）原样保留，由用户决定后续处理。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnfinishedTransfer {
    pub task_id: String,
    /// `upload` | `download`
    pub kind: String,
    pub host_id: String,
    /// 本地目标路径；仅用于在恢复提示中定位保留的不完整文件。
    pub local_path: Option<String>,
    /// 远端目标路径。
    pub remote_path: String,
    /// `interrupted` | `unknown`：未完成，不是成功。
    pub status: String,
    /// 本地 `.auronex-part` 临时文件是否仍存在。
    pub partial_file: bool,
}

/// 启动恢复报告（内存态，由 `AppRuntime` 持有）。
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupReport {
    pub abnormal_exit: Option<AbnormalExitInfo>,
    pub db_available: bool,
    /// 数据库打开失败时的稳定原因码（`database_corrupt` 等）。
    pub db_failure_code: Option<String>,
    pub unfinished_transfers: Vec<UnfinishedTransfer>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_report_serializes_camel_case_and_safe_fields() {
        let report = StartupReport {
            abnormal_exit: Some(AbnormalExitInfo {
                marker_started_at: "2026-12-23T03:04:05Z".to_string(),
                marker_version: "0.1.0".to_string(),
                marker_pid: 4242,
            }),
            db_available: false,
            db_failure_code: Some("database_corrupt".to_string()),
            unfinished_transfers: vec![UnfinishedTransfer {
                task_id: "t-1".to_string(),
                kind: "download".to_string(),
                host_id: "h-1".to_string(),
                local_path: Some("/tmp/report.txt".to_string()),
                remote_path: "/srv/report.txt".to_string(),
                status: "interrupted".to_string(),
                partial_file: true,
            }],
        };
        let json = serde_json::to_value(&report).expect("serialize");
        assert_eq!(json["abnormalExit"]["markerVersion"], "0.1.0");
        assert_eq!(json["abnormalExit"]["markerPid"], 4242);
        assert_eq!(json["dbAvailable"], false);
        assert_eq!(json["dbFailureCode"], "database_corrupt");
        assert_eq!(json["unfinishedTransfers"][0]["status"], "interrupted");
        assert_eq!(json["unfinishedTransfers"][0]["partialFile"], true);
        let text = json.to_string().to_lowercase();
        assert!(!text.contains("password"));
        assert!(!text.contains("secret"));
    }

    #[test]
    fn default_report_is_clean() {
        let report = StartupReport::default();
        assert!(report.abnormal_exit.is_none());
        assert!(!report.db_available);
        assert!(report.unfinished_transfers.is_empty());
    }
}
