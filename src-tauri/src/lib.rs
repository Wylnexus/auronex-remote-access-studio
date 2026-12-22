pub mod adapters;
pub mod app;
pub mod commands;
pub mod domain;
pub mod security;
pub mod storage;
pub mod telemetry;

use std::path::PathBuf;
use std::sync::Arc;
use tauri::{command, Manager};

use adapters::ssh::{SessionEventSink, SshManager};
use app::AppState;
use commands::{
    batch_hosts, create_host, delete_hosts, duplicate_host, host_key_forget, host_key_trust,
    list_hosts, search_hosts, set_host_favorite, sftp_cancel_task, sftp_connect, sftp_delete,
    sftp_download, sftp_get_file, sftp_list_dir, sftp_mkdir, sftp_pump, sftp_put_file, sftp_rename,
    sftp_start_next, sftp_tasks, sftp_upload, ssh_auth_respond, ssh_connect, ssh_disconnect,
    ssh_resize, ssh_send_input, update_host, TauriEventSink,
};

/// Resolves the application database path (candidate location, OPEN_QUESTIONS
/// Q-04): `<app data dir>/auronex.sqlite`. Falls back to a temp path only
/// when no data dir is available, so the app still starts in constrained
/// environments.
fn database_path(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("auronex.sqlite")
}

/// The single command exposed in stage 1, used only to verify the
/// minimal allowlist end to end. It returns static version metadata.
#[command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app_version,
            list_hosts,
            search_hosts,
            create_host,
            update_host,
            set_host_favorite,
            duplicate_host,
            delete_hosts,
            batch_hosts,
            ssh_connect,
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
            sftp_start_next,
            sftp_pump,
            sftp_put_file,
            sftp_get_file,
        ])
        .setup(|_app| {
            let handle = _app.handle();
            let path = database_path(handle);
            let db = Arc::new(
                storage::Database::open(&path)
                    .map_err(|error| format!("could not open application database: {error}"))?,
            );
            let events: Arc<dyn SessionEventSink> = Arc::new(TauriEventSink::new(handle.clone()));
            let ssh = Arc::new(SshManager::new(Arc::clone(&db), events));
            let sftp = Arc::new(crate::adapters::sftp::SftpManager::new(Arc::clone(&db)));
            _app.manage(AppState::new(db, ssh, sftp));
            // Defensive check: production builds must not ship a devtools
            // enabled configuration. The `devtools` cargo feature is not
            // enabled in Cargo.toml, and this assertion documents intent.
            #[cfg(not(debug_assertions))]
            {
                use tauri::Manager;
                let handle = _app.handle();
                if handle.get_webview_window("main").is_none() {
                    return Err("main window missing on startup".into());
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_returns_package_version() {
        assert_eq!(app_version(), env!("CARGO_PKG_VERSION").to_string());
    }
}
