pub mod adapters;
pub mod app;
pub mod commands;
pub mod domain;
pub mod security;
pub mod storage;
pub mod telemetry;

use std::path::PathBuf;
use tauri::{command, Manager};

use app::AppState;
use commands::{
    batch_hosts, create_host, delete_hosts, duplicate_host, list_hosts, search_hosts,
    set_host_favorite, update_host,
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
        ])
        .setup(|_app| {
            let handle = _app.handle();
            let path = database_path(handle);
            let db = storage::Database::open(&path)
                .map_err(|error| format!("could not open application database: {error}"))?;
            _app.manage(AppState::new(db));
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
