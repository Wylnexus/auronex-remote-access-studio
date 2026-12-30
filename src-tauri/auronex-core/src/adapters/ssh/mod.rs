//! SSH transport adapter (PRD §6): real russh client wired to the security
//! policy modules and the host repository.

pub mod config;
pub mod handler;
pub mod host_key;
pub mod manager;

pub use config::{
    build_client_config, connect_timeout, preferred_algorithms, terminal_name, TerminalCapabilities,
};
pub use handler::{HostKeyObservation, HostKeyProbe, SshClientHandler, SshProbeHandler};
pub use manager::{
    AuthPromptItem, ConnectAuth, HostMetricsSample, NullEventSink, SessionEventSink, SshError,
    SshEvent, SshManager,
};
