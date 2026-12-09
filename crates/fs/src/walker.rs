//! Full scans and single-directory reconciliation using the ignore walker.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::WalkBuilder;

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
                || SYSTEM_DIRECTORIES
                    .iter()
                    .any(|dir| name.eq_ignore_ascii_case(dir))
                || scope.is_excluded(ancestor))
    })
}

/// Walks every configured root, yielding file and directory metadata.
///
/// The ignore crate supplies .gitignore handling. Dot/tool artifacts, explicit
/// exclusions, and Windows system directories are applied through filter_entry,
/// and symlinks/junctions are not followed.
pub fn walk(roots: &[PathBuf], scope: &Arc<CompiledScope>, mut sink: impl FnMut(EntryMeta)) {
    for root in roots {
        if !root.exists() {
            continue;
        }

        walk_one(root, scope, &mut sink);
    }
}

/// Walks one directory tree. Used by watcher reconciliation for a new or
/// renamed directory.
pub fn walk_one(root: &Path, scope: &Arc<CompiledScope>, sink: &mut impl FnMut(EntryMeta)) {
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
        entry.depth() == 0 || !is_excluded_tree(entry.path(), &filter_scope)
    });

    for result in builder.build() {
        let Ok(entry) = result else {
            continue;
        };

        // The configured root itself is not a result; its children are.
        if entry.depth() == 0 {
            continue;
        }

        let path = entry.path();

        let Some(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_symlink() {
            continue;
        }

        let Ok(metadata) = entry.metadata() else {
            continue;
        };

        sink(EntryMeta::from_path(
            path,
            &metadata,
            pirsa_store::now_secs(),
        ));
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
    }
}
