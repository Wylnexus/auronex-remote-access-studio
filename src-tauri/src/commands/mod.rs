//! Tauri command entry points (PROJECT_STRUCTURE §3).
//!
//! Commands validate every parameter, delegate to repositories/services,
//! and return only safe, non-secret data. They never perform long-running
//! work or construct shell commands.

pub mod app_commands;
pub mod credential_commands;
pub mod group_commands;
pub mod host_commands;
pub mod sftp_commands;
pub mod ssh_commands;

pub use app_commands::{
    app_info, backup_create, backup_list, backup_restore, clear_logs, data_retention_preview,
    delete_local_data, inspect_logs, open_external_url, recovery_inspect_db, recovery_retry,
    startup_status, third_party_notices, AppCommandError, AppInfo, BackupEntry,
    DataRetentionPreview, DbInspection, DbStatus, DeleteDataResult, RestoreOutcome, StartupStatus,
    ThirdPartyNotices,
};
pub use auronex_core::telemetry::log_store::LogView;
pub use credential_commands::{delete_host_password, save_host_password, CredentialCommandError};
pub use group_commands::{create_group, delete_group, list_groups, rename_group, GroupView};
pub use host_commands::{
    batch_hosts, create_host, delete_hosts, duplicate_host, list_hosts, search_hosts,
    set_host_favorite, update_host, HostInput, HostView,
};
pub use sftp_commands::{
    sftp_cancel_task, sftp_connect, sftp_delete, sftp_download, sftp_list_dir, sftp_mkdir,
    sftp_pump, sftp_rename, sftp_tasks, sftp_upload, sftp_upload_bytes, SftpCommandError,
    SftpDirListing, SftpEntry,
};
pub use ssh_commands::{
    host_key_forget, host_key_trust, ssh_auth_respond, ssh_connect, ssh_current_dir,
    ssh_disconnect, ssh_metrics, ssh_resize, ssh_send_input, ssh_test_connection, SshCommandError,
    TauriEventSink,
};
