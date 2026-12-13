//! Durable entry, usage, and metadata storage for the file index.
//!
//! The store is a directory with an entries snapshot, a usage snapshot, a
//! metadata file, and an append-only journal. Opening the store loads the
//! snapshots and replays the journal, so the whole index is in memory.

mod journal;
mod model;
mod snapshot;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use fs2::FileExt;

use pirsa_config::util;
use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::ItemId;

use journal::{JournalRecord, append};
use model::{EntriesRef, MetaRef, UsageRef};
use snapshot::{FORMAT_VERSION, JOURNAL_COMPACT_BYTES, MAGIC, load_state, write_bincode_atomic};

pub use model::EntryMeta;

pub const SCHEMA_VERSION: u64 = 3;

/// Metadata keys persisted in `meta.bin`.
pub const META_SCHEMA_VERSION: &str = "schema_version";
pub const META_INDEX_COMPLETE: &str = "index_complete";
pub const META_FINGERPRINT: &str = "fingerprint";
pub const META_LAST_FULL_SCAN: &str = "last_full_scan";
pub const META_ROOTS: &str = "roots";

pub(crate) struct Store {
    pub(crate) generation: u64,
    pub(crate) entries: HashMap<ItemId, std::sync::Arc<EntryMeta>>,
    pub(crate) usage: HashMap<ItemId, UsageStats>,
    pub(crate) meta: HashMap<String, String>,
    pub(crate) journal: File,
    pub(crate) journal_len: u64,
    pub(crate) snapshot_len: u64,
}

/// An open store with its in-memory state and exclusive writer lock.
pub struct Database {
    directory: PathBuf,
    state: Mutex<Store>,
    _lock: File,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    fn lock(&self) -> Result<MutexGuard<'_, Store>> {
        self.state
            .lock()
            .map_err(|_| anyhow::anyhow!("the index state lock was poisoned"))
    }

    fn persist_generation(&self, state: &mut Store) -> Result<()> {
        let next = state.generation + 1;

        // Borrowed views serialize the in-memory entries directly instead
        // of deep-cloning every string first; the encoded form is
        // identical to the owned file structs used for reading.
        let entries: Vec<&EntryMeta> = state.entries.values().map(|entry| &**entry).collect();
        let usage: Vec<(&ItemId, &UsageStats)> = state.usage.iter().collect();

        let entries_path = self.directory.join(format!("entries-{next}.bin"));
        let usage_path = self.directory.join(format!("usage-{next}.bin"));
        write_bincode_atomic(
            &entries_path,
            &EntriesRef {
                magic: MAGIC,
                format: FORMAT_VERSION,
                generation: next,
                entries: &entries,
            },
        )?;
        write_bincode_atomic(
            &usage_path,
            &UsageRef {
                magic: MAGIC,
                format: FORMAT_VERSION,
                generation: next,
                usage: &usage,
            },
        )?;

        let journal_path = self.directory.join(format!("journal-{next}.bin"));
        let journal = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&journal_path)?;

        write_bincode_atomic(
            &self.directory.join("meta.bin"),
            &MetaRef {
                magic: MAGIC,
                format: FORMAT_VERSION,
                generation: next,
                meta: &state.meta,
            },
        )?;

        let old = state.generation;
        state.generation = next;
        state.journal = journal;
        state.journal_len = 0;
        state.snapshot_len = fs::metadata(&entries_path).map_or(0, |metadata| metadata.len());

        if old != 0 {
            let _ = fs::remove_file(self.directory.join(format!("entries-{old}.bin")));
            let _ = fs::remove_file(self.directory.join(format!("usage-{old}.bin")));
            let _ = fs::remove_file(self.directory.join(format!("journal-{old}.bin")));
        }

        Ok(())
    }

    fn maybe_compact(&self, state: &mut Store) -> Result<()> {
        let threshold = JOURNAL_COMPACT_BYTES.max(state.snapshot_len / 10);

        if state.journal_len > threshold {
            self.persist_generation(state)?;
        }

        Ok(())
    }

    fn cleanup_stale(&self, state: &Store) {
        let keep = [
            format!("entries-{}.bin", state.generation),
            format!("usage-{}.bin", state.generation),
            format!("journal-{}.bin", state.generation),
        ];
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return;
        };

        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let managed = name.starts_with("entries-")
                || name.starts_with("usage-")
                || name.starts_with("journal-");

            if managed && !keep.contains(&name) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// Opens or creates the store derived from `path`.
