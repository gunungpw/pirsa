//! Background index writer, watcher, and the handle used by the UI.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{Context, Result};
use pirsa_store::Database;
use tokio::sync::{mpsc, oneshot};

use pirsa_config::search_scope::{IndexPhase, IndexStatus};
use pirsa_config::{CompiledScope, SearchScope};
use pirsa_core::FileEntry;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::{file_item_id as item_id, path_key};

use pirsa_fs::{walker, watcher};

use crate::search::Snapshot;
use pirsa_store as store;
use pirsa_store::EntryMeta;

/// Everything the indexer needs for one scope.
#[derive(Debug, Clone)]
pub struct IndexConfig {
    pub roots: Vec<PathBuf>,
    pub compiled: Arc<CompiledScope>,
    pub fingerprint: u64,
    pub frecency: FrecencyConfig,
}

impl IndexConfig {
    /// Builds the configuration from the user's file-search scope.
    #[must_use]
    pub fn from_scope(scope: &SearchScope) -> Self {
        Self {
            roots: scope.roots(),
            compiled: Arc::new(CompiledScope::new(scope)),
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

/// Usage rows are journaled in coalesced batches: flush at this many
/// pending rows, before usage-mutating commands, on shutdown, or after
/// the idle window below. One flush is one journal append + sync.
const USAGE_FLUSH_BATCH: usize = 64;
const USAGE_FLUSH_WINDOW_MS: u64 = 250;

/// A search that has been received but not yet dispatched to the worker.
struct PendingSearch {
    term: String,
    limit: usize,
    cancel: Arc<AtomicBool>,
    reply: oneshot::Sender<Vec<FileEntry>>,
}

/// Latest-only mailbox drain: while newer commands are already queued,
/// supersede the pending search (replying empty immediately) and keep
/// only the newest. Non-search commands are deferred in arrival order.
/// Adds no latency when the queue is empty.
fn drain_latest_search(
    rx: &mut mpsc::UnboundedReceiver<Command>,
    first: PendingSearch,
    deferred: &mut VecDeque<Command>,
) -> PendingSearch {
    let mut latest = first;
    while let Ok(command) = rx.try_recv() {
        match command {
            Command::Search {
                term,
                limit,
                cancel,
                reply,
            } => {
                let _ = latest.reply.send(Vec::new());
                latest = PendingSearch {
                    term,
                    limit,
                    cancel,
                    reply,
                };
            }
            other => deferred.push_back(other),
        }
    }
    latest
}

fn flush_usage(db: &Database, pending: &mut Vec<(String, UsageStats)>) {
    if pending.is_empty() {
        return;
    }
    let rows = std::mem::take(pending);
    if let Err(error) = store::store_usage(db, &rows) {
        pirsa_config::util::log(format!("could not save launch usage: {error:#}"));
    }
}

/// Cheap handle used by UI tasks. The database lives on a worker thread.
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
        self.search_with_token(term, limit, Arc::new(AtomicBool::new(false)))
            .await
    }

    /// Like [`Self::search`], but with a caller-owned cancellation token.
    /// The caller can cancel work before it is even dispatched (e.g. while
    /// debouncing keystrokes), not just after dispatch.
    pub async fn search_with_token(
        &self,
        term: String,
        limit: usize,
        cancel: Arc<AtomicBool>,
    ) -> Vec<FileEntry> {
        {
            let mut state = pirsa_config::util::lock_recover(&self.search);

            if let Some(previous) = state.active.take()
                && !Arc::ptr_eq(&previous, &cancel)
            {
                previous.store(true, Ordering::Relaxed);
            }

            state.active = Some(Arc::clone(&cancel));
        }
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
    /// new ranking without waiting for the index.
    pub fn record_launch(&self, item_id: String) {
        let now = store::now_secs();
        let stats = {
            let mut usage = pirsa_config::util::write_recover(&self.usage);
            let entry = usage.entry(item_id.clone()).or_default();
            frecency::record(entry, now);
            *entry
        };

        let _ = self.tx.send(Command::Usage(vec![(item_id, stats)]));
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

    /// Clears launch history in memory and deletes it from the index.
    pub fn reset_usage(&self) {
        pirsa_config::util::write_recover(&self.usage).clear();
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
            let mut status = pirsa_config::util::write_recover(&self.status);
            status.phase = IndexPhase::Building;
        }
        let _ = self.tx.send(Command::Rebuild);
    }

    #[must_use]
    pub fn status(&self) -> IndexStatus {
        *pirsa_config::util::read_recover(&self.status)
    }
}

/// Starts the index worker. Returns immediately.
#[must_use]
pub fn start(db_path: PathBuf, config: IndexConfig) -> IndexHandle {
    let status = Arc::new(RwLock::new(IndexStatus {
        phase: IndexPhase::Building,
        ..IndexStatus::default()
    }));
    // The worker seeds usage once it has opened the store. Opening it here
    // would deserialize the whole entries snapshot on the UI thread just to
    // read usage, and then immediately throw it away.
    let usage = Arc::new(RwLock::new(HashMap::new()));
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
                    pirsa_config::util::log(format!("could not start the index runtime: {error}"));
                    mark_idle(&worker_status);
                    return;
                }
            };

