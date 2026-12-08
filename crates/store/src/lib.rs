//! Tantivy-backed entry, usage, and metadata storage.
//!
//! Everything lives in one Tantivy index. Entry, usage, and metadata records
//! are documents distinguished by `doc_type`, carrying a bincode payload plus
//! the indexed key fields used for upserts and removals. The database path is
//! treated as a base name: `index` maps to the `index.tantivy` directory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tantivy::collector::DocSetCollector;
use tantivy::directory::MmapDirectory;
use tantivy::query::{Query, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, STORED, STRING, Schema, Value};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term, doc};

use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::{file_item_id as item_id, path_key};

pub const SCHEMA_VERSION: u64 = 2;
/// Writer memory budget, matching the previous storage layer's cache cap.
const WRITER_MEMORY_BYTES: usize = 32 * 1024 * 1024;

const ENTRY: &str = "entry";
const USAGE: &str = "usage";
const META: &str = "meta";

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

#[derive(Debug, Clone, Copy)]
struct Fields {
    doc_type: Field,
    entry_id: Field,
    usage_id: Field,
    meta_key: Field,
    payload: Field,
}

fn schema() -> (Schema, Fields) {
    let mut builder = Schema::builder();
    let doc_type = builder.add_text_field("doc_type", STRING);
    let entry_id = builder.add_text_field("entry_id", STRING);
    let usage_id = builder.add_text_field("usage_id", STRING | STORED);
    let meta_key = builder.add_text_field("meta_key", STRING);
    let payload = builder.add_bytes_field("payload", STORED);
    let schema = builder.build();

    (
        schema,
        Fields {
            doc_type,
            entry_id,
            usage_id,
            meta_key,
            payload,
        },
    )
}

/// An open Tantivy index with its single writer.
pub struct Database {
    reader: IndexReader,
    writer: Mutex<IndexWriter>,
    fields: Fields,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The reader and writer have no Debug impls; the fields identify it.
        formatter.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    fn writer(&self) -> Result<MutexGuard<'_, IndexWriter>> {
        self.writer
            .lock()
            .map_err(|_| anyhow::anyhow!("the index writer lock was poisoned"))
    }

    fn commit(&self, writer: &mut IndexWriter) -> Result<()> {
        writer.commit()?;
        // The reader uses a manual reload policy so reads see this commit
        // immediately instead of after Tantivy's delay.
        self.reader.reload()?;
        Ok(())
    }

    fn term(field: Field, value: &str) -> Term {
        Term::from_field_text(field, value)
    }

    fn type_query(&self, kind: &str) -> Box<dyn Query> {
        Box::new(TermQuery::new(
            Self::term(self.fields.doc_type, kind),
            IndexRecordOption::Basic,
        ))
    }

    fn documents(&self, query: Box<dyn Query>) -> Result<Vec<TantivyDocument>> {
        let searcher = self.reader.searcher();
        let addresses = searcher.search(&query, &DocSetCollector)?;
        let mut documents = Vec::with_capacity(addresses.len());

        for address in addresses {
            documents.push(searcher.doc(address)?);
        }

        Ok(documents)
    }

    fn payload<'a>(&self, document: &'a TantivyDocument) -> Option<&'a [u8]> {
        document
            .get_first(self.fields.payload)
            .and_then(|value| value.as_bytes())
    }

    fn add_meta(&self, writer: &IndexWriter, key: &str, value: &str) -> Result<()> {
        writer.delete_term(Self::term(self.fields.meta_key, key));
        writer.add_document(doc!(
            self.fields.doc_type => META,
            self.fields.meta_key => key.to_owned(),
            self.fields.payload => value.as_bytes().to_vec(),
        ))?;
        Ok(())
    }
}

/// Opens or creates the Tantivy index derived from `path`.
pub fn open(path: &Path) -> Result<Database> {
    let directory = path.with_extension("tantivy");
    std::fs::create_dir_all(&directory).context("creating the index directory")?;

    let (schema, fields) = schema();
    let mmap = MmapDirectory::open(&directory).context("opening the index directory")?;
    let index = Index::open_or_create(mmap, schema).context("opening the Tantivy index")?;
    let writer = index
        .writer(WRITER_MEMORY_BYTES)
        .context("creating the index writer")?;
    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .context("creating the index reader")?;

    Ok(Database {
        reader,
        writer: Mutex::new(writer),
        fields,
    })
}

/// Initializes the schema version and clears entries if it changed.
pub fn ensure_schema(db: &Database) -> Result<()> {
    let current = get_meta(db, "schema_version")?.and_then(|value| value.parse::<u64>().ok());

    if current == Some(SCHEMA_VERSION) {
        return Ok(());
    }

    let mut writer = db.writer()?;
    // Entry records are derived data; drop and rebuild them. Usage survives a
    // schema bump because UsageStats has its own versioned encoding.
    writer.delete_query(db.type_query(ENTRY))?;
    db.add_meta(&writer, "schema_version", &SCHEMA_VERSION.to_string())?;
    db.add_meta(&writer, "index_complete", "0")?;
    db.commit(&mut writer)?;

    Ok(())
}

pub fn get_meta(db: &Database, key: &str) -> Result<Option<String>> {
    let query = TermQuery::new(
        Database::term(db.fields.meta_key, key),
        IndexRecordOption::Basic,
    );
    let documents = db.documents(Box::new(query))?;

    Ok(documents
        .first()
        .and_then(|document| db.payload(document))
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned()))
}

