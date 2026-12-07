//! Filesystem watcher setup. Events are reduced to paths; the writer thread
//! re-stats them, so platform-specific Create/Modify/Remove/Rename variants do
//! not need separate database handlers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc::UnboundedSender;

use pirsa_config::CompiledScope;

use crate::walker::is_excluded_tree;

/// Starts a recursive watcher for every root.
///
/// The watcher itself is returned so the caller keeps it alive. Events wholly
/// inside excluded or system directories are dropped before they reach the
/// writer.
pub fn start(
    roots: &[PathBuf],
    scope: Arc<CompiledScope>,
    sender: UnboundedSender<Vec<PathBuf>>,
) -> notify::Result<notify::RecommendedWatcher> {
    let filter = Arc::clone(&scope);

    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) => {
                let paths: Vec<PathBuf> = event
                    .paths
                    .into_iter()
                    .filter(|path| !is_excluded_tree(path, &filter))
                    .collect();

                if !paths.is_empty() {
                    let _ = sender.send(paths);
                }
            }
            Err(error) => {
                pirsa_config::util::log(format!("file watcher error: {error}"));
            }
        })?;

    let mut watch_count = 0_usize;
    for root in roots {
        if root.is_dir() {
            if let Err(error) = watcher.watch(root, RecursiveMode::Recursive) {
                pirsa_config::util::log(format!("could not watch {}: {error}", root.display()));
            } else {
                watch_count += 1;
            }
        }
    }

    if watch_count == 0 {
        return Err(notify::Error::generic("no watcher roots were available"));
    }

    Ok(watcher)
}

/// Whether a path is filtered by the scope, for callers that only need the rule.
#[must_use]
pub fn path_is_ignored(path: &Path, scope: &CompiledScope) -> bool {
    is_excluded_tree(path, scope)
}