            runtime.block_on(run(db_path, config, rx, tx, worker_status, usage));
        });

    if let Err(error) = spawn {
        pirsa_config::util::log(format!("could not start the index thread: {error}"));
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
    let db = match store::open(&db_path) {
        Ok(db) => Arc::new(db),
        Err(error) => {
            pirsa_config::util::log(format!("could not open the file index: {error:#}"));
            mark_idle(&status);
            return;
        }
    };

    if let Err(error) = store::ensure_schema(&db) {
        pirsa_config::util::log(format!("could not migrate the file index: {error:#}"));
        mark_idle(&status);
        return;
    }

    let loaded_usage = match store::load_usage(&db) {
        Ok(usage) => usage,
        Err(error) => {
            pirsa_config::util::log(format!("could not load file usage: {error:#}"));
            HashMap::new()
        }
    };

    {
        let mut map = pirsa_config::util::write_recover(&usage);
        for (item_id, stats) in loaded_usage {
            map.entry(item_id).or_insert(stats);
        }
    }

    let (entries, entries_loaded) = match store::load_entries(&db) {
        Ok(entries) => (entries, true),
        Err(error) => {
            pirsa_config::util::log(format!("could not load the file index: {error:#}"));
            (Vec::new(), false)
        }
    };
    let snapshot = Arc::new(RwLock::new(Snapshot::new(entries)));
    // SeqCst swaps guard scan exclusivity (spawn_scan); Relaxed loads
    // only decide queue-vs-apply, where a stale read merely queues paths
    // for the next apply pass.
    let scanning = Arc::new(AtomicBool::new(false));
    let pending_paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    let complete = match store::get_meta(&db, store::META_INDEX_COMPLETE) {
        Ok(value) => value.as_deref() == Some("1"),
        Err(error) => {
            pirsa_config::util::log(format!("could not read index completeness: {error:#}"));
            false
        }
    };
    let fingerprint = match store::get_meta(&db, store::META_FINGERPRINT) {
        Ok(value) => value,
        Err(error) => {
            pirsa_config::util::log(format!("could not read index fingerprint: {error:#}"));
            None
        }
    };
    let expected = config.fingerprint.to_string();
    let current = fingerprint.as_deref() == Some(expected.as_str());

    if complete && current && entries_loaded {
        let count = pirsa_config::util::read_recover(&snapshot).len();
        let mut state = pirsa_config::util::write_recover(&status);
        state.phase = IndexPhase::Ready;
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
    let watcher = match watcher::start(&config.roots, Arc::clone(&config.compiled), watch_tx) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            pirsa_config::util::log(format!("could not start the file watcher: {error}"));
            None
        }
    };
    spawn_debounce(watch_rx, command_tx.clone());

    // Commands deferred behind a coalesced search, in arrival order.
    let mut deferred: VecDeque<Command> = VecDeque::new();
    // Launch-usage rows waiting for the next coalesced journal flush.
    // The in-memory usage map is updated at record time, so ranking never
    // waits for this; only durability is batched.
    let mut pending_usage: Vec<(String, UsageStats)> = Vec::new();

    'command_loop: loop {
        let command = if let Some(command) = deferred.pop_front() {
            command
        } else if pending_usage.is_empty() {
            match rx.recv().await {
                Some(command) => command,
                None => break 'command_loop,
            }
        } else {
            tokio::select! {
                maybe = rx.recv() => match maybe {
                    Some(command) => command,
                    None => break 'command_loop,
                },
                () = tokio::time::sleep(std::time::Duration::from_millis(
                    USAGE_FLUSH_WINDOW_MS,
                )) => {
                    flush_usage(&db, &mut pending_usage);
                    continue 'command_loop;
                }
            }
        };

        match command {
            Command::Search {
                term,
                limit,
                cancel,
                reply,
            } => {
                // Latest-only mailbox: if newer commands are already queued,
                // supersede this search and dispatch only the newest.
                let latest = drain_latest_search(
                    &mut rx,
                    PendingSearch {
                        term,
                        limit,
                        cancel,
                        reply,
                    },
                    &mut deferred,
                );
                let PendingSearch {
                    term,
                    limit,
                    cancel,
                    reply,
                } = latest;

                let snapshot = snapshot.clone();
                let usage = usage.clone();
                let frecency = config.frecency;
                let now = store::now_secs();

                if cancel.load(Ordering::Relaxed) {
                    let _ = reply.send(Vec::new());
                    continue;
                }

                tokio::spawn(async move {
                    let hits = tokio::task::spawn_blocking(move || {
                        // A queued search superseded while waiting for the
                        // blocking pool should not touch the locks at all.
                        if cancel.load(Ordering::Relaxed) {
                            return Vec::new();
                        }
                        let snapshot = pirsa_config::util::read_recover(&snapshot);
                        let usage = pirsa_config::util::read_recover(&usage);
                        snapshot
                            .search_with_cancel(&term, limit, &usage, &frecency, now, Some(&cancel))
                            .unwrap_or_default()
                    })
                    .await
                    .unwrap_or_else(|error| {
                        pirsa_config::util::log(format!("file search task failed: {error}"));
                        Vec::new()
                    });

                    let _ = reply.send(hits);
                });
            }
            Command::Usage(rows) => {
                pending_usage.extend(rows);
                if pending_usage.len() >= USAGE_FLUSH_BATCH {
                    flush_usage(&db, &mut pending_usage);
                }
            }
            Command::ResolveLabels { item_ids, reply } => {
                let snapshot = snapshot.clone();

                tokio::spawn(async move {
                    let labels = tokio::task::spawn_blocking(move || {
                        let snapshot = pirsa_config::util::read_recover(&snapshot);
                        let mut labels = HashMap::new();

                        for item_id in item_ids {
                            if let Some(display) = snapshot.display_for(&item_id) {
                                labels.insert(item_id, display.to_owned());
                            }
                        }

                        labels
                    })
                    .await
                    .unwrap_or_else(|error| {
                        pirsa_config::util::log(format!("label lookup task failed: {error}"));
                        HashMap::new()
                    });

                    let _ = reply.send(labels);
                });
            }
            Command::ResetUsage => {
                flush_usage(&db, &mut pending_usage);
                if let Err(error) = clear_usage(&db) {
                    pirsa_config::util::log(format!("could not clear launch history: {error:#}"));
                }
            }
            Command::Rebuild => {
                flush_usage(&db, &mut pending_usage);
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
                flush_usage(&db, &mut pending_usage);
                if scanning.load(Ordering::Relaxed) {
                    pirsa_config::util::lock_recover(&pending_paths).extend(paths);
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
            Command::Shutdown => {
                flush_usage(&db, &mut pending_usage);
                break 'command_loop;
            }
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
                pirsa_config::util::log(format!("file index scan failed: {error:#}"));
                true
            }
            Err(error) => {
                pirsa_config::util::log(format!("file index scan task failed: {error}"));
                true
            }
        };

        if failed {
            let count = pirsa_config::util::read_recover(&snapshot).len() as u64;
            let mut state = pirsa_config::util::write_recover(&status);
            state.entries = count;
            if state.phase == IndexPhase::Building {
                state.phase = IndexPhase::Failed;
            }
        }

        let pending_paths = std::mem::take(&mut *pirsa_config::util::lock_recover(&pending));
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
    let previous = *pirsa_config::util::read_recover(status);

    if !config.roots.iter().any(|root| root.is_dir()) {
        // A disconnected drive must not wipe a usable index.
        restore_status(snapshot, status, previous.phase);
        return Ok(());
    }

    {
        let mut state = pirsa_config::util::write_recover(status);
        state.phase = IndexPhase::Building;
        state.entries = 0;
    }

    let result = scan_entries(config, db, snapshot, status);

    if result.is_err() {
        restore_status(snapshot, status, previous.phase);
    }

    if result.is_ok() {
        prune_usage(db, snapshot, usage);

        let count = pirsa_config::util::read_recover(snapshot).len() as u64;
        let mut state = pirsa_config::util::write_recover(status);
        state.entries = count;
        state.phase = IndexPhase::Ready;

        pirsa_config::util::log(format!("file index ready: {count} entries"));
    }

    result
}

