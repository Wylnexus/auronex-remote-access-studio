//! Domain layer: host/connection configuration rules and state
//! (PROJECT_STRUCTURE §3: no UI or system-API dependencies here).
//!
//! Stage 3 scope (PRD §5): groups, host/profile separation, validation,
//! copy/rename semantics, and SSH config import/export parsing.
//! Stage 4 scope (PRD §6): connection lifecycle state machine.

pub mod auth_policy;
pub mod group;
pub mod host_config;
pub mod host_service;
pub mod keepalive;
pub mod session;
pub mod sftp_queue;
pub mod ssh_config;
pub mod transfer;

pub use auth_policy::{AuthAttemptPolicy, AuthAttemptTracker};
pub use group::{Group, GroupRepository};
pub use host_config::{ConnectionProfile, ConnectionSnapshot, ProfileRepository};
pub use host_service::{BatchAction, HostQuery, SortField, SortSpec};
pub use keepalive::{KeepaliveSchedule, KeepaliveTracker};
pub use session::{
    ConnectionSession, ConnectionState, DisconnectReason, TransitionError,
    CANDIDATE_INPUT_QUEUE_CAPACITY,
};
pub use sftp_queue::{QueueError, SftpTask, SftpTaskKind, SftpTaskQueue, SftpTaskStatus};
pub use ssh_config::{parse_ssh_config, serialize_ssh_config, SshConfigEntry};
pub use transfer::{TransferOutcome, TransferProgress};
