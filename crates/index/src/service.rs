//! Background redb writer, watcher, and the handle used by the UI.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{Context, Result};
use redb::Database;
use tokio::sync::{mpsc, oneshot};

use pirsa_core::FileEntry;
use pirsa_core::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_core::search_scope::{IndexStatus, SearchScope};

use crate::schema::{self, EntryMeta};
use crate::search::Snapshot;
use crate::walker;
use crate::watcher;

/// Everything the indexer needs for one scope.
#[derive(Debug, Clone)]
pub struct IndexConfig {
    pub roots: Vec<PathBuf>,
    pub scope: SearchScope,
    pub fingerprint: u64,
    pub frecency: FrecencyConfig,
}

impl IndexConfig {
    /// Builds the configuration from the user's file-search scope.
    #[must_use]
    pub fn from_scope(
        scope: &SearchScope,
        profile: &std::path::Path,
        drives: &[pirsa_core::DriveInfo],
    ) -> Self {
        Self {
            roots: scope.roots(profile, drives),
            scope: scope.clone(),
            fingerprint: scope.fingerprint(),
            frecency: FrecencyConfig::from_scope(scope),
        }
    }
}

enum Command {
    Search {
        term: String,
        limit: usize,
        cancel: Arc<AtomicBool>,
        reply: oneshot::Sender<Vec<FileEntry>>,
    },
    Usage(Vec<(String, UsageStats)>),
    ImportUsage(Vec<(String, UsageStats)>),
    ResolveLabels {
        item_ids: Vec<String>,
        reply: oneshot::Sender<HashMap<String, String>>,
    },
    ResetUsage,
    Rebuild,
    ApplyPaths(Vec<PathBuf>),
    Shutdown,
}

#[derive(Default, Debug)]
struct SearchState {
    active: Option<Arc<AtomicBool>>,
}

/// Cheap handle used by iced tasks. The database lives on a worker thread.
#[derive(Clone, Debug)]
pub struct IndexHandle {
    tx: mpsc::UnboundedSender<Command>,
    status: Arc<RwLock<IndexStatus>>,
    usage: Arc<RwLock<HashMap<String, UsageStats>>>,
    search: Arc<Mutex<SearchState>>,
}

impl IndexHandle {
    /// Searches the in-memory snapshot on a blocking worker.
    ///
    /// A newer search cancels the previous one, so stale keystrokes do not
    /// keep scanning the whole snapshot.
    pub async fn search(&self, term: String, limit: usize) -> Vec<FileEntry> {
        let cancel = {
            let mut state = self
                .search
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            if let Some(previous) = state.active.take() {
                previous.store(true, Ordering::Relaxed);
            }

            let cancel = Arc::new(AtomicBool::new(false));
            state.active = Some(Arc::clone(&cancel));
            cancel
        };
        let (reply, receiver) = oneshot::channel();

        if self
            .tx
            .send(Command::Search {
                term,
                limit,
                cancel,
                reply,
            })
            .is_err()
        {
            return Vec::new();
        }

        receiver.await.unwrap_or_default()
    }

    /// Records one successful launch and queues the persistent update.
    ///
    /// The in-memory map is updated immediately, so the next search sees the
    /// new ranking without waiting for redb.
    pub fn record_launch(&self, item_id: String) {
        let now = schema::now_secs();
        let stats = {
            let mut usage = self
                .usage
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = usage.entry(item_id.clone()).or_default();
            frecency::record(entry, now);
            *entry
        };

        let _ = self.tx.send(Command::Usage(vec![(item_id, stats)]));
    }

    /// Imports usage rows from the old usage.txt file.
    pub fn import_usage(&self, rows: Vec<(String, UsageStats)>) {
        if rows.is_empty() {
            return;
        }

        {
            let mut usage = self
                .usage
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (item_id, stats) in &rows {
                usage.insert(item_id.clone(), *stats);
            }
        }

        let _ = self.tx.send(Command::ImportUsage(rows));
    }

    /// Resolves indexed file ids to their original display paths.
    pub async fn resolve_labels(&self, item_ids: Vec<String>) -> HashMap<String, String> {
        let (reply, receiver) = oneshot::channel();

        if self
            .tx
            .send(Command::ResolveLabels { item_ids, reply })
            .is_err()
        {
            return HashMap::new();
        }

        receiver.await.unwrap_or_default()
    }

    /// Clears launch history in memory and deletes it from redb.
    pub fn reset_usage(&self) {
        self.usage
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        let _ = self.tx.send(Command::ResetUsage);
    }

