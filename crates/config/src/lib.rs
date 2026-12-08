//! User-editable configuration for Pirsa.
//!
//! This crate owns the single `settings.toml` file: appearance, key
//! bindings, file-search scope, and remembered window placement. It also
//! holds the small shared utilities used to read and write that file. It has
//! no Windows, GUI, or Numbat dependencies.

pub mod config;
mod drives;
pub mod keybind;
pub mod search_scope;
pub mod settings;
pub mod util;

#[cfg(test)]
pub(crate) mod test_support;

pub use config::ConfigError;
pub use drives::{DriveDetails, DriveInfo, DriveKind, IndexStatus};
pub use keybind::{BindingAction, KeyChord};
pub use search_scope::{CompiledScope, DriveMode, SearchScope};
pub use settings::{FontChoice, Settings, ThemeChoice};
