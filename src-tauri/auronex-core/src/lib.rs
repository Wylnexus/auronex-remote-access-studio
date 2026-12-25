//! Auronex Remote Access Studio core crate (proprietary — see repository LICENSE).
//!
//! This crate contains the reusable, UI-agnostic core: SSH/SFTP transport
//! adapters, OS credential store, domain rules, host-key security, SQLite
//! storage/migrations/recovery and local telemetry/logging. It has **no**
//! Tauri, WebView or UI dependency and no process-global singleton; the desktop
//! shell (`src-tauri`) owns composition and the Tauri IPC command layer.
//!
//! SemVer note: the public API surface is versioned as 0.1.x during the
//! 0.1.0 candidate and intended to be additive-only (SemVer) once 1.0 is
//! frozen; see `docs/CORE_API_V1.md`.

pub mod adapters;
pub mod domain;
pub mod runtime;
pub mod security;
pub mod storage;
pub mod telemetry;

pub use runtime::{AppRuntime, RuntimePaths};
