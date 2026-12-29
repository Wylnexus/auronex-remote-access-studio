//! Adapter layer: concrete integrations behind service-level traits.
//!
//! Storage and telemetry adapters are owned by other work items and are
//! added separately by their owners.

pub mod sftp;
pub mod ssh;
