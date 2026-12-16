//! Platform-independent logic for Pirsa.
//!
//! This crate contains search ranking, frecency
//! scoring, and shared models. User settings and TOML persistence live in
//! the separate `pirsa-config` crate. The Fend calculator lives in its own
//! crate so this one stays fast to compile. It intentionally has no Windows
//! or GUI dependencies.

pub mod model;
pub mod results;
pub mod search;

pub use model::{
    AppEntry, FileCategory, FileEntry, HotkeyStatus, LaunchTarget, ScanResult, file_category,
    file_kind_label,
};
pub use results::ResultRow;
pub use search::AppHit;
