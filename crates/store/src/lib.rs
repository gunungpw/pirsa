//! Durable entry, usage, and metadata storage for the file index.
//!
//! The store is a directory with an entries snapshot, a usage snapshot, a
//! metadata file, and an append-only journal. Opening the store loads the
//! snapshots and replays the journal, so the whole index is in memory.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use fs2::FileExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::{file_item_id as item_id, path_key};

pub const SCHEMA_VERSION: u64 = 2;

const MAGIC: [u8; 4] = *b"PRSA";
const FORMAT_VERSION: u32 = 2;
const JOURNAL_COMPACT_BYTES: u64 = 1024 * 1024;

/// One indexed file or directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryMeta {
    /// Shared with the snapshot's id index so the path is not stored twice.
    pub item_id: std::sync::Arc<str>,
    pub display: String,
    pub name: String,
    pub is_dir: bool,
    pub mtime: i64,
    pub size: u64,
    pub indexed_at: i64,
}

impl EntryMeta {
    /// Builds file metadata from a path.
    #[must_use]
    pub fn from_path(path: &Path, metadata: &fs::Metadata, now: i64) -> Self {
        let display = path.to_string_lossy().into_owned();
        let path_key = path_key(path);
        let name = path.file_name().map_or_else(
            || display.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_secs() as i64);

        Self {
            item_id: std::sync::Arc::from(item_id(&path_key)),
            display,
            name,
            is_dir: metadata.is_dir(),
            mtime,
            size: metadata.len(),
            indexed_at: now,
        }
    }

    /// Normalized path key, derived from the stable item id.
    #[must_use]
    pub fn path_key(&self) -> &str {
        self.item_id.strip_prefix("file:").unwrap_or(&self.item_id)
    }
}

#[derive(Serialize, Deserialize)]
struct EntriesFile {
    magic: [u8; 4],
    format: u32,
    generation: u64,
    entries: Vec<EntryMeta>,
}

#[derive(Serialize, Deserialize)]
struct UsageFile {
    magic: [u8; 4],
    format: u32,
    generation: u64,
    usage: Vec<(String, UsageStats)>,
}

#[derive(Serialize, Deserialize)]
struct MetaFile {
    magic: [u8; 4],
    format: u32,
    generation: u64,
    meta: HashMap<String, String>,
}

#[derive(Serialize, Deserialize)]
enum JournalRecord {
    Insert(Vec<EntryMeta>),
    Remove(Vec<String>),
    Usage(Vec<(String, UsageStats)>),
    RemoveUsage(Vec<String>),
    ClearUsage,
    Meta(String, String),
}

struct Store {
    generation: u64,
    entries: HashMap<std::sync::Arc<str>, std::sync::Arc<EntryMeta>>,
    usage: HashMap<String, UsageStats>,
    meta: HashMap<String, String>,
    journal: File,
    journal_len: u64,
    snapshot_len: u64,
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

        let entries: Vec<EntryMeta> = state
            .entries
            .values()
            .map(|entry| (**entry).clone())
            .collect();
        let entries_bytes = bincode::serialize(&EntriesFile {
            magic: MAGIC,
            format: FORMAT_VERSION,
            generation: next,
            entries,
        })?;

        let usage: Vec<(String, UsageStats)> = state
            .usage
            .iter()
            .map(|(key, stats)| (key.clone(), *stats))
            .collect();
        let usage_bytes = bincode::serialize(&UsageFile {
            magic: MAGIC,
            format: FORMAT_VERSION,
            generation: next,
            usage,
        })?;

        let entries_path = self.directory.join(format!("entries-{next}.bin"));
        let usage_path = self.directory.join(format!("usage-{next}.bin"));
        write_atomic(&entries_path, &entries_bytes)?;
        write_atomic(&usage_path, &usage_bytes)?;

        let journal_path = self.directory.join(format!("journal-{next}.bin"));
        let journal = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&journal_path)?;

        let meta_bytes = bincode::serialize(&MetaFile {
            magic: MAGIC,
            format: FORMAT_VERSION,
            generation: next,
            meta: state.meta.clone(),
        })?;
        write_atomic(&self.directory.join("meta.bin"), &meta_bytes)?;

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

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = path.with_extension("tmp");
    {
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

fn read_bincode<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bincode::deserialize(&bytes)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5_u32;

    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }

    hash
}

fn append(state: &mut Store, record: &JournalRecord) -> Result<()> {
    let payload = bincode::serialize(record)?;
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&checksum(&payload).to_le_bytes());
    frame.extend_from_slice(&payload);

    state.journal.write_all(&frame)?;
    state.journal.flush()?;
    state.journal.sync_data()?;
    state.journal_len += frame.len() as u64;

    Ok(())
}

