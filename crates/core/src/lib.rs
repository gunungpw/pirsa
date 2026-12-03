//! Platform-independent logic for Pirsa.
//!
//! This crate contains search ranking, file-search trigger parsing, frecency
//! scoring, shared models, and small utilities. The Numbat calculator lives in
//! its own crate so this one stays fast to compile. It intentionally has no
//! Windows or iced dependencies.

pub mod config;
pub mod folders;
pub mod frecency;
pub mod keybind;
pub mod model;
pub mod results;
pub mod search;
pub mod search_scope;
pub mod settings;
pub mod util;

pub use config::{ConfigError, WindowMemory};
pub use frecency::{FrecencyConfig, UsageStats};
pub use keybind::{BindingAction, KeyChord};
pub use model::{AppEntry, FileEntry, HotkeyStatus, Icon, LaunchTarget, ScanResult};
pub use results::ResultRow;
pub use search::AppHit;
pub use search_scope::{DriveInfo, DriveKind, DriveMode, SearchScope};
pub use settings::{FontChoice, Settings, ThemeChoice};