#[cfg(test)] // used by the test helpers below
pub fn set_meta(db: &Database, key: &str, value: &str) -> Result<()> {
    let mut writer = db.writer()?;
    db.add_meta(&writer, key, value)?;
    db.commit(&mut writer)?;
    Ok(())
}

/// Loads every file entry.
pub fn load_entries(db: &Database) -> Result<Vec<EntryMeta>> {
    let documents = db.documents(db.type_query(ENTRY))?;
    let mut entries = Vec::with_capacity(documents.len());

    for document in documents {
        if let Some(bytes) = db.payload(&document) {
            entries.push(bincode::deserialize(bytes)?);
        }
    }

    Ok(entries)
}

pub fn load_usage(db: &Database) -> Result<HashMap<String, UsageStats>> {
    let documents = db.documents(db.type_query(USAGE))?;
    let mut usage = HashMap::with_capacity(documents.len());

    for document in documents {
        let Some(bytes) = db.payload(&document) else {
            continue;
        };
        let Some(key) = document
            .get_first(db.fields.usage_id)
            .and_then(|value| value.as_str())
        else {
            continue;
        };

        usage.insert(key.to_owned(), bincode::deserialize(bytes)?);
    }

    Ok(usage)
}

/// Writes a batch of usage rows in one commit.
pub fn store_usage(db: &Database, rows: &[(String, UsageStats)]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }

    let mut writer = db.writer()?;

    for (item_id, stats) in rows {
        writer.delete_term(Database::term(db.fields.usage_id, item_id));
        writer.add_document(doc!(
            db.fields.doc_type => USAGE,
            db.fields.usage_id => item_id.clone(),
            db.fields.payload => bincode::serialize(stats)?,
        ))?;
    }

    db.commit(&mut writer)
}

/// Removes every usage row in one commit.
pub fn clear_usage(db: &Database) -> Result<()> {
    let mut writer = db.writer()?;
    writer.delete_query(db.type_query(USAGE))?;
    db.commit(&mut writer)
}

/// Removes usage rows in one commit.
pub fn remove_usage(db: &Database, item_ids: &[String]) -> Result<()> {
    if item_ids.is_empty() {
        return Ok(());
    }

    let mut writer = db.writer()?;

    for item_id in item_ids {
        writer.delete_term(Database::term(db.fields.usage_id, item_id));
    }

    db.commit(&mut writer)
}

/// Removes several paths and all their descendants in one scan and commit.
pub fn remove_paths(db: &Database, roots: &[String]) -> Result<Vec<String>> {
    if roots.is_empty() {
        return Ok(Vec::new());
    }

    let prefixes: Vec<String> = roots.iter().map(|root| format!("{root}\\")).collect();
    let documents = db.documents(db.type_query(ENTRY))?;
    let mut removed = Vec::new();
    let mut writer = db.writer()?;

    for document in documents {
        let Some(bytes) = db.payload(&document) else {
            continue;
        };
        let entry: EntryMeta = bincode::deserialize(bytes)?;
        let id = entry.item_id.to_string();

        let matched = roots.contains(&id) || prefixes.iter().any(|prefix| id.starts_with(prefix));

        if matched {
            writer.delete_term(Database::term(db.fields.entry_id, &id));
            removed.push(id);
        }
    }

    db.commit(&mut writer)?;

    Ok(removed)
}

/// Removes a path and all descendants in one commit.
pub fn remove_path(db: &Database, root: &str) -> Result<Vec<String>> {
    remove_paths(db, &[root.to_owned()])
}

/// Atomically replaces the whole index and its metadata.
///
/// Usage rows are untouched so launches survive a rebuild for paths that still
/// exist. Nothing is visible to readers until the commit.
pub fn replace_entries(
    db: &Database,
    entries: &[EntryMeta],
    roots: &[PathBuf],
    fingerprint: &str,
    now: i64,
) -> Result<()> {
    let mut writer = db.writer()?;
    writer.delete_query(db.type_query(ENTRY))?;

    for entry in entries {
        writer.add_document(doc!(
            db.fields.doc_type => ENTRY,
            db.fields.entry_id => entry.item_id.to_string(),
            db.fields.payload => bincode::serialize(entry)?,
        ))?;
    }

    db.add_meta(&writer, "index_complete", "1")?;
    db.add_meta(&writer, "fingerprint", fingerprint)?;
    db.add_meta(&writer, "last_full_scan", &now.to_string())?;

    let mut stored_roots = String::new();
    for root in roots {
        stored_roots.push_str(&root.to_string_lossy());
        stored_roots.push('\n');
    }
    db.add_meta(&writer, "roots", &stored_roots)?;

    db.commit(&mut writer)
}

/// Inserts entries in one commit.
pub fn insert_entries(db: &Database, entries: &[EntryMeta]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    let mut writer = db.writer()?;

    for entry in entries {
        writer.delete_term(Database::term(db.fields.entry_id, &entry.item_id));
        writer.add_document(doc!(
            db.fields.doc_type => ENTRY,
            db.fields.entry_id => entry.item_id.to_string(),
            db.fields.payload => bincode::serialize(entry)?,
        ))?;
    }

    db.commit(&mut writer)
}

/// Reads roots stored in the metadata documents, if present.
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