fn replay(path: &Path, store: &mut Store) -> Result<u64> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };

    let mut position = 0;

    while position + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[position..position + 4].try_into().unwrap()) as usize;
        let crc = u32::from_le_bytes(bytes[position + 4..position + 8].try_into().unwrap());
        let start = position + 8;
        let end = start + len;

        if end > bytes.len() {
            break;
        }

        let payload = &bytes[start..end];
        if checksum(payload) != crc {
            break;
        }

        let Ok(record) = bincode::deserialize::<JournalRecord>(payload) else {
            break;
        };

        apply(store, record);
        position = end;
    }

    Ok(position as u64)
}

fn apply(store: &mut Store, record: JournalRecord) {
    match record {
        JournalRecord::Insert(entries) => {
            for entry in entries {
                store.entries.insert(
                    std::sync::Arc::clone(&entry.item_id),
                    std::sync::Arc::new(entry),
                );
            }
        }
        JournalRecord::Remove(ids) => {
            for id in ids {
                store.entries.remove(id.as_str());
            }
        }
        JournalRecord::Usage(rows) => {
            for (key, stats) in rows {
                store.usage.insert(key, stats);
            }
        }
        JournalRecord::RemoveUsage(ids) => {
            for id in ids {
                store.usage.remove(&id);
            }
        }
        JournalRecord::ClearUsage => store.usage.clear(),
        JournalRecord::Meta(key, value) => {
            store.meta.insert(key, value);
        }
    }
}

fn fresh_store(directory: &Path) -> Result<Store> {
    let journal_path = directory.join("journal-0.bin");
    let journal = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&journal_path)?;

    Ok(Store {
        generation: 0,
        entries: HashMap::new(),
        usage: HashMap::new(),
        meta: HashMap::from([
            ("schema_version".to_owned(), SCHEMA_VERSION.to_string()),
            ("index_complete".to_owned(), "0".to_owned()),
        ]),
        journal,
        journal_len: 0,
        snapshot_len: 0,
    })
}

fn load_state(directory: &Path) -> Result<Store> {
    let Some(meta_file) = read_bincode::<MetaFile>(&directory.join("meta.bin"))? else {
        return fresh_store(directory);
    };

    let generation = meta_file.generation;

    if meta_file.magic != MAGIC || meta_file.format != FORMAT_VERSION {
        // A changed on-disk record layout makes old entries unreadable. Start
        // a fresh generation so the next scan rebuilds them, but keep any
        // usage rows, which have their own stable encoding.
        let mut store = fresh_store(directory)?;

        if meta_file.magic == MAGIC
            && let Ok(Some(usage)) =
                read_bincode::<UsageFile>(&directory.join(format!("usage-{generation}.bin")))
        {
            store.usage = usage.usage.into_iter().collect();
        }

        store.generation = generation.wrapping_add(1);
        return Ok(store);
    }

    let entries =
        read_bincode::<EntriesFile>(&directory.join(format!("entries-{generation}.bin")))?
            .filter(|file| file.magic == MAGIC && file.format == FORMAT_VERSION)
            .map_or_else(Vec::new, |file| file.entries);
    let usage = read_bincode::<UsageFile>(&directory.join(format!("usage-{generation}.bin")))?
        .filter(|file| file.magic == MAGIC && file.format == FORMAT_VERSION)
        .map_or_else(Vec::new, |file| file.usage);

    let journal_path = directory.join(format!("journal-{generation}.bin"));
    let journal = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&journal_path)?;
    let snapshot_len = fs::metadata(directory.join(format!("entries-{generation}.bin")))
        .map_or(0, |metadata| metadata.len());

    let actual = journal.metadata().map_or(0, |metadata| metadata.len());
    let mut store = Store {
        generation,
        entries: entries
            .into_iter()
            .map(|entry| {
                (
                    std::sync::Arc::clone(&entry.item_id),
                    std::sync::Arc::new(entry),
                )
            })
            .collect(),
        usage: usage.into_iter().collect(),
        meta: meta_file.meta,
        journal,
        journal_len: 0,
        snapshot_len,
    };

    let valid = replay(&journal_path, &mut store)?;

    if valid < actual {
        // Ignore a torn tail left by a crash.
        store.journal.set_len(valid)?;
    }
    store.journal_len = valid;

    Ok(store)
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
        .get("schema_version")
        .and_then(|value| value.parse::<u64>().ok());

    if current == Some(SCHEMA_VERSION) {
        return Ok(());
    }

    // Entry records are derived data; drop and rebuild them. Usage survives a
    // schema bump because UsageStats has its own versioned encoding.
    state.entries.clear();
    state
        .meta
        .insert("schema_version".to_owned(), SCHEMA_VERSION.to_string());
    state
        .meta
        .insert("index_complete".to_owned(), "0".to_owned());
    db.persist_generation(&mut state)?;

    Ok(())
}

