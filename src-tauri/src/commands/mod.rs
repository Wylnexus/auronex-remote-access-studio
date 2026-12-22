//! Tauri command entry points (PROJECT_STRUCTURE §3).
//!
//! Commands validate every parameter, delegate to repositories/services,
//! and return only safe, non-secret data. They never perform long-running
//! work or construct shell commands.

pub mod host_commands;
pub mod sftp_commands;
pub mod ssh_commands;

pub use host_commands::{
    batch_hosts, create_host, delete_hosts, duplicate_host, list_hosts, search_hosts,
    set_host_favorite, update_host, HostInput, HostView,
};
pub use sftp_commands::{
    sftp_cancel_task, sftp_connect, sftp_delete, sftp_download, sftp_get_file, sftp_list_dir,
    sftp_mkdir, sftp_pump, sftp_put_file, sftp_rename, sftp_start_next, sftp_tasks, sftp_upload,
    SftpCommandError, SftpDirListing, SftpEntry,
};
pub use ssh_commands::{
    host_key_forget, host_key_trust, ssh_auth_respond, ssh_connect, ssh_disconnect, ssh_resize,
    ssh_send_input, SshCommandError, TauriEventSink,
};