fn scan_entries(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    status: &RwLock<IndexStatus>,
) -> Result<()> {
    let mut entries: Vec<Arc<EntryMeta>> = Vec::new();
    let mut total = 0_u64;

    walker::walk(&config.roots, &config.compiled, |entry| {
        entries.push(Arc::new(entry));
        total += 1;

        if total.is_multiple_of(4_096) {
            let mut state = pirsa_config::util::write_recover(status);
            state.entries = total;
        }
    });

    store::replace_entries(
        db,
        &entries,
        &config.roots,
        &config.fingerprint.to_string(),
        store::now_secs(),
    )?;

    let next = Snapshot::new(entries);
    *pirsa_config::util::write_recover(snapshot) = next;

    Ok(())
}

fn restore_status(
    snapshot: &RwLock<Snapshot>,
    status: &RwLock<IndexStatus>,
    previous_phase: IndexPhase,
) {
    let count = pirsa_config::util::read_recover(snapshot).len() as u64;
    let mut state = pirsa_config::util::write_recover(status);
    state.entries = count;
    // A previously-ready index keeps serving its old snapshot; anything
    // else means the build failed with nothing usable to show as ready.
    state.phase = match previous_phase {
        IndexPhase::Ready => IndexPhase::Ready,
        _ => IndexPhase::Failed,
    };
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
    let mut inserts: Vec<Arc<EntryMeta>> = Vec::new();
    let mut removes = Vec::new();
    let now = store::now_secs();

    for path in paths {
        if walker::is_excluded_tree(path, &config.compiled) {
            continue;
        }

        match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => {
                let item = item_id(&path_key(path));
                let known = pirsa_config::util::read_recover(snapshot).contains(&item);

                inserts.push(Arc::new(EntryMeta::from_path(path, &metadata, now)));

                if !known {
                    walker::walk_one(path, &config.compiled, &mut |entry| {
                        inserts.push(Arc::new(entry));
                    });
                }
            }
            Ok(metadata) => inserts.push(Arc::new(EntryMeta::from_path(path, &metadata, now))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                removes.push(item_id(&path_key(path)));
            }
            Err(_) => {}
        }
    }

    for batch in inserts.chunks(4_096) {
        if let Err(error) = store::insert_entries(db, batch) {
            pirsa_config::util::log(format!("could not update the file index: {error:#}"));
            continue;
        }

        let mut snapshot = pirsa_config::util::write_recover(snapshot);
        snapshot.insert_batch(batch);
    }

    let removed_items = match store::remove_paths(db, &removes) {
        Ok(ids) => ids,
        Err(error) => {
            pirsa_config::util::log(format!("could not remove paths: {error:#}"));
            Vec::new()
        }
    };

    if !removed_items.is_empty() {
        let mut snapshot = pirsa_config::util::write_recover(snapshot);
        snapshot.remove_batch(&removed_items);
        drop(snapshot);

        if let Err(error) = store::remove_usage(db, &removed_items) {
            pirsa_config::util::log(format!(
                "could not remove usage for deleted paths: {error:#}"
            ));
        }
        let mut usage = pirsa_config::util::write_recover(usage);
        for item in &removed_items {
            usage.remove(item);
        }
    }

    let count = pirsa_config::util::read_recover(snapshot).len() as u64;
    let mut state = pirsa_config::util::write_recover(status);
    state.entries = count;
}

