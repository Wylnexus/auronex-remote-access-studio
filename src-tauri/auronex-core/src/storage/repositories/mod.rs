//! Domain repositories over the storage layer (PROJECT_STRUCTURE §3/§7).
//!
//! Repositories expose explicit domain operations only; arbitrary SQL is
//! never offered to callers, and every multi-field change runs inside a
//! transaction whose success is the single authority for "saved" (RT-11-05).

pub mod host_repository;

pub use host_repository::{Host, HostRepository};
