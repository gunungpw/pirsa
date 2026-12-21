//! User-editable configuration for Pirsa.
//!
//! This crate owns the single `settings.toml` file: appearance, key
//! bindings, and file-search scope. It also holds the index-status types
//! and the small shared utilities used to read and write that file. It has
//! no Windows, GUI, or calculator dependencies. (Window placement is not
//! persisted here or anywhere: windows are centered on the foreground
//! monitor at show time — see `pirsa-platform::window`.)

pub mod config;
mod index_status;
pub mod keybind;
pub mod search_scope;
pub mod settings;
pub mod util;

/// Test-only helpers for the crate's own unit tests. Integration tests in
/// other crates must use `pirsa_config::config::set_test_config_path`
/// directly (serialized, since the override is process-wide).
#[cfg(test)]
pub mod test_support;

pub use config::{ConfigError, load_settings_and_scope};
pub use index_status::{IndexPhase, IndexStatus};
pub use keybind::{BindingAction, KeyChord};
pub use search_scope::{CompiledScope, SearchScope};
pub use settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