    /// Shared usage map used by the app-search ranking.
    #[must_use]
    pub fn usage_map(&self) -> Arc<RwLock<HashMap<String, UsageStats>>> {
        self.usage.clone()
    }

    /// Stops the worker. Used by tests and orderly shutdowns.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Command::Shutdown);
    }

    pub fn rebuild(&self) {
        {
            let mut status = self
                .status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.building = true;
            status.ready = false;
        }
        let _ = self.tx.send(Command::Rebuild);
    }

    #[must_use]
    pub fn status(&self) -> IndexStatus {
        *self
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Starts the index worker. Returns immediately.
#[must_use]
pub fn start(db_path: PathBuf, config: IndexConfig) -> IndexHandle {
    let status = Arc::new(RwLock::new(IndexStatus {
        building: true,
        ..IndexStatus::default()
    }));
    // Seed usage synchronously so the first app search already sees history.
    let initial_usage = schema::open(&db_path)
        .ok()
        .and_then(|db| schema::load_usage(&db).ok())
        .unwrap_or_default();
    let usage = Arc::new(RwLock::new(initial_usage));
    let search = Arc::new(Mutex::new(SearchState::default()));
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = IndexHandle {
        tx: tx.clone(),
        status: status.clone(),
        usage: usage.clone(),
        search: search.clone(),
    };

    let worker_status = status.clone();
    let spawn = std::thread::Builder::new()
        .name("pirsa-index".to_owned())
        .spawn(move || {
            set_below_normal_priority();

            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    pirsa_core::util::log(format!("could not start the index runtime: {error}"));
                    mark_idle(&worker_status);
                    return;
                }
            };

            runtime.block_on(run(db_path, config, rx, tx, worker_status, usage));
        });

    if let Err(error) = spawn {
        pirsa_core::util::log(format!("could not start the index thread: {error}"));
        mark_idle(&status);
    }

    handle
}

async fn run(
    db_path: PathBuf,
    config: IndexConfig,
    mut rx: mpsc::UnboundedReceiver<Command>,
    command_tx: mpsc::UnboundedSender<Command>,
    status: Arc<RwLock<IndexStatus>>,
    usage: Arc<RwLock<HashMap<String, UsageStats>>>,
) {
    let db = match schema::open(&db_path) {
        Ok(db) => Arc::new(db),
        Err(error) => {
            pirsa_core::util::log(format!("could not open the file index: {error:#}"));
            mark_idle(&status);
            return;
        }
    };

    if let Err(error) = schema::ensure_schema(&db) {
        pirsa_core::util::log(format!("could not migrate the file index: {error:#}"));
        mark_idle(&status);
        return;
    }

    let loaded_usage = match schema::load_usage(&db) {
        Ok(usage) => usage,
        Err(error) => {
            pirsa_core::util::log(format!("could not load file usage: {error:#}"));
            HashMap::new()
        }
    };

    {
        let mut map = usage
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (item_id, stats) in loaded_usage {
            map.entry(item_id).or_insert(stats);
        }
    }

    let (entries, entries_loaded) = match schema::load_entries(&db) {
        Ok(entries) => (entries, true),
        Err(error) => {
            pirsa_core::util::log(format!("could not load the file index: {error:#}"));
            (Vec::new(), false)
        }
    };
    let snapshot = Arc::new(RwLock::new(Snapshot::new(entries)));
    let scanning = Arc::new(AtomicBool::new(false));
    let pending_paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    let complete = schema::get_meta(&db, "index_complete")
        .ok()
        .flatten()
        .as_deref()
        == Some("1");
    let fingerprint = schema::get_meta(&db, "fingerprint").ok().flatten();
    let expected = config.fingerprint.to_string();
    let current = fingerprint.as_deref() == Some(expected.as_str());

    if complete && current && entries_loaded {
        let count = snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len();
        let mut state = status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.ready = true;
        state.building = false;
        state.entries = count as u64;
    } else {
        spawn_scan(
            config.clone(),
            db.clone(),
            snapshot.clone(),
            usage.clone(),
            status.clone(),
            scanning.clone(),
            pending_paths.clone(),
        );
    }

    let (watch_tx, watch_rx) = mpsc::unbounded_channel();
    let watcher = match watcher::start(&config.roots, config.scope.clone(), watch_tx) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            pirsa_core::util::log(format!("could not start the file watcher: {error}"));
            None
        }
    };
    spawn_debounce(watch_rx, command_tx.clone());

    while let Some(command) = rx.recv().await {
        match command {
            Command::Search {
                term,
                limit,
                cancel,
                reply,
            } => {
                let snapshot = snapshot.clone();
                let usage = usage.clone();
                let frecency = config.frecency;
                let now = schema::now_secs();

                if cancel.load(Ordering::Relaxed) {
                    let _ = reply.send(Vec::new());
                    continue;
                }

                tokio::spawn(async move {
                    let hits = tokio::task::spawn_blocking(move || {
                        let snapshot = snapshot
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let usage = usage
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        snapshot
                            .search_with_cancel(&term, limit, &usage, &frecency, now, Some(&cancel))
                            .unwrap_or_default()
                    })
                    .await
                    .unwrap_or_default();

                    let _ = reply.send(hits);
                });
            }
            Command::Usage(rows) => {
                if let Err(error) = schema::store_usage(&db, &rows) {
                    pirsa_core::util::log(format!("could not save launch usage: {error:#}"));
                }
            }
            Command::ImportUsage(rows) => {
                if let Err(error) = schema::store_usage(&db, &rows) {
                    pirsa_core::util::log(format!("could not import usage: {error:#}"));
                }
            }
            Command::ResolveLabels { item_ids, reply } => {
                let snapshot = snapshot.clone();

                tokio::spawn(async move {
                    let labels = tokio::task::spawn_blocking(move || {
                        let snapshot = snapshot
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let mut labels = HashMap::new();

                        for item_id in item_ids {
                            if let Some(display) = snapshot.display_for(&item_id) {
                                labels.insert(item_id, display.to_owned());
                            }
                        }

                        labels
                    })
                    .await
                    .unwrap_or_default();

                    let _ = reply.send(labels);
                });
            }
            Command::ResetUsage => {
                if let Err(error) = clear_usage(&db) {
                    pirsa_core::util::log(format!("could not clear launch history: {error:#}"));
                }
            }
            Command::Rebuild => {
                spawn_scan(
                    config.clone(),
                    db.clone(),
                    snapshot.clone(),
                    usage.clone(),
                    status.clone(),
                    scanning.clone(),
                    pending_paths.clone(),
                );
            }
            Command::ApplyPaths(paths) => {
                if scanning.load(Ordering::Relaxed) {
                    pending_paths
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .extend(paths);
                } else {
                    spawn_apply(
                        paths,
                        config.clone(),
                        db.clone(),
                        snapshot.clone(),
                        usage.clone(),
                        status.clone(),
                    );
                }
            }
            Command::Shutdown => break,
        }
    }

    drop(watcher);
}

