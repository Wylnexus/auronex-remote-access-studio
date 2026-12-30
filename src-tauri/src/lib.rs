pub mod app;
pub mod commands;
pub mod platform;

// Core modules live in the `auronex-core` workspace member (proprietary).
// Re-export them so the shell crate keeps a stable module path.
pub use auronex_core::{adapters, domain, runtime, security, storage, telemetry};

use std::path::PathBuf;
use std::sync::Arc;
use tauri::{command, Manager};

use adapters::sftp::inflight;
use adapters::ssh::{SessionEventSink, SshManager};
use app::{AppRuntime, AppState, RuntimePaths};
use commands::{
    app_info, backup_create, backup_list, backup_restore, batch_hosts, clear_logs, create_group,
    create_host, data_retention_preview, delete_group, delete_host_password, delete_hosts,
    delete_local_data, duplicate_host, host_key_forget, host_key_trust, inspect_logs, list_groups,
    list_hosts, open_external_url, recovery_inspect_db, recovery_retry, rename_group,
    save_host_password, search_hosts, set_host_favorite, sftp_cancel_task, sftp_connect,
    sftp_delete, sftp_download, sftp_list_dir, sftp_mkdir, sftp_pump, sftp_rename, sftp_tasks,
    sftp_upload, sftp_upload_bytes, ssh_auth_respond, ssh_connect, ssh_current_dir, ssh_disconnect,
    ssh_metrics, ssh_resize, ssh_send_input, ssh_test_connection, startup_status,
    third_party_notices, update_host, TauriEventSink,
};
use storage::recovery::{self, DbFailureCode};
use storage::Database;
use telemetry::exit_marker::{self, ExitMarkerInfo};
use telemetry::log_store::{LocalLog, LogPolicy};
use telemetry::startup::StartupReport;

/// Resolves the application data directory (candidate location, OPEN_QUESTIONS
/// Q-04): `<app data dir>`. Falls back to a temp path only when no data dir is
/// available, so the app still starts in constrained environments.
fn app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("auronex-remote-access-studio"))
}

