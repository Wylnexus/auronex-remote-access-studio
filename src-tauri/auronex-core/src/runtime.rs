//! 运行时路径与进程级运行状态（阶段 9）。
//!
//! `AppRuntime` 持有数据目录下的各路径、非阻塞日志句柄、启动恢复报告
//! 与"数据库当前是否可用"标记。恢复模式下数据库不可用（占位内存库），
//! 命令层通过 `AppState::require_db` 阻止对占位库的误写入，直到用户
//! 重试或从备份恢复成功。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::telemetry::log_store::LocalLog;
use crate::telemetry::startup::StartupReport;

/// 应用本地数据文件布局（全部位于当前用户应用数据目录下）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimePaths {
    /// 应用数据目录（`<app data dir>`）。
    pub data_dir: PathBuf,
    /// SQLite 数据库文件。
    pub db_path: PathBuf,
    /// 本地日志目录。
    pub log_dir: PathBuf,
    /// 本地备份目录（仅主机白名单字段，无秘密）。
    pub backup_dir: PathBuf,
    /// 运行标记：正常退出时清除，异常退出后保留用于下次启动提示。
    pub marker_path: PathBuf,
    /// 未完成 SFTP 传输日志（异常退出恢复用）。
    pub sftp_journal_path: PathBuf,
}

impl RuntimePaths {
    /// 由应用数据目录推导固定布局。文件名/子目录均为应用私有约定。
    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        let db_path = data_dir.join("auronex.sqlite");
        let log_dir = data_dir.join("logs");
        let backup_dir = data_dir.join("backups");
        let marker_path = data_dir.join(crate::telemetry::exit_marker::MARKER_FILE_NAME);
        let sftp_journal_path = data_dir.join(crate::adapters::sftp::inflight::INFLIGHT_FILE_NAME);
        RuntimePaths {
            data_dir,
            db_path,
            log_dir,
            backup_dir,
            marker_path,
            sftp_journal_path,
        }
    }
}

/// 进程级运行状态：路径、日志、启动报告与数据库可用性。
pub struct AppRuntime {
    pub paths: RuntimePaths,
    pub log: LocalLog,
    startup: Mutex<StartupReport>,
    db_available: AtomicBool,
}

impl AppRuntime {
    pub fn new(paths: RuntimePaths, log: LocalLog, startup: StartupReport) -> Self {
        let db_available = startup.db_available;
        AppRuntime {
            paths,
            log,
            startup: Mutex::new(startup),
            db_available: AtomicBool::new(db_available),
        }
    }

    /// 数据库当前是否可用（恢复模式下为 false）。
    pub fn db_available(&self) -> bool {
        self.db_available.load(Ordering::SeqCst)
    }

    /// 启动报告快照（异常退出信息与未完成传输在进程生命周期内保持不变）。
    pub fn startup_snapshot(&self) -> StartupReport {
        self.startup
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 更新数据库可用状态与失败原因码（恢复成功/重试失败/删除数据后）。
    pub fn mark_db_available(&self, available: bool, failure_code: Option<String>) {
        self.db_available.store(available, Ordering::SeqCst);
        let mut startup = self
            .startup
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        startup.db_available = available;
        startup.db_failure_code = failure_code;
    }

    /// 写一条白名单错误日志；非阻塞，失败/队列满时静默丢弃，绝不影响调用方。
    pub fn record(&self, category: &str, result: &str, error_code: &str) -> bool {
        self.log.record(category, result, error_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::log_store::LogPolicy;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "auronex-runtime-{}-{}-{}",
            std::process::id(),
            label,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn derived_paths_live_under_data_dir() {
        let base = PathBuf::from("/tmp/auronex-example");
        let paths = RuntimePaths::from_data_dir(base.clone());
        assert_eq!(paths.db_path, base.join("auronex.sqlite"));
        assert_eq!(paths.log_dir, base.join("logs"));
        assert_eq!(paths.backup_dir, base.join("backups"));
        assert!(paths.marker_path.starts_with(&base));
        assert!(paths.sftp_journal_path.starts_with(&base));
    }

    #[test]
    fn runtime_tracks_db_availability_and_updates_startup_report() {
        let base = temp_dir("state");
        let paths = RuntimePaths::from_data_dir(base.clone());
        let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
        let startup = StartupReport {
            db_available: false,
            db_failure_code: Some("database_corrupt".to_string()),
            ..StartupReport::default()
        };
        let runtime = AppRuntime::new(paths, log, startup);
        assert!(!runtime.db_available());
        assert_eq!(
            runtime.startup_snapshot().db_failure_code.as_deref(),
            Some("database_corrupt")
        );

        runtime.mark_db_available(true, None);
        assert!(runtime.db_available());
        let snapshot = runtime.startup_snapshot();
        assert!(snapshot.db_available);
        assert!(snapshot.db_failure_code.is_none());

        runtime.mark_db_available(false, Some("database_io".to_string()));
        assert!(!runtime.db_available());
        assert_eq!(
            runtime.startup_snapshot().db_failure_code.as_deref(),
            Some("database_io")
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
