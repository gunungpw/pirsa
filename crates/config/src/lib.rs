//! User-editable configuration for Pirsa.
//!
//! This crate owns the single `settings.toml` file: appearance, key
//! bindings, file-search scope, and remembered window placement. It also
//! holds the small shared utilities used to read and write that file. It has
//! no Windows, GUI, or calculator dependencies.

pub mod config;
mod drives;
pub mod keybind;
pub mod search_scope;
pub mod settings;
pub mod util;

/// Test-only helpers for the crate's own unit tests. Integration tests in
/// other crates must use `pirsa_config::config::set_test_config_path`
/// directly (see `crates/gpui/tests/common`).
#[cfg(test)]
pub mod test_support;

pub use config::{ConfigError, load_settings_and_scope};
pub use drives::{DriveDetails, DriveInfo, DriveKind, IndexPhase, IndexStatus};
pub use keybind::{BindingAction, KeyChord};
pub use search_scope::{CompiledScope, SearchScope};
pub use settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
