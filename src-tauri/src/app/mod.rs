//! Application composition root (PROJECT_STRUCTURE §3).

pub mod credentials;
pub mod state;

// Runtime paths/state live in the core crate (`auronex-core::runtime`).
pub use auronex_core::runtime::{AppRuntime, RuntimePaths};
pub use state::AppState;
