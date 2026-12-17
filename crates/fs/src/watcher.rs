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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pirsa_config::{CompiledScope, SearchScope};
    use tokio::sync::mpsc;

    use super::start;

    fn scope() -> Arc<CompiledScope> {
        Arc::new(CompiledScope::new(&SearchScope::default()))
    }

    #[test]
    fn start_with_only_missing_roots_errors() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("does-not-exist");
        let (sender, _receiver) = mpsc::unbounded_channel();

        let result = start(&[missing], scope(), sender);

        assert!(result.is_err(), "no watchable root must be an error");
    }

    #[test]
    fn start_reports_failed_roots_alongside_watched_ones() {
        let directory = tempfile::tempdir().unwrap();
        let watching = directory.path().join("watching");
        std::fs::create_dir(&watching).unwrap();
        let missing = directory.path().join("does-not-exist");
        let (sender, _receiver) = mpsc::unbounded_channel();

        let (watcher, failed_roots) = start(&[watching, missing.clone()], scope(), sender)
            .expect("one watchable root is enough to start");

        assert_eq!(failed_roots, [missing]);
        drop(watcher);
    }
}