fn prune_usage(
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<String, UsageStats>>,
) {
    let snapshot = pirsa_config::util::read_recover(snapshot);
    let mut usage = pirsa_config::util::write_recover(usage);

    let orphaned: Vec<String> = usage
        .keys()
        .filter(|item| item.starts_with("file:") && !snapshot.contains(item))
        .cloned()
        .collect();

    for item in &orphaned {
        usage.remove(item);
    }
    drop(usage);

    if let Err(error) = store::remove_usage(db, &orphaned) {
        pirsa_config::util::log(format!("could not prune old usage: {error:#}"));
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
    let mut status = pirsa_config::util::write_recover(status);
    status.phase = IndexPhase::Failed;
}

fn set_below_normal_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };

        // SAFETY: GetCurrentThread pseudo-handle + priority constant;
        // no pointers are involved.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Rebuilds the index synchronously. Used by the CLI and integration tests.
pub fn reindex(db_path: PathBuf, config: IndexConfig) -> Result<()> {
    let db = store::open(&db_path)?;
    store::ensure_schema(&db)?;
    let snapshot = RwLock::new(Snapshot::new(Vec::new()));
    let usage = RwLock::new(store::load_usage(&db).unwrap_or_default());
    let status = RwLock::new(IndexStatus::default());

    scan(&config, &db, &snapshot, &usage, &status)?;
    Ok(())
}

