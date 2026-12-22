//! Shared scaffolding for the two serialized TOML history files
//! (clipboard and calculator): load a validated `entries` array,
//! save entries atomically, and run the serialized-write dance
//! through `PersistState`. Entry-specific parse and serialization
//! stay with each history's owner.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// Distinguishes concurrent save temp files across both histories.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Parses the shared history-file shape: a `version` integer table
/// with an `entries` array of tables. Returns `None` (after logging)
/// when the file is unreadable or not a TOML table at all.
pub(super) fn load_history_table(path: &Path, kind: &str) -> Option<Vec<toml::Value>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return None;
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        util::log(format!("ignoring unreadable {kind} history"));
        return None;
    };
    match table.get("entries") {
        Some(toml::Value::Array(items)) => Some(items.clone()),
        _ => Some(Vec::new()),
    }
}

/// Serializes `entries` (already-built TOML tables) and writes them
/// atomically beside `path`, creating parent directories as needed.
pub(super) fn save_history_table(path: &Path, items: Vec<toml::Value>) -> std::io::Result<()> {
    let mut table = toml::Table::new();
    let _ = table.insert("version".to_owned(), toml::Value::Integer(1));
    let _ = table.insert("entries".to_owned(), toml::Value::Array(items));

    let body = toml::to_string_pretty(&table)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let temporary = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    util::write_atomic(&temporary, path, body.as_bytes())
}

/// Requests a serialized write of one history file through its
/// `PersistState`: coalesces while a write is in flight, otherwise
/// spawns the blocking save of `snapshot` and completes with
/// `complete(generation, result)`.
pub(super) fn request_history_write<T, F, C>(
    persist: &mut PersistState,
    path: PathBuf,
    snapshot: T,
    save: F,
    complete: C,
    task_failed: &'static str,
) -> Task
where
    T: Send + 'static,
    F: FnOnce(&Path, &T) -> std::io::Result<()> + Send + 'static,
    C: FnOnce(u64, Result<(), String>) -> Message + Send + Copy + 'static,
{
    let Some(generation) = persist.request() else {
        return Task::none();
    };
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                save(&path, &snapshot).map_err(|error| error.to_string())
            })
            .await
            .unwrap_or_else(|_| Err(task_failed.to_owned()))
        },
        move |result| complete(generation, result),
    )
}

impl Launcher {
    /// Resolves the history path (explicit override, else the per-user
    /// data directory), warning + setting a notice when there is none.
    pub(super) fn resolve_history_path(
        &mut self,
        override_path: Option<&PathBuf>,
        file_name: &str,
        kind: &str,
    ) -> Option<PathBuf> {
        let path = override_path
            .cloned()
            .or_else(|| util::data_directory().map(|directory| directory.join(file_name)));
        if path.is_none() {
            util::log(format!("could not save {kind} history: no data directory"));
            self.settings_ui.notice =
                Some(format!("Could not save {kind} history: no data directory"));
        }
        path
    }

    /// Logs a failed history save, sets the settings notice, batches
    /// the follow-up write `next`, and finishes a pending quit when
    /// all writes have drained.
    pub(super) fn finish_history_persist(
        &mut self,
        result: Result<(), String>,
        kind: &str,
        next: Task,
    ) -> Task {
        if let Err(error) = &result {
            util::log(format!("could not save {kind} history: {error}"));
            self.settings_ui.notice = Some(format!("Could not save {kind} history: {error}"));
        }
        Task::batch([next, self.finish_quit()])
    }
}
