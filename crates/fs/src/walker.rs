//! Full scans and single-directory reconciliation using the ignore walker.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ignore::{ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};

use pirsa_config::CompiledScope;
use pirsa_store::EntryMeta;

const SYSTEM_DIRECTORIES: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "perflogs",
];

/// Whether `path` is a system directory at a drive root. Anchoring to
/// the root keeps user folders that happen to share a system name
/// (e.g. `~\projects\windows\`) searchable.
fn is_system_directory(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
        return false;
    };
    if !SYSTEM_DIRECTORIES
        .iter()
        .any(|dir| name.eq_ignore_ascii_case(dir))
    {
        return false;
    }
    path.parent()
        .is_some_and(|parent| parent.parent().is_none())
}

/// Whether a path or any ancestor is a skipped dot/artifact name, excluded,
/// or a system directory.
#[must_use]
pub fn is_excluded_tree(path: &Path, scope: &CompiledScope) -> bool {
    path.ancestors().any(|ancestor| {
        let name = ancestor
            .file_name()
            .map_or_default(|name| name.to_string_lossy());

        !name.is_empty()
            && (scope.is_dot_name_skipped(&name)
                || is_system_directory(ancestor)
                || scope.is_excluded(ancestor))
    })
}

/// Outcome of a walk, used to decide whether the index may be marked
/// complete.
#[derive(Debug, Clone, Copy, Default)]
pub struct WalkReport {
    /// Roots that existed and were handed to the walker.
    pub roots_walked: usize,
    /// Whether any root or entry could not be read.
    pub errors: bool,
}

impl WalkReport {
    /// Whether every configured root was walked without errors.
    #[must_use]
    pub fn is_complete(self, configured_roots: usize) -> bool {
        !self.errors && self.roots_walked == configured_roots
    }
}

/// Walks every configured root, yielding file and directory metadata.
///
/// The ignore crate supplies .gitignore handling. Dot/tool artifacts, explicit
/// exclusions, and Windows system directories are applied through filter_entry,
/// and symlinks/junctions are not followed.
pub fn walk(
    roots: &[PathBuf],
    scope: &Arc<CompiledScope>,
    mut sink: impl FnMut(EntryMeta),
) -> WalkReport {
    let mut report = WalkReport::default();

    for root in roots {
        if !root.exists() {
            continue;
        }

        let walked = walk_one(root, scope, &mut sink);
        report.roots_walked += walked.roots_walked;
        report.errors |= walked.errors;
    }

    report
}

/// Whether the entry's own name is skipped. Parents were already pruned
/// by `filter_entry`, so descendants never need ancestor checks during a
/// walk; the full ancestor check is only for watcher event paths.
fn is_self_excluded(path: &Path, scope: &CompiledScope) -> bool {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
        return false;
    };

    !name.is_empty()
        && (scope.is_dot_name_skipped(&name)
            || is_system_directory(path)
            || scope.is_excluded(path))
}

/// Walks one directory tree. Used by watcher reconciliation for a new or
/// renamed directory.
pub fn walk_one(
    root: &Path,
    scope: &Arc<CompiledScope>,
    sink: &mut impl FnMut(EntryMeta),
) -> WalkReport {
    if is_excluded_tree(root, scope) {
        return WalkReport {
            roots_walked: 1,
            errors: false,
        };
    }

    let mut builder = WalkBuilder::new(root);
    // Dot/tool artifacts are filtered by CompiledScope, so let the walker
    // see them and apply the user's toggle/list ourselves.
    builder.hidden(false);
    builder.git_ignore(true);
    builder.git_global(true);
    builder.git_exclude(true);
    builder.follow_links(false);
    builder.max_depth(Some(scope.depth().saturating_add(1)));

    // filter_entry prunes whole excluded trees, so the loop below does not
    // need to check exclusions again for every entry it yields.
    let filter_scope = Arc::clone(scope);
    builder.filter_entry(move |entry| {
        entry.depth() == 0 || !is_self_excluded(entry.path(), &filter_scope)
    });

    // Parallel traversal: each worker thread accumulates its own entries
    // and merges once on drop, so there is no per-entry lock contention.
    // Entry order is nondeterministic; downstream ranking tie-breaks by
    // item id / timestamps, never by slot order.
    builder.threads(WALK_THREADS);
    let now = pirsa_store::now_secs();
    let collected = Arc::new(Mutex::new(Vec::new()));
    let errors = Arc::new(AtomicBool::new(false));
    let mut collect_builder = CollectBuilder {
        shared: Arc::clone(&collected),
        errors: Arc::clone(&errors),
        now,
    };
    builder.build_parallel().visit(&mut collect_builder);

    let mut entries = pirsa_config::util::lock_recover(&collected);
    for entry in entries.drain(..) {
        sink(entry);
    }

    WalkReport {
        roots_walked: 1,
        errors: errors.load(Ordering::Relaxed),
    }
}

/// Worker threads for the parallel walk. The index worker runs below
/// normal priority, so cap traversal threads instead of taking every core.
const WALK_THREADS: usize = 4;

struct CollectBuilder {
    shared: Arc<Mutex<Vec<EntryMeta>>>,
    errors: Arc<AtomicBool>,
    now: i64,
}