/// Opens the database for read-only CLI helpers.
pub fn open_database(db_path: &std::path::Path) -> Result<Database> {
    store::open(db_path).context("opening the file index")
}

pub fn load_usage(db: &Database) -> Result<HashMap<String, UsageStats>> {
    store::load_usage(db)
}

pub fn load_entries(db: &Database) -> Result<Vec<Arc<EntryMeta>>> {
    store::load_entries(db)
}

pub fn clear_usage(db: &Database) -> Result<()> {
    store::clear_usage(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pirsa_config::search_scope::SearchScope;

    #[tokio::test]
    async fn service_scans_searches_and_ranks_launches() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(root.join("reports")).unwrap();
        std::fs::write(root.join("reports").join("annual-report.txt"), b"hello").unwrap();
        std::fs::write(root.join("notes.md"), b"notes").unwrap();

        let scope = SearchScope {
            exclude: Vec::new(),
            skip_dotfiles: false,
            depth: 8,
            ..SearchScope::default()
        };
        let config = IndexConfig {
            roots: vec![root],
            compiled: Arc::new(CompiledScope::new(&scope)),
            fingerprint: 1,
            frecency: FrecencyConfig::default(),
        };
        let handle = start(directory.path().join("index"), config);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(handle.status().is_ready(), "indexer should become ready");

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
            skip_dotfiles: false,
            depth: 8,
            ..SearchScope::default()
        };
        let config = IndexConfig {
            roots: vec![root.clone()],
            compiled: Arc::new(CompiledScope::new(&scope)),
            fingerprint: 2,
            frecency: FrecencyConfig::default(),
        };
        let handle = start(directory.path().join("index"), config);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(handle.status().is_ready());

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

    #[test]
    fn mailbox_coalesces_queued_searches_to_the_latest() {
        let (tx, mut rx) = mpsc::unbounded_channel::<Command>();
        let mut receivers = Vec::new();
        for term in ["one", "two", "three"] {
            let (reply, receiver) = oneshot::channel();
            receivers.push(receiver);
            tx.send(Command::Search {
                term: term.to_owned(),
                limit: 10,
                cancel: Arc::new(AtomicBool::new(false)),
                reply,
            })
            .unwrap();
        }
        tx.send(Command::Usage(vec![(
            "file:c:\\work\\x.txt".to_owned(),
            UsageStats::default(),
        )]))
        .unwrap();

        let first = match rx.try_recv().unwrap() {
            Command::Search {
                term,
                limit,
                cancel,
                reply,
            } => PendingSearch {
                term,
                limit,
                cancel,
                reply,
            },
            _ => panic!("expected a search command"),
        };
        let mut deferred = VecDeque::new();
        let latest = drain_latest_search(&mut rx, first, &mut deferred);

        assert_eq!(latest.term, "three");
        // Superseded searches are answered immediately with no hits; the
        // newest search's receiver stays open (owned by `latest`).
        for mut receiver in receivers.into_iter().take(2) {
            assert_eq!(receiver.try_recv(), Ok(Vec::new()));
        }
        assert!(matches!(deferred.front(), Some(Command::Usage(_))));
    }

    #[tokio::test]
    async fn coalesced_usage_flushes_on_shutdown() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("notes.md"), b"notes").unwrap();
        let db_path = directory.path().join("index");

        let scope = SearchScope {
            exclude: Vec::new(),
            skip_dotfiles: false,
            depth: 8,
            ..SearchScope::default()
        };
        let config = IndexConfig {
            roots: vec![root],
            compiled: Arc::new(CompiledScope::new(&scope)),
            fingerprint: 3,
            frecency: FrecencyConfig::default(),
        };
        let handle = start(db_path.clone(), config);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(handle.status().is_ready(), "indexer should become ready");

        for index in 0..70 {
            handle.record_launch(format!("file:c:\\bench\\{index}.txt"));
        }
        handle.record_launch("file:c:\\bench\\final.txt".to_owned());
        handle.shutdown();

        // The worker owns the store lock until its thread exits; reopen
        // once it has released it and verify every coalesced row landed.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        let db = loop {
            if let Ok(db) = store::open(&db_path) {
                break db;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "store never reopened"
            );
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        };
        let usage = store::load_usage(&db).unwrap();
        assert_eq!(usage.len(), 71);
        assert!(usage.contains_key("file:c:\\bench\\final.txt"));
    }
}