pub fn open(path: &Path) -> Result<Database> {
    let directory = path.with_extension("store");
    fs::create_dir_all(&directory).context("creating the index directory")?;

    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("LOCK"))
        .context("opening the index lock")?;
    lock.try_lock_exclusive()
        .map_err(|_| anyhow::anyhow!("the file index is already open"))?;

    let state = load_state(&directory)?;
    let db = Database {
        directory,
        state: Mutex::new(state),
        _lock: lock,
    };

    {
        let mut state = db.lock()?;

        if state.generation == 0 {
            db.persist_generation(&mut state)?;
        } else {
            db.cleanup_stale(&state);
        }
    }

    Ok(db)
}

/// Initializes the schema version and clears entries if it changed.
pub fn ensure_schema(db: &Database) -> Result<()> {
    let mut state = db.lock()?;
    let current = state
        .meta
        .get(META_SCHEMA_VERSION)
        .and_then(|value| value.parse::<u64>().ok());

    if current == Some(SCHEMA_VERSION) {
        return Ok(());
    }

    // Entry records are derived data; drop and rebuild them. Usage survives a
    // schema bump because UsageStats has its own versioned encoding.
    state.entries.clear();
    state
        .meta
        .insert(META_SCHEMA_VERSION.to_owned(), SCHEMA_VERSION.to_string());
    state
        .meta
        .insert(META_INDEX_COMPLETE.to_owned(), "0".to_owned());
    db.persist_generation(&mut state)?;

    Ok(())
}

pub fn get_meta(db: &Database, key: &str) -> Result<Option<String>> {
    Ok(db.lock()?.meta.get(key).cloned())
}