impl<'s> ParallelVisitorBuilder<'s> for CollectBuilder {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(CollectVisitor {
            shared: Arc::clone(&self.shared),
            errors: Arc::clone(&self.errors),
            local: Vec::new(),
            now: self.now,
        })
    }
}

struct CollectVisitor {
    shared: Arc<Mutex<Vec<EntryMeta>>>,
    errors: Arc<AtomicBool>,
    local: Vec<EntryMeta>,
    now: i64,
}

impl CollectVisitor {
    fn mark_error(&self) {
        self.errors.store(true, Ordering::Relaxed);
    }
}

impl Drop for CollectVisitor {
    fn drop(&mut self) {
        if self.local.is_empty() {
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.append(&mut self.local);
        } else {
            self.mark_error();
        }
    }
}

impl ParallelVisitor for CollectVisitor {
    fn visit(&mut self, result: Result<ignore::DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = result else {
            self.mark_error();
            return WalkState::Continue;
        };

        // The configured root itself is not a result; its children are.
        if entry.depth() == 0 {
            return WalkState::Continue;
        }

        let Some(file_type) = entry.file_type() else {
            self.mark_error();
            return WalkState::Continue;
        };

        if file_type.is_symlink() {
            return WalkState::Continue;
        }

        let Ok(metadata) = entry.metadata() else {
            self.mark_error();
            return WalkState::Continue;
        };

        self.local
            .push(EntryMeta::from_path(entry.path(), &metadata, self.now));
        WalkState::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pirsa_config::SearchScope;

    fn scope() -> Arc<CompiledScope> {
        let scope = SearchScope {
            exclude: vec!["node_modules".to_owned()],
            skip_dotfiles: false,
            depth: 8,
            ..SearchScope::default()
        };

        Arc::new(CompiledScope::new(&scope))
    }

    #[test]
    fn walks_files_and_directories_but_skips_excluded_names() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(root.join("reports")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::write(root.join("reports").join("annual.txt"), b"x").unwrap();
        std::fs::write(root.join("node_modules").join("skip.txt"), b"x").unwrap();

        let mut found = Vec::new();
        walk(std::slice::from_ref(&root), &scope(), |entry| {
            found.push(entry.name);
        });

        assert!(found.iter().any(|name| name == "annual.txt"));
        assert!(found.iter().any(|name| name == "reports"));
        assert!(!found.iter().any(|name| name == "skip.txt"));
    }

    #[test]
    fn parallel_walk_collects_every_entry_exactly_once() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let mut expected = Vec::new();

        for dir_index in 0..4 {
            let dir = root.join(format!("dir{dir_index}"));
            std::fs::create_dir_all(&dir).unwrap();
            expected.push(format!("dir{dir_index}"));
            for file_index in 0..50 {
                let name = format!("file-{dir_index}-{file_index}.txt");
                std::fs::write(dir.join(&name), b"x").unwrap();
                expected.push(name);
            }
        }
        expected.sort();

        let mut found = Vec::new();
        walk(std::slice::from_ref(&root), &scope(), |entry| {
            found.push(entry.name);
        });
        found.sort();

        assert_eq!(found, expected);
    }

    #[test]
    fn excluded_root_yields_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("node_modules");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("skip.txt"), b"x").unwrap();

        let mut found = Vec::new();
        walk(std::slice::from_ref(&root), &scope(), |entry| {
            found.push(entry.name);
        });

        assert!(found.is_empty());
    }

    #[test]
    fn excluded_ancestors_are_recognized() {
        let scope = Arc::new(CompiledScope::new(&SearchScope {
            skip_dotfiles: false,
            ..SearchScope::default()
        }));

        assert!(is_excluded_tree(
            Path::new("C:\\Users\\me\\AppData\\Local\\cache.bin"),
            &scope
        ));
        assert!(is_excluded_tree(
            Path::new("C:\\Program Files\\App\\tool.exe"),
            &scope
        ));
        assert!(!is_excluded_tree(
            Path::new("C:\\Users\\me\\Documents\\notes.txt"),
            &scope
        ));
        // System names below a drive root are ordinary user folders.
        assert!(!is_excluded_tree(
            Path::new("C:\\Users\\me\\projects\\windows\\notes.txt"),
            &scope
        ));
        assert!(!is_excluded_tree(
            Path::new("C:\\Users\\me\\recovery\\notes.txt"),
            &scope
        ));
    }

    #[test]
    fn user_folder_named_like_a_system_directory_is_walked() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(root.join("windows")).unwrap();
        std::fs::write(root.join("windows").join("notes.txt"), b"x").unwrap();

        let mut found = Vec::new();
        walk(std::slice::from_ref(&root), &scope(), |entry| {
            found.push(entry.name);
        });

        assert!(found.iter().any(|name| name == "notes.txt"));
    }

    #[test]
    fn missing_roots_make_the_walk_incomplete() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();

        let complete = walk(std::slice::from_ref(&root), &scope(), |_| {});
        assert!(complete.is_complete(1));

        let missing = root.join("missing");
        let report = walk(&[root, missing], &scope(), |_| {});
        assert_eq!(report.roots_walked, 1);
        assert!(!report.is_complete(2));
    }
}
