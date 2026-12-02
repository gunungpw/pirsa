//! redb tables, entry/usage records, and schema migrations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};

use pirsa_core::frecency::UsageStats;

pub const ENTRIES: TableDefinition<'static, &'static str, &'static [u8]> =
    TableDefinition::new("entries");
pub const USAGE: TableDefinition<'static, &'static str, &'static [u8]> =
    TableDefinition::new("usage");
pub const META: TableDefinition<'static, &'static str, &'static [u8]> =
    TableDefinition::new("meta");

pub const SCHEMA_VERSION: u64 = 2;
/// redb page cache limit. The default is 1 GiB, which is excessive for a
/// launcher index and competes with the in-memory search snapshot.
const CACHE_SIZE_BYTES: usize = 32 * 1024 * 1024;

/// One indexed file or directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryMeta {
    /// Shared with the snapshot's id index so the path is not stored twice.
    pub item_id: Arc<str>,
    pub display: String,
    pub name: String,
    pub path_key: String,
    pub is_dir: bool,
    pub mtime: i64,
    pub size: u64,
    pub indexed_at: i64,
}

impl EntryMeta {
    /// Builds file metadata from a path.
    #[must_use]
    pub fn from_path(path: &Path, metadata: &std::fs::Metadata, now: i64) -> Self {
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
            item_id: Arc::from(item_id(&path_key)),
            display,
            name,
            path_key,
            is_dir: metadata.is_dir(),
            mtime,
            size: metadata.len(),
            indexed_at: now,
        }
    }
}

/// Stable file id used by redb and the usage table.
#[must_use]
pub fn item_id(path_key: &str) -> String {
    format!("file:{path_key}")
}

/// Normalized path key: lower case, backslash separators, no trailing slash.
#[must_use]
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Stable app id used by the usage table.
#[must_use]
pub fn app_item_id(key: &str) -> String {
    format!("app:{key}")
}

/// Opens or creates the redb database.
pub fn open(path: &Path) -> Result<Database> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("creating the index directory")?;
    }

    let mut builder = Database::builder();
    builder.set_cache_size(CACHE_SIZE_BYTES);
    builder.create(path).context("opening the redb index")
}

/// Creates the tables and clears entries if the schema version changed.
pub fn ensure_schema(db: &Database) -> Result<()> {
    let current = get_meta(db, "schema_version")?.and_then(|value| value.parse::<u64>().ok());

    if current == Some(SCHEMA_VERSION) {
        return Ok(());
    }

    let write = db.begin_write()?;
    // Entry records are derived data; drop and rebuild them. Usage survives a
    // schema bump because UsageStats has its own versioned encoding.
    let _ = write.delete_table(ENTRIES);
    {
        let mut meta = write.open_table(META)?;
        meta.insert("schema_version", SCHEMA_VERSION.to_string().as_bytes())?;
        meta.insert("index_complete", b"0".as_slice())?;
    }
    write.commit()?;

    Ok(())
}

pub fn get_meta(db: &Database, key: &str) -> Result<Option<String>> {
    let read = db.begin_read()?;
    let table = match read.open_table(META) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };

    let value = table
        .get(key)?
        .map(|value| String::from_utf8_lossy(value.value()).into_owned());

    Ok(value)
}

#[allow(dead_code)] // migrations and tests can set metadata directly
pub fn set_meta(db: &Database, key: &str, value: &str) -> Result<()> {
    let write = db.begin_write()?;
    {
        let mut table = write.open_table(META)?;
        table.insert(key, value.as_bytes())?;
    }
    write.commit()?;
    Ok(())
}

/// Loads every file entry. A missing table is an empty index.
pub fn load_entries(db: &Database) -> Result<Vec<EntryMeta>> {
    let read = db.begin_read()?;
    let table = match read.open_table(ENTRIES) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };

    let mut entries = Vec::with_capacity(table.len()? as usize);
    for row in table.iter()? {
        let (_, value) = row?;
        let entry: EntryMeta = bincode::deserialize(value.value())?;
        entries.push(entry);
    }

    Ok(entries)
}

pub fn load_usage(db: &Database) -> Result<HashMap<String, UsageStats>> {
    let read = db.begin_read()?;
    let table = match read.open_table(USAGE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(HashMap::new()),
        Err(error) => return Err(error.into()),
    };

    let mut usage = HashMap::with_capacity(table.len()? as usize);
    for row in table.iter()? {
        let (key, value) = row?;
        let stats: UsageStats = bincode::deserialize(value.value())?;
        usage.insert(key.value().to_owned(), stats);
    }

    Ok(usage)
}

