//! Filesystem discovery and watching for the file index.
//!
//! Scan policy lives here: which directories are excluded, how deep to walk,
//! and how watcher events are reduced to paths. The index crate owns the
//! database writes and re-stats the paths this crate reports.

pub mod walker;
pub mod watcher;

pub use walker::{is_excluded_tree, walk, walk_one};
pub use watcher::{path_is_ignored, start as watch};
