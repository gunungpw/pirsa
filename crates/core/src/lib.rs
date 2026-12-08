//! Platform-independent logic for Pirsa.
//!
//! This crate contains search ranking, file-search trigger parsing, frecency
//! scoring, and shared models. User settings and TOML persistence live in
//! the separate `pirsa-config` crate. The Numbat calculator lives in its own
//! crate so this one stays fast to compile. It intentionally has no Windows
//! or GUI dependencies.

pub mod folders;
pub mod model;
pub mod results;
pub mod search;
pub mod text;

pub use model::{AppEntry, FileCategory, FileEntry, HotkeyStatus, LaunchTarget, ScanResult};
pub use results::ResultRow;
pub use search::AppHit;
