//! Application composition root (PROJECT_STRUCTURE §3).

pub mod runtime;
pub mod state;

pub use runtime::{AppRuntime, RuntimePaths};
pub use state::AppState;
