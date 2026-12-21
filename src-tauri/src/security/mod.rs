//! Security layer (PROJECT_STRUCTURE §3): input validation, redaction,
//! host-key trust, algorithm policy and secret lifetime.
//!
//! Stage 4 adds the SSH trust rules that must never be bypassed:
//! host-key pinning (RT-06-05) and the algorithm allowlist that forbids
//! silent downgrade (RT-06-01).

pub mod algorithm_policy;
pub mod host_key;

pub use algorithm_policy::{AlgorithmPolicy, NegotiatedAlgorithms};
pub use host_key::{HostKeyFingerprint, HostKeyRepository, TrustDecision};