fn spawn_scan(
    config: IndexConfig,
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<String, UsageStats>>>,
    status: Arc<RwLock<IndexStatus>>,
    scanning: Arc<AtomicBool>,
    pending: Arc<Mutex<Vec<PathBuf>>>,
) {
    if scanning.swap(true, Ordering::SeqCst) {
        return;
    }

    tokio::spawn(async move {
        let scan_config = config.clone();
        let scan_db = db.clone();
        let scan_snapshot = snapshot.clone();
        let scan_usage = usage.clone();
        let scan_status = status.clone();

        let result = tokio::task::spawn_blocking(move || {
            scan(
                &scan_config,
                &scan_db,
                &scan_snapshot,
                &scan_usage,
                &scan_status,
            )
        })
        .await;

        scanning.store(false, Ordering::SeqCst);

        let failed = match &result {
            Ok(Ok(())) => false,
            Ok(Err(error)) => {
                pirsa_core::util::log(format!("file index scan failed: {error:#}"));
                true
            }
            Err(error) => {
                pirsa_core::util::log(format!("file index scan task failed: {error}"));
                true
            }
        };

        if failed {
            let count = snapshot
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len() as u64;
            let mut state = status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.entries = count;
            state.building = false;
        }

        let pending_paths = std::mem::take(
            &mut *pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if !pending_paths.is_empty() {
            spawn_apply(pending_paths, config, db, snapshot, usage, status);
        }
    });
}

fn scan(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<String, UsageStats>>,
    status: &RwLock<IndexStatus>,
) -> Result<()> {
    let previous = *status
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if !config.roots.iter().any(|root| root.is_dir()) {
        // A disconnected drive must not wipe a usable index.
        restore_status(snapshot, status, previous.ready);
        return Ok(());
    }

    {
        let mut state = status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.building = true;
        state.ready = false;
        state.entries = 0;
    }

    let result = scan_entries(config, db, snapshot, status);

    if result.is_err() {
        restore_status(snapshot, status, previous.ready);
    }

    if result.is_ok() {
        prune_usage(db, snapshot, usage);

        let count = snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as u64;
        let mut state = status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.entries = count;
        state.building = false;
        state.ready = true;

        pirsa_core::util::log(format!("file index ready: {count} entries"));
    }

    result
}

fn scan_entries(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    status: &RwLock<IndexStatus>,
) -> Result<()> {
    let mut entries = Vec::new();
    let mut total = 0_u64;

    walker::walk(&config.roots, &config.scope, |entry| {
        entries.push(entry);
        total += 1;

        if total.is_multiple_of(4_096) {
            let mut state = status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.entries = total;
        }
    });

    schema::replace_entries(
        db,
        &entries,
        &config.roots,
        &config.fingerprint.to_string(),
        schema::now_secs(),
    )?;

    let next = Snapshot::new(entries);
    *snapshot
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = next;

    Ok(())
}

fn restore_status(snapshot: &RwLock<Snapshot>, status: &RwLock<IndexStatus>, ready: bool) {
    let count = snapshot
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len() as u64;
    let mut state = status
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.entries = count;
    state.building = false;
    state.ready = ready;
}

fn spawn_apply(
    paths: Vec<PathBuf>,
    config: IndexConfig,
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<String, UsageStats>>>,
    status: Arc<RwLock<IndexStatus>>,
) {
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            apply_paths(&paths, &config, &db, &snapshot, &usage, &status);
        })
        .await;
    });
}

