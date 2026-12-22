//! Adapter layer: concrete integrations behind service-level traits.
//!
//! Only modules assigned to this worker live here. `credential_store`
//! adapts the OS secure credential storage (see ADR-004). Storage and
//! telemetry adapters are owned by other work items and are added
//! separately by their owners.

pub mod credential_store;
pub mod sftp;
pub mod ssh;