/// Writes a batch of usage rows in one transaction.
pub fn store_usage(db: &Database, rows: &[(String, UsageStats)]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }

    let write = db.begin_write()?;
    {
        let mut table = write.open_table(USAGE)?;
        for (item_id, stats) in rows {
            let bytes = bincode::serialize(stats)?;
            table.insert(item_id.as_str(), bytes.as_slice())?;
        }
    }
    write.commit()?;
    Ok(())
}

/// Removes usage rows in one transaction.
pub fn remove_usage(db: &Database, item_ids: &[String]) -> Result<()> {
    if item_ids.is_empty() {
        return Ok(());
    }

    let write = db.begin_write()?;
    {
        let mut table = write.open_table(USAGE)?;
        for item_id in item_ids {
            let _ = table.remove(item_id.as_str());
        }
    }
    write.commit()?;
    Ok(())
}

/// Removes a path and all descendants in one transaction.
pub fn remove_path(db: &Database, root: &str) -> Result<Vec<String>> {
    let prefix = format!("{root}\\");
    let write = db.begin_write()?;
    let mut removed = Vec::new();
    {
        let mut table = write.open_table(ENTRIES)?;
        let upper = format!("{root}\u{10FFFF}");
        let keys: Vec<String> = {
            table
                .range::<&str>(root..upper.as_str())?
                .filter_map(|row| row.ok().map(|(key, _)| key.value().to_owned()))
                .filter(|key| key == root || key.starts_with(&prefix))
                .collect()
        };

        for key in keys {
            if table.remove(key.as_str())?.is_some() {
                removed.push(key);
            }
        }
    }
    write.commit()?;
    Ok(removed)
}

/// Atomically replaces the whole index and its metadata.
///
/// Usage rows are untouched so launches survive a rebuild for paths that still
/// exist. Nothing is visible to readers until the write transaction commits.
pub fn replace_entries(
    db: &Database,
    entries: &[EntryMeta],
    roots: &[PathBuf],
    fingerprint: &str,
    now: i64,
) -> Result<()> {
    let write = db.begin_write()?;
    {
        let _ = write.delete_table(ENTRIES);
        let mut table = write.open_table(ENTRIES)?;

        for entry in entries {
            let bytes = bincode::serialize(entry)?;
            table.insert(&*entry.item_id, bytes.as_slice())?;
        }

        let mut meta = write.open_table(META)?;
        meta.insert("index_complete", b"1".as_slice())?;
        meta.insert("fingerprint", fingerprint.as_bytes())?;
        meta.insert("last_full_scan", now.to_string().as_bytes())?;

        let mut stored_roots = String::new();
        for root in roots {
            stored_roots.push_str(&root.to_string_lossy());
            stored_roots.push('\n');
        }
        meta.insert("roots", stored_roots.as_bytes())?;
    }
    Ok(write.commit()?)
}

/// Inserts entries in one transaction.
pub fn insert_entries(db: &Database, entries: &[EntryMeta]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    let write = db.begin_write()?;
    {
        let mut table = write.open_table(ENTRIES)?;
        for entry in entries {
            let bytes = bincode::serialize(entry)?;
            table.insert(&*entry.item_id, bytes.as_slice())?;
        }
    }
    write.commit()?;
    Ok(())
}

/// Reads roots stored in the meta table, if present.
#[allow(dead_code)]
pub fn load_roots(db: &Database) -> Result<Vec<PathBuf>> {
    let Some(bytes) = get_meta(db, "roots")? else {
        return Ok(Vec::new());
    };

    // Roots are stored as a newline list so the CLI can inspect them without
    // bincode. Paths cannot contain a newline on Windows.
    Ok(bytes.lines().map(PathBuf::from).collect())
}

#[allow(dead_code)] // replace_entries stores roots in its transaction
pub fn store_roots(db: &Database, roots: &[PathBuf]) -> Result<()> {
    let mut value = String::new();
    for root in roots {
        value.push_str(&root.to_string_lossy());
        value.push('\n');
    }
    set_meta(db, "roots", &value)
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (tempfile::TempDir, Database) {
        let directory = tempfile::tempdir().unwrap();
        let db = open(&directory.path().join("index.redb")).unwrap();
        ensure_schema(&db).unwrap();
        (directory, db)
    }

    fn entry(name: &str) -> EntryMeta {
        let path = PathBuf::from(format!("C:\\work\\{name}"));
        EntryMeta {
            item_id: item_id(&path_key(&path)).into(),
            display: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            path_key: path_key(&path),
            is_dir: false,
            mtime: 1,
            size: 2,
            indexed_at: 3,
        }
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