fn apply_paths(
    paths: &[PathBuf],
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<String, UsageStats>>,
    status: &RwLock<IndexStatus>,
) {
    let mut inserts = Vec::new();
    let mut removes = Vec::new();

    for path in paths {
        if walker::is_excluded_tree(path, &config.scope) {
            continue;
        }

        match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => {
                let item = schema::item_id(&schema::path_key(path));
                let known = snapshot
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains(&item);

                inserts.push(EntryMeta::from_path(path, &metadata, schema::now_secs()));

                if !known {
                    walker::walk_one(path, &config.scope, &mut |entry| inserts.push(entry));
                }
            }
            Ok(metadata) => inserts.push(EntryMeta::from_path(path, &metadata, schema::now_secs())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                removes.push(schema::item_id(&schema::path_key(path)));
            }
            Err(_) => {}
        }
    }

    for batch in inserts.chunks(4_096) {
        if let Err(error) = schema::insert_entries(db, batch) {
            pirsa_core::util::log(format!("could not update the file index: {error:#}"));
            continue;
        }

        let mut snapshot = snapshot
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for entry in batch {
            snapshot.insert(entry.clone());
        }
    }

    let mut removed_items = Vec::new();
    for item in removes {
        match schema::remove_path(db, &item) {
            Ok(ids) => removed_items.extend(ids),
            Err(error) => {
                pirsa_core::util::log(format!("could not remove a path: {error:#}"));
            }
        }
    }

    if !removed_items.is_empty() {
        let mut snapshot = snapshot
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for item in &removed_items {
            let _ = snapshot.remove(item);
        }
        drop(snapshot);

        let _ = schema::remove_usage(db, &removed_items);
        let mut usage = usage
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for item in &removed_items {
            usage.remove(item);
        }
    }

    let count = snapshot
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len() as u64;
    let mut state = status
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.entries = count;
}

fn prune_usage(
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<String, UsageStats>>,
) {
    let snapshot = snapshot
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut usage = usage
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let orphaned: Vec<String> = usage
        .keys()
        .filter(|item| item.starts_with("file:") && !snapshot.contains(item))
        .cloned()
        .collect();

    for item in &orphaned {
        usage.remove(item);
    }
    drop(usage);

    if let Err(error) = schema::remove_usage(db, &orphaned) {
        pirsa_core::util::log(format!("could not prune old usage: {error:#}"));
    }
}

fn spawn_debounce(
    mut watch_rx: mpsc::UnboundedReceiver<Vec<PathBuf>>,
    command_tx: mpsc::UnboundedSender<Command>,
) {
    tokio::spawn(async move {
        let mut pending: BTreeSet<PathBuf> = BTreeSet::new();

        loop {
            match tokio::time::timeout(std::time::Duration::from_millis(500), watch_rx.recv()).await
            {
                Ok(Some(paths)) => {
                    pending.extend(paths);
                    if pending.len() >= 4_096 {
                        let paths = std::mem::take(&mut pending).into_iter().collect();
                        let _ = command_tx.send(Command::ApplyPaths(paths));
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    if !pending.is_empty() {
                        let paths = std::mem::take(&mut pending).into_iter().collect();
                        let _ = command_tx.send(Command::ApplyPaths(paths));
                    }
                }
            }
        }
    });
}

fn mark_idle(status: &RwLock<IndexStatus>) {
    let mut status = status
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    status.building = false;
}

fn set_below_normal_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };

        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Rebuilds the index synchronously. Used by the CLI and integration tests.