pub fn get_meta(db: &Database, key: &str) -> Result<Option<String>> {
    Ok(db.lock()?.meta.get(key).cloned())
}

#[cfg(test)] // used by the test helpers below
pub fn set_meta(db: &Database, key: &str, value: &str) -> Result<()> {
    let mut state = db.lock()?;
    state.meta.insert(key.to_owned(), value.to_owned());
    append(
        &mut state,
        &JournalRecord::Meta(key.to_owned(), value.to_owned()),
    )?;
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

pub fn load_usage(db: &Database) -> Result<HashMap<String, UsageStats>> {
    Ok(db.lock()?.usage.clone())
}

/// Writes a batch of usage rows in one commit.
pub fn store_usage(db: &Database, rows: &[(String, UsageStats)]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    for (item_id, stats) in rows {
        state.usage.insert(item_id.clone(), *stats);
    }

    append(&mut state, &JournalRecord::Usage(rows.to_vec()))?;
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes every usage row in one commit.
pub fn clear_usage(db: &Database) -> Result<()> {
    let mut state = db.lock()?;
    state.usage.clear();
    append(&mut state, &JournalRecord::ClearUsage)?;
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes usage rows in one commit.
pub fn remove_usage(db: &Database, item_ids: &[String]) -> Result<()> {
    if item_ids.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    for item_id in item_ids {
        state.usage.remove(item_id);
    }

    append(&mut state, &JournalRecord::RemoveUsage(item_ids.to_vec()))?;
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Removes several paths and all their descendants.
pub fn remove_paths(db: &Database, roots: &[String]) -> Result<Vec<String>> {
    if roots.is_empty() {
        return Ok(Vec::new());
    }

    let mut state = db.lock()?;
    let prefixes: Vec<String> = roots.iter().map(|root| format!("{root}\\")).collect();
    let removed: Vec<String> = state
        .entries
        .keys()
        .filter(|id| {
            let text = id.as_ref();
            roots.iter().any(|root| root == text)
                || prefixes.iter().any(|prefix| text.starts_with(prefix))
        })
        .map(ToString::to_string)
        .collect();

    if removed.is_empty() {
        return Ok(removed);
    }

    for id in &removed {
        state.entries.remove(id.as_str());
    }

    append(&mut state, &JournalRecord::Remove(removed.clone()))?;
    db.maybe_compact(&mut state)?;

    Ok(removed)
}

/// Removes a path and all descendants.
pub fn remove_path(db: &Database, root: &str) -> Result<Vec<String>> {
    remove_paths(db, &[root.to_owned()])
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
) -> Result<()> {
    let mut state = db.lock()?;
    state.entries = entries
        .iter()
        .map(|entry| {
            (
                std::sync::Arc::clone(&entry.item_id),
                std::sync::Arc::clone(entry),
            )
        })
        .collect();
    state
        .meta
        .insert("index_complete".to_owned(), "1".to_owned());
    state
        .meta
        .insert("fingerprint".to_owned(), fingerprint.to_owned());
    state
        .meta
        .insert("last_full_scan".to_owned(), now.to_string());

    let mut stored_roots = String::new();
    for root in roots {
        stored_roots.push_str(&root.to_string_lossy());
        stored_roots.push('\n');
    }
    state.meta.insert("roots".to_owned(), stored_roots);

    db.persist_generation(&mut state)?;
    Ok(())
}

/// Inserts entries in one commit.
pub fn insert_entries(db: &Database, entries: &[std::sync::Arc<EntryMeta>]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    let mut state = db.lock()?;

    for entry in entries {
        state.entries.insert(
            std::sync::Arc::clone(&entry.item_id),
            std::sync::Arc::clone(entry),
        );
    }

    let records: Vec<EntryMeta> = entries.iter().map(|entry| (**entry).clone()).collect();
    append(&mut state, &JournalRecord::Insert(records))?;
    db.maybe_compact(&mut state)?;
    Ok(())
}

/// Reads roots stored in the metadata, if present.
#[cfg(test)]
pub fn load_roots(db: &Database) -> Result<Vec<PathBuf>> {
    let Some(bytes) = get_meta(db, "roots")? else {
        return Ok(Vec::new());
    };

    // Roots are stored as a newline list so the CLI can inspect them without
    // bincode. Paths cannot contain a newline on Windows.
    Ok(bytes.lines().map(PathBuf::from).collect())
}

#[cfg(test)] // replace_entries stores roots in its commit
pub fn store_roots(db: &Database, roots: &[PathBuf]) -> Result<()> {
    let mut value = String::new();
    for root in roots {
        value.push_str(&root.to_string_lossy());
        value.push('\n');
    }
    set_meta(db, "roots", &value)
}

#[must_use]
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pirsa_rank::ids::app_item_id;

    fn temp_db() -> (tempfile::TempDir, Database) {
        let directory = tempfile::tempdir().unwrap();
        let db = open(&directory.path().join("index")).unwrap();
        ensure_schema(&db).unwrap();
        (directory, db)
    }

    fn entry(name: &str) -> std::sync::Arc<EntryMeta> {
        let path = PathBuf::from(format!("C:\\work\\{name}"));
        std::sync::Arc::new(EntryMeta {
            item_id: item_id(&path_key(&path)).into(),
            display: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            is_dir: false,
            mtime: 1,
            size: 2,
            indexed_at: 3,
        })
    }

    #[test]
    fn replace_entries_updates_index_and_metadata_together() {
        let (_directory, db) = temp_db();
        insert_entries(&db, &[entry("old.txt")]).unwrap();

        let root = PathBuf::from("C:\\root");
        replace_entries(
            &db,
            &[entry("new.txt")],
            std::slice::from_ref(&root),
            "fingerprint-2",
            123,
        )
        .unwrap();

        let entries = load_entries(&db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "new.txt");
        assert_eq!(
            get_meta(&db, "fingerprint").unwrap().as_deref(),
            Some("fingerprint-2")
        );
        assert_eq!(load_roots(&db).unwrap(), vec![root]);
    }

    #[test]
    fn reopening_reads_snapshot_and_journal() {
        let directory = tempfile::tempdir().unwrap();
        let base = directory.path().join("index");
        let stats = UsageStats {
            launch_count: 7,
            first_seen: 1,
            last_used: 2,
        };

        {
            let db = open(&base).unwrap();
            ensure_schema(&db).unwrap();
            insert_entries(&db, &[entry("report.txt")]).unwrap();
            store_usage(&db, &[("file:c:\\work\\report.txt".to_owned(), stats)]).unwrap();
        }

        let db = open(&base).unwrap();
        let entries = load_entries(&db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "report.txt");
        assert_eq!(
            load_usage(&db)
                .unwrap()
                .get("file:c:\\work\\report.txt")
                .copied(),
            Some(stats)
        );
    }

    #[test]
    fn entries_and_usage_round_trip() {
        let (_directory, db) = temp_db();
        let rows = [entry("report.txt")];
        insert_entries(&db, &rows).unwrap();

        let loaded = load_entries(&db).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "report.txt");

        let stats = UsageStats {
            launch_count: 3,
            first_seen: 10,
            last_used: 20,
        };
        store_usage(&db, &[("file:c:\\work\\report.txt".to_owned(), stats)]).unwrap();
        assert_eq!(
            load_usage(&db)
                .unwrap()
                .get("file:c:\\work\\report.txt")
                .copied(),
            Some(stats)
        );
    }

    #[test]
    fn path_keys_normalize_case_and_separators() {
        let path = PathBuf::from("C:/Work/Reports/");

        assert_eq!(path_key(&path), "c:\\work\\reports");
        assert_eq!(item_id(&path_key(&path)), "file:c:\\work\\reports");
        assert_eq!(app_item_id("Notepad"), "app:Notepad");
    }

    #[test]
    fn removing_a_directory_removes_descendants() {
        let (_directory, db) = temp_db();
        insert_entries(
            &db,
            &[
                entry("reports"),
                entry("reports\\one.txt"),
                entry("reports\\two.txt"),
                entry("notes.txt"),
            ],
        )
        .unwrap();

        let removed = remove_path(&db, "file:c:\\work\\reports").unwrap();
        assert_eq!(removed.len(), 3);
        assert_eq!(load_entries(&db).unwrap().len(), 1);
    }

    #[test]
    fn schema_bump_clears_entries_but_keeps_usage() {
        let (_directory, db) = temp_db();
        insert_entries(&db, &[entry("report.txt")]).unwrap();
        let stats = UsageStats {
            launch_count: 1,
            first_seen: 1,
            last_used: 1,
        };
        store_usage(&db, &[("file:c:\\work\\report.txt".to_owned(), stats)]).unwrap();
        set_meta(&db, "schema_version", "1").unwrap();

        ensure_schema(&db).unwrap();

        assert!(load_entries(&db).unwrap().is_empty());
        assert_eq!(load_usage(&db).unwrap().len(), 1);
    }
}