/// Sets a metadata key, journaled like every other store mutation.
pub fn set_meta(db: &Database, key: &str, value: &str) -> Result<()> {
    let mut state = db.lock()?;
    append(
        &mut state,
        &JournalRecord::Meta(key.to_owned(), value.to_owned()),
    )?;
    state.meta.insert(key.to_owned(), value.to_owned());
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Loads every file entry.
pub fn load_entries(db: &Database) -> Result<Vec<std::sync::Arc<EntryMeta>>> {
    let state = db.lock()?;
    let mut entries: Vec<std::sync::Arc<EntryMeta>> =
        state.entries.values().map(std::sync::Arc::clone).collect();
    entries.sort_by(|left, right| left.item_id.cmp(&right.item_id));
    Ok(entries)
}

pub fn load_usage(db: &Database) -> Result<HashMap<ItemId, UsageStats>> {
    Ok(db.lock()?.usage.clone())
}

/// Writes a batch of usage rows in one commit.
pub fn store_usage(db: &Database, rows: &[(ItemId, UsageStats)]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    append(&mut state, &JournalRecord::Usage(rows.to_vec()))?;

    for (item_id, stats) in rows {
        state.usage.insert(item_id.clone(), *stats);
    }

    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes every usage row in one commit.
pub fn clear_usage(db: &Database) -> Result<()> {
    let mut state = db.lock()?;
    append(&mut state, &JournalRecord::ClearUsage)?;
    state.usage.clear();
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes usage rows in one commit.
pub fn remove_usage(db: &Database, item_ids: &[ItemId]) -> Result<()> {
    if item_ids.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    append(&mut state, &JournalRecord::RemoveUsage(item_ids.to_vec()))?;

    for item_id in item_ids {
        state.usage.remove(item_id);
    }

    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes several paths and all their descendants.
pub fn remove_paths(db: &Database, roots: &[ItemId]) -> Result<Vec<ItemId>> {
    if roots.is_empty() {
        return Ok(Vec::new());
    }

    let mut state = db.lock()?;
    let prefixes: Vec<String> = roots.iter().map(|root| format!("{root}\\")).collect();
    let removed: Vec<ItemId> = state
        .entries
        .keys()
        .filter(|id| {
            let text = id.as_ref();
            roots.iter().any(|root| root == text)
                || prefixes.iter().any(|prefix| text.starts_with(prefix))
        })
        .cloned()
        .collect();

    if removed.is_empty() {
        return Ok(removed);
    }

    append(&mut state, &JournalRecord::Remove(removed.clone()))?;

    for id in &removed {
        state.entries.remove(id.as_str());
    }

    db.maybe_compact(&mut state)?;

    Ok(removed)
}

/// Removes a path and all descendants.
pub fn remove_path(db: &Database, root: &str) -> Result<Vec<ItemId>> {
    remove_paths(db, &[ItemId::from(root)])
}

/// Atomically replaces the whole entry index and its metadata.
///
/// Usage rows are untouched so launches survive a rebuild for paths that still
/// exist.
pub fn replace_entries(
    db: &Database,
    entries: &[std::sync::Arc<EntryMeta>],
    roots: &[PathBuf],
    fingerprint: &str,
    now: i64,
    complete: bool,
) -> Result<()> {
    let mut state = db.lock()?;

    // Snapshot the values being replaced so a failed persist can roll
    // memory back to match the (still current) on-disk generation instead
    // of leaving memory, snapshot, and disk permanently diverged.
    let previous_entries = std::mem::replace(
        &mut state.entries,
        entries
            .iter()
            .map(|entry| (entry.item_id.clone(), std::sync::Arc::clone(entry)))
            .collect(),
    );
    let meta_keys = [
        META_INDEX_COMPLETE,
        META_FINGERPRINT,
        META_LAST_FULL_SCAN,
        META_ROOTS,
    ];
    let previous_meta: Vec<Option<String>> = meta_keys
        .iter()
        .map(|key| state.meta.get(*key).cloned())
        .collect();

    state.meta.insert(
        META_INDEX_COMPLETE.to_owned(),
        if complete { "1" } else { "0" }.to_owned(),
    );
    state
        .meta
        .insert(META_FINGERPRINT.to_owned(), fingerprint.to_owned());
    state
        .meta
        .insert(META_LAST_FULL_SCAN.to_owned(), now.to_string());

    let mut stored_roots = String::new();
    for root in roots {
        stored_roots.push_str(&root.to_string_lossy());
        stored_roots.push('\n');
    }
    state.meta.insert(META_ROOTS.to_owned(), stored_roots);

    if let Err(error) = db.persist_generation(&mut state) {
        state.entries = previous_entries;
        for (key, previous) in meta_keys.iter().zip(previous_meta) {
            match previous {
                Some(value) => {
                    state.meta.insert((*key).to_owned(), value);
                }
                None => {
                    state.meta.remove(*key);
                }
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Inserts entries in one commit.
pub fn insert_entries(db: &Database, entries: &[std::sync::Arc<EntryMeta>]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    append(&mut state, &JournalRecord::Insert(entries.to_vec()))?;

    for entry in entries {
        state
            .entries
            .insert(entry.item_id.clone(), std::sync::Arc::clone(entry));
    }

    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Reads roots stored in the metadata, if present.
#[cfg(test)]
pub fn load_roots(db: &Database) -> Result<Vec<PathBuf>> {
    let Some(bytes) = get_meta(db, META_ROOTS)? else {
        return Ok(Vec::new());
    };

    // Roots are stored as a newline list so the CLI can inspect them without
    // bincode. Paths cannot contain a newline on Windows.
    Ok(bytes.lines().map(PathBuf::from).collect())
}

#[must_use]
pub fn now_secs() -> i64 {
    util::now_secs()
}