pub fn reindex(db_path: PathBuf, config: IndexConfig) -> Result<()> {
    let db = schema::open(&db_path)?;
    schema::ensure_schema(&db)?;
    let snapshot = RwLock::new(Snapshot::new(Vec::new()));
    let usage = RwLock::new(schema::load_usage(&db).unwrap_or_default());
    let status = RwLock::new(IndexStatus::default());

    scan(&config, &db, &snapshot, &usage, &status)?;
    Ok(())
}

/// Opens the database for read-only CLI helpers.
pub fn open_database(db_path: &std::path::Path) -> Result<Database> {
    schema::open(db_path).context("opening the redb index")
}

pub fn load_usage(db: &Database) -> Result<HashMap<String, UsageStats>> {
    schema::load_usage(db)
}

pub fn load_entries(db: &Database) -> Result<Vec<EntryMeta>> {
    schema::load_entries(db)
}

pub fn clear_usage(db: &Database) -> Result<()> {
    let write = db.begin_write()?;
    let _ = write.delete_table(schema::USAGE);
    write.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pirsa_core::search_scope::SearchScope;

    #[tokio::test]
    async fn service_scans_searches_and_ranks_launches() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(root.join("reports")).unwrap();
        std::fs::write(root.join("reports").join("annual-report.txt"), b"hello").unwrap();
        std::fs::write(root.join("notes.md"), b"notes").unwrap();

        let scope = SearchScope {
            exclude: Vec::new(),
            include_hidden: true,
            depth: 8,
            ..SearchScope::default()
        };
        let config = IndexConfig {
            roots: vec![root],
            scope,
            fingerprint: 1,
            frecency: FrecencyConfig::default(),
        };
        let handle = start(directory.path().join("index.redb"), config);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline && !handle.status().ready {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(handle.status().ready, "indexer should become ready");

        let hits = handle.search("report".to_owned(), 10).await;
        assert!(hits.iter().any(|hit| hit.name() == "annual-report.txt"));
        assert!(
            hits.iter()
                .any(|hit| hit.name() == "reports" && hit.is_dir())
        );

        let annual = hits
            .iter()
            .find(|hit| hit.name() == "annual-report.txt")
            .unwrap();
        let launched = annual.usage_key().to_owned();
        let expected_label = annual.path().to_string_lossy().into_owned();

        let labels = handle.resolve_labels(vec![launched.clone()]).await;
        assert_eq!(labels.get(&launched), Some(&expected_label));

        handle.record_launch(launched);

        let empty = handle.search(String::new(), 10).await;
        assert_eq!(empty[0].name(), "annual-report.txt");

        handle.reset_usage();
        assert!(
            handle
                .usage_map()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "reset_usage should clear the in-memory history immediately"
        );

        handle.shutdown();
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    #[tokio::test]
    async fn watcher_updates_the_live_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(&root).unwrap();

        let scope = SearchScope {
            exclude: Vec::new(),
            include_hidden: true,
            depth: 8,
            ..SearchScope::default()
        };
        let config = IndexConfig {
            roots: vec![root.clone()],
            scope,
            fingerprint: 2,
            frecency: FrecencyConfig::default(),
        };
        let handle = start(directory.path().join("index.redb"), config);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline && !handle.status().ready {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(handle.status().ready);

        let path = root.join("watcher-probe.txt");
        std::fs::write(&path, b"probe").unwrap();

        let mut visible = false;
        for _ in 0..60 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let hits = handle.search("watcher-probe".to_owned(), 10).await;
            if hits.iter().any(|hit| hit.name() == "watcher-probe.txt") {
                visible = true;
                break;
            }
        }
        assert!(visible, "a created file should become searchable");

        std::fs::remove_file(&path).unwrap();
        let mut gone = false;
        for _ in 0..60 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let hits = handle.search("watcher-probe".to_owned(), 10).await;
            if !hits.iter().any(|hit| hit.name() == "watcher-probe.txt") {
                gone = true;
                break;
            }
        }
        assert!(gone, "a removed file should leave the snapshot");

        handle.shutdown();
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
}
