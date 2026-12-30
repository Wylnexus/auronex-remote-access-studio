fn main() {
    // Tauri v2 ACL：应用一旦通过 `AppManifest::commands` 声明了命令清单，
    // 只有清单内且被 capability 授予 `allow-<kebab-command>` 的命令才能被前端调用；
    // 遗漏会被运行时拒绝（"Command not found / not allowed"），真实应用将无法启动。
    // 本清单必须与 `src-tauri/src/lib.rs` 的 `generate_handler!` 以及
    // `src-tauri/capabilities/minimal.json` 保持完全一致；由 Rust 单测
    // `every_registered_command_is_acl_allowlisted` 与前端 security_config 测试守护。
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "app_version",
            "app_info",
            "startup_status",
            "inspect_logs",
            "clear_logs",
            "recovery_inspect_db",
            "recovery_retry",
            "backup_list",
            "backup_create",
            "backup_restore",
            "data_retention_preview",
            "delete_local_data",
            "open_external_url",
            "third_party_notices",
            "list_hosts",
            "search_hosts",
            "list_groups",
            "create_group",
            "rename_group",
            "delete_group",
            "create_host",
            "update_host",
            "set_host_favorite",
            "duplicate_host",
            "delete_hosts",
            "batch_hosts",
            "save_host_password",
            "delete_host_password",
            "ssh_connect",
            "ssh_send_input",
            "ssh_resize",
            "ssh_disconnect",
            "ssh_test_connection",
            "ssh_current_dir",
            "ssh_metrics",
            "ssh_auth_respond",
            "host_key_trust",
            "host_key_forget",
            "sftp_connect",
            "sftp_list_dir",
            "sftp_mkdir",
            "sftp_rename",
            "sftp_delete",
            "sftp_upload",
            "sftp_download",
            "sftp_tasks",
            "sftp_cancel_task",
            "sftp_pump",
            "sftp_upload_bytes",
        ]),
    ))
    .expect("failed to run tauri build script");
}
