//! Tauri command entry points (PROJECT_STRUCTURE §3).
//!
//! Commands validate every parameter, delegate to repositories/services,
//! and return only safe, non-secret data. They never perform long-running
//! work or construct shell commands.

pub mod host_commands;

pub use host_commands::{
    batch_hosts, create_host, delete_hosts, duplicate_host, list_hosts, search_hosts,
    set_host_favorite, update_host, HostInput, HostView,
};
