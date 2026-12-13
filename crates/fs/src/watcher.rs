//! Filesystem watcher setup. Events are reduced to paths; the writer thread
//! re-stats them, so platform-specific Create/Modify/Remove/Rename variants do
//! not need separate database handlers.

use std::path::PathBuf;
use std::sync::Arc;

use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc::UnboundedSender;

use pirsa_config::CompiledScope;

use crate::walker::is_excluded_tree;

/// Starts a recursive watcher for every root.
///
/// The watcher itself is returned so the caller keeps it alive, along
/// with the roots that could not be watched (missing directory or watch
/// failure) so the caller can surface the stale-index risk instead of
/// silently serving it as complete. Events wholly inside excluded or
/// system directories are dropped before they reach the writer.
pub fn start(
    roots: &[PathBuf],
    scope: Arc<CompiledScope>,
    sender: UnboundedSender<Vec<PathBuf>>,
) -> notify::Result<(notify::RecommendedWatcher, Vec<PathBuf>)> {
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
    let mut failed_roots = Vec::new();
    for root in roots {
        if root.is_dir() {
            if let Err(error) = watcher.watch(root, RecursiveMode::Recursive) {
                pirsa_config::util::log(format!("could not watch {}: {error}", root.display()));
                failed_roots.push(root.clone());
            } else {
                watch_count += 1;
            }
        } else {
            failed_roots.push(root.clone());
        }
    }

    if watch_count == 0 {
        return Err(notify::Error::generic("no watcher roots were available"));
    }

    Ok((watcher, failed_roots))
}