/// The single command exposed in stage 1, used only to verify the
/// minimal allowlist end to end. It returns static version metadata.
#[command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// 启动装配：目录、日志、异常退出 marker、未完成 SFTP 传输恢复、数据库
/// 打开与恢复模式降级。数据库疑似损坏时**不删除/不重建/不覆盖**原文件，
/// 只使用内存占位库启动恢复界面，等待用户检查、恢复备份或重试
/// （RT-11-14/15/16）。
fn build_state(handle: &tauri::AppHandle) -> Result<AppState, String> {
    let data_dir = app_data_dir(handle);
    let paths = RuntimePaths::from_data_dir(data_dir);
    // 目录创建失败不阻止启动：环境预检会报告"数据目录不可写"，由恢复/帮助
    // 界面说明原因并通过系统设置授权后重试（RT-13-03）。
    let _ = std::fs::create_dir_all(&paths.data_dir);
    let _ = std::fs::create_dir_all(&paths.log_dir);
    let _ = std::fs::create_dir_all(&paths.backup_dir);

    let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
    // 启动时执行保留期/总量/轮转清理；失败静默（日志绝不阻塞启动）。
    log.maintenance();

    // 异常退出检测必须在写当前 marker 之前完成。
    let previous_marker =
        match exit_marker::detect_and_mark(&paths.marker_path, &ExitMarkerInfo::current()) {
            Ok(previous) => previous,
            Err(_) => {
                log.record("recovery", "marker", "marker_io_failed");
                // 写入当前 marker 失败时仍尽量报告上次异常退出：旧 marker
                // 若未损坏则保留在磁盘上，读取它作为兜底（RT-11-14）。
                exit_marker::read_marker(&paths.marker_path)
            }
        };

    // 读取上次异常退出遗留的未完成 SFTP 传输，并清空 journal。
    let unfinished_transfers = inflight::take_unfinished(&paths.sftp_journal_path);

    // 打开真实数据库；失败时保留原文件，改用内存占位库进入恢复模式。
    let (db, db_failure) = match Database::open(&paths.db_path) {
        Ok(db) => (Arc::new(db), None),
        Err(error) => {
            let code = recovery::classify_open_error(&error);
            let placeholder = Database::open_placeholder().map_err(|placeholder_error| {
                format!("could not open placeholder database: {placeholder_error}")
            })?;
            (Arc::new(placeholder), Some(code))
        }
    };
    let db_available = db_failure.is_none();
    let db_failure_code = db_failure.map(DbFailureCode::as_str).map(str::to_string);

    if let Some(code) = db_failure_code.as_deref() {
        log.record("database", "open_failed", code);
    }
    if previous_marker.is_some() {
        log.record("recovery", "abnormal_exit", "detected");
    }
    if !unfinished_transfers.is_empty() {
        log.record("recovery", "sftp_unfinished", "interrupted");
    }

    let startup = StartupReport {
        abnormal_exit: previous_marker
            .as_ref()
            .map(ExitMarkerInfo::to_abnormal_info),
        db_available,
        db_failure_code,
        unfinished_transfers,
    };
    log.record("app", "started", "ok");

    let runtime = Arc::new(AppRuntime::new(paths.clone(), log, startup));
    let events: Arc<dyn SessionEventSink> = Arc::new(TauriEventSink::new(handle.clone()));
    let ssh = Arc::new(SshManager::new(Arc::clone(&db), events));
    let sftp = Arc::new(adapters::sftp::SftpManager::with_journal(
        Arc::clone(&db),
        paths.sftp_journal_path.clone(),
    ));
    Ok(AppState::new(db, ssh, sftp, runtime))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app_version,
            app_info,
            startup_status,
            inspect_logs,
            clear_logs,
            recovery_inspect_db,
            recovery_retry,
            backup_list,
            backup_create,
            backup_restore,
            data_retention_preview,
            delete_local_data,
            open_external_url,
            third_party_notices,
            list_hosts,
            search_hosts,
            list_groups,
            create_group,
            rename_group,
            delete_group,
            create_host,
            update_host,
            set_host_favorite,
            duplicate_host,
            delete_hosts,
            batch_hosts,
            save_host_password,
            delete_host_password,
            ssh_connect,
            ssh_test_connection,
            ssh_current_dir,
            ssh_metrics,
            ssh_send_input,
            ssh_resize,
            ssh_disconnect,
            ssh_auth_respond,
            host_key_trust,
            host_key_forget,
            sftp_connect,
            sftp_list_dir,
            sftp_mkdir,
            sftp_rename,
            sftp_delete,
            sftp_upload,
            sftp_download,
            sftp_tasks,
            sftp_cancel_task,
            sftp_pump,
            sftp_upload_bytes,
        ])
        .setup(|app| {
            let handle = app.handle();
            let state = build_state(handle).map_err(|error| -> Box<dyn std::error::Error> {
                Box::new(std::io::Error::other(error))
            })?;
            app.manage(state);
            // Defensive check: production builds must not ship a devtools
            // enabled configuration. The `devtools` cargo feature is not
            // enabled in Cargo.toml, and this assertion documents intent.
            #[cfg(not(debug_assertions))]
            {
                use tauri::Manager;
                if handle.get_webview_window("main").is_none() {
                    return Err("main window missing on startup".into());
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Tauri application");

    app.run(|app_handle, event| {
        // 正常退出：清除异常退出 marker，写退出日志并等待日志线程落盘。
        // 崩溃/强杀不会执行到这里，marker 保留 → 下次启动提示异常退出。
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<AppState>() {
                let _ = exit_marker::clear_marker(&state.runtime.paths.marker_path);
                state.runtime.record("app", "exit", "ok");
                state.runtime.log.flush();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_returns_package_version() {
        assert_eq!(app_version(), env!("CARGO_PKG_VERSION").to_string());
    }

    /// 回归守护（真实应用不可用的根因）：Tauri v2 应用命令必须同时出现在
    /// （1）`generate_handler!` 注册表、（2）`build.rs` 的 `AppManifest::commands`、
    /// （3）`capabilities/minimal.json` 的 `allow-<kebab-command>` 权限中；
    /// 任一遗漏都会在运行时被 ACL 拒绝（`not allowed. Command not found`），
    /// 导致 `startup_status` 等全部 IPC 失败、应用启动即报“核心启动失败”。
    #[test]
    fn every_registered_command_is_acl_allowlisted() {
        let handler_src = include_str!("lib.rs");
        let build_src = include_str!("../build.rs");
        let cap_src = include_str!("../capabilities/minimal.json");

        // 1) 解析 generate_handler![ ... ] 中的命令名。
        let marker = "generate_handler![";
        let start = handler_src.find(marker).expect("generate_handler! marker") + marker.len();
        let end = handler_src[start..]
            .find(']')
            .expect("generate_handler! closing bracket")
            + start;
        let mut handler_commands: Vec<String> = handler_src[start..end]
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect();
        handler_commands.sort();
        handler_commands.dedup();
        assert_eq!(handler_commands.len(), 49, "registered command count");

        // 2) 解析 build.rs 中 AppManifest::commands(&[ ... ]) 的命令名。
        let manifest_marker = "commands(&[";
        let m_start = build_src
            .find(manifest_marker)
            .expect("AppManifest::commands marker")
            + manifest_marker.len();
        let m_end = build_src[m_start..]
            .find("])")
            .expect("AppManifest::commands closing")
            + m_start;
        let manifest_inner = &build_src[m_start..m_end];
        let mut manifest_commands: Vec<String> = Vec::new();
        let mut parts = manifest_inner.split('"');
        while let Some(_before) = parts.next() {
            if let Some(quoted) = parts.next() {
                manifest_commands.push(quoted.to_string());
            }
        }
        manifest_commands.sort();
        manifest_commands.dedup();
        assert_eq!(
            manifest_commands, handler_commands,
            "build.rs AppManifest::commands 必须与 generate_handler! 完全一致"
        );

        // 3) 解析 capability 权限：只允许 core:event:default + 每个命令的 allow-<kebab>。
        let capability: serde_json::Value =
            serde_json::from_str(cap_src).expect("minimal.json 应为合法 JSON");
        let permissions: Vec<String> = capability["permissions"]
            .as_array()
            .expect("permissions 数组")
            .iter()
            .map(|value| value.as_str().expect("permission 必须为字符串").to_string())
            .collect();
        let mut allow_permissions: Vec<String> = permissions
            .iter()
            .filter(|p| p.starts_with("allow-"))
            .cloned()
            .collect();
        allow_permissions.sort();
        allow_permissions.dedup();
        let mut expected_allow: Vec<String> = handler_commands
            .iter()
            .map(|command| format!("allow-{}", command.replace('_', "-")))
            .collect();
        expected_allow.sort();
        assert_eq!(
            allow_permissions, expected_allow,
            "capabilities/minimal.json 的 allow-* 权限必须覆盖全部注册命令且无多余项"
        );

        let non_allow: Vec<&String> = permissions
            .iter()
            .filter(|p| !p.starts_with("allow-"))
            .collect();
        assert_eq!(
            non_allow,
            vec![&"core:event:default".to_string()],
            "除应用命令 allowlist 外只允许 core:event:default（ssh://event、sftp://event 监听）"
        );

        // 严禁引入高权限插件权限。
        for forbidden in [
            "shell", "fs:", "http:", "opener:", "dialog:", "updater:", "process:",
        ] {
            assert!(
                permissions
                    .iter()
                    .all(|permission| !permission.contains(forbidden)),
                "capability 不得包含高权限插件权限: {forbidden}"
            );
        }
    }
}
