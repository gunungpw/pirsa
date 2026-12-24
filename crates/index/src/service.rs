//! Background index writer, watcher, and the handle used by the UI.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use pirsa_store::Database;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use pirsa_config::search_scope::{IndexPhase, IndexStatus};
use pirsa_config::{CompiledScope, SearchScope};
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;

use pirsa_fs::watcher;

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
        reply: oneshot::Sender<Vec<Arc<EntryMeta>>>,
    },
    Usage(Vec<(ItemId, UsageStats)>),
    ResolveLabels {
        item_ids: Vec<ItemId>,
        reply: oneshot::Sender<HashMap<ItemId, String>>,
    },
    ResetUsage,
    Rebuild,
    UpdateScope(IndexConfig),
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
/// Watcher events are coalesced for this long, measured from the first
/// pending event so a continuous stream cannot postpone the flush forever.
const WATCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);

/// A search that has been received but not yet dispatched to the worker.
struct PendingSearch {
    term: String,
    limit: usize,
    cancel: Arc<AtomicBool>,
    reply: oneshot::Sender<Vec<Arc<EntryMeta>>>,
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

/// Pending launch-usage rows waiting for the next coalesced journal
/// flush. The in-memory usage map is updated at record time, so ranking
/// never waits for this; only durability is batched.
struct UsageFlusher {
    db: Arc<Database>,
    pending: Vec<(ItemId, UsageStats)>,
    failures: u32,
}

impl UsageFlusher {
    fn new(db: Arc<Database>) -> Self {
        Self {
            db,
            pending: Vec::new(),
            failures: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    fn extend(&mut self, rows: Vec<(ItemId, UsageStats)>) {
        self.pending.extend(rows);
    }

    fn len(&self) -> usize {
        self.pending.len()
    }

    /// Drops every pending row without writing (usage reset path).
    fn discard(&mut self) {
        self.pending.clear();
        self.failures = 0;
    }

    /// Flushes pending rows. A failed flush requeues its rows for the
    /// next trigger instead of dropping history on the floor; after three
    /// consecutive failures the batch is dropped with a log line so a
    /// broken store cannot spin the flush timer forever. `failures`
    /// resets on success.
    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let rows = std::mem::take(&mut self.pending);
        match store::store_usage(&self.db, &rows) {
            Ok(()) => self.failures = 0,
            Err(error) => {
                self.failures += 1;
                if self.failures >= 3 {
                    pirsa_config::util::log(format!(
                        "could not save launch usage after {} attempts, dropping {} rows: {error:#}",
                        self.failures,
                        rows.len()
                    ));
                    self.failures = 0;
                } else {
                    pirsa_config::util::log(format!(
                        "could not save launch usage (attempt {}), will retry: {error:#}",
                        self.failures
                    ));
                    self.pending.extend(rows);
                }
            }
        }
    }
}

/// Thread-safe status cell that also notifies watchers whenever the index
/// status changes, so the UI and tests can wait on updates instead of
/// polling with sleeps.
pub(crate) struct StatusBoard {
    tx: watch::Sender<IndexStatus>,
}

impl std::fmt::Debug for StatusBoard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StatusBoard")
            .field("status", &self.get())
            .finish()
    }
}

impl StatusBoard {
    #[must_use]
    pub(crate) fn new(initial: IndexStatus) -> Self {
        let (tx, _) = watch::channel(initial);
        Self { tx }
    }

    #[must_use]
    pub(crate) fn get(&self) -> IndexStatus {
        *self.tx.borrow()
    }

    pub(crate) fn update(&self, update: impl FnOnce(&mut IndexStatus)) {
        self.tx.send_modify(update);
    }

    /// Records worker progress without publishing a new entry count.
    pub(crate) fn heartbeat(&self) {
        self.update(|state| state.heartbeat = state.heartbeat.wrapping_add(1));
    }

    fn subscribe(&self) -> watch::Receiver<IndexStatus> {
        self.tx.subscribe()
    }
}

/// Cheap handle used by UI tasks. The database lives on a worker thread.
#[derive(Clone, Debug)]
pub struct IndexHandle {
    tx: mpsc::UnboundedSender<Command>,
    status: Arc<StatusBoard>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    search: Arc<Mutex<SearchState>>,
    /// Fingerprint of the scope the worker is running (or queued to run).
    /// `update_scope` dedups against it so a revert-to-current edit does
    /// not flip the status to `Building` for a scan that never happens.
    scope_fingerprint: Arc<AtomicU64>,
}

impl IndexHandle {
    /// Searches the in-memory snapshot on a blocking worker.
    ///
    /// A newer search cancels the previous one, so stale keystrokes do not
    /// keep scanning the whole snapshot.
    pub async fn search(&self, term: String, limit: usize) -> Vec<Arc<EntryMeta>> {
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
    ) -> Vec<Arc<EntryMeta>> {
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
    pub fn record_launch(&self, item_id: ItemId) {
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
    pub async fn resolve_labels(&self, item_ids: Vec<ItemId>) -> HashMap<ItemId, String> {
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
    pub fn usage_map(&self) -> Arc<RwLock<HashMap<ItemId, UsageStats>>> {
        self.usage.clone()
    }

    /// Stops the worker. Used by tests and orderly shutdowns.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Command::Shutdown);
    }

    /// Sends `Shutdown` and waits, bounded by `timeout`, for the worker to
    /// flush pending usage and release the store. Returns `true` when the
    /// worker exited before the deadline.
    #[must_use]
    pub async fn shutdown_and_wait(&self, timeout: std::time::Duration) -> bool {
        self.shutdown();
        let deadline = tokio::time::Instant::now() + timeout;

        while self.is_worker_alive() {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        true
    }

    pub fn rebuild(&self) {
        self.status
            .update(|status| status.phase = IndexPhase::Building);
        let _ = self.tx.send(Command::Rebuild);
    }

    /// Applies a new file-search scope live: the worker stops its watcher,
    /// rescans under the new roots/compilation, and respawns the watcher,
    /// so no restart is needed. Returns false when the worker channel is
    /// closed (the caller keeps its restart notice in that case). A scope
    /// whose fingerprint matches the running one is a no-op success.
    #[must_use]
    pub fn update_scope(&self, scope: &SearchScope) -> bool {
        let config = IndexConfig::from_scope(scope);
        if self.scope_fingerprint.load(Ordering::SeqCst) == config.fingerprint {
            return true;
        }
        self.scope_fingerprint
            .store(config.fingerprint, Ordering::SeqCst);
        self.status
            .update(|status| status.phase = IndexPhase::Building);
        self.tx.send(Command::UpdateScope(config)).is_ok()
    }

    #[must_use]
    pub fn status(&self) -> IndexStatus {
        self.status.get()
    }

    /// Subscribes to every subsequent index-status change. The receiver
    /// starts at the current status and is notified on progress and on
    /// build completion/failure.
    #[must_use]
    pub fn subscribe_status(&self) -> watch::Receiver<IndexStatus> {
        self.status.subscribe()
    }

    /// Waits until the index leaves the `Building` phase, or until `timeout`
    /// elapses. Returns the settled status, or `None` on timeout.
    #[must_use]
    pub async fn wait_until_settled(&self, timeout: std::time::Duration) -> Option<IndexStatus> {
        let mut receiver = self.subscribe_status();
        let deadline = tokio::time::Instant::now() + timeout;

        loop {
            let status = *receiver.borrow_and_update();
            if !status.is_building() {
                return Some(status);
            }

            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            if tokio::time::timeout(remaining, receiver.changed())
                .await
                .is_err()
            {
                return None;
            }
        }
    }

    /// Whether the worker thread is still running and accepting commands.
    /// The channel closes when the worker exits or panics, letting callers
    /// stop polling a build that can never finish.
    #[must_use]
    pub fn is_worker_alive(&self) -> bool {
        !self.tx.is_closed()
    }
}

/// Starts the index worker. Returns immediately.
#[must_use]
pub fn start(db_path: PathBuf, config: IndexConfig) -> IndexHandle {
    let status = Arc::new(StatusBoard::new(IndexStatus {
        phase: IndexPhase::Building,
        ..IndexStatus::default()
    }));
    // The worker seeds usage once it has opened the store. Opening it here
    // would deserialize the whole entries snapshot on the UI thread just to
    // read usage, and then immediately throw it away.
    let usage = Arc::new(RwLock::new(HashMap::new()));
    let search = Arc::new(Mutex::new(SearchState::default()));
    let scope_fingerprint = Arc::new(AtomicU64::new(config.fingerprint));
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = IndexHandle {
        tx: tx.clone(),
        status: status.clone(),
        usage: usage.clone(),
        search: search.clone(),
        scope_fingerprint,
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

// The command loop is one linear state machine (open/seed/scan/watch,
// then receive/dispatch); splitting it would scatter the ordering
// invariants it owns, so length is allowed here specifically.
#[allow(clippy::too_many_lines)]
async fn run(
    db_path: PathBuf,
    mut config: IndexConfig,
    mut rx: mpsc::UnboundedReceiver<Command>,
    command_tx: mpsc::UnboundedSender<Command>,
    status: Arc<StatusBoard>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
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

    seed_usage(&usage, loaded_usage);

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
    let scan_done = Arc::new(Notify::new());
    let pending_paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let apply_queue = Arc::new(crate::scan::ApplyQueue::new());
    let scan_ctx = ScanContext {
        db: db.clone(),
        snapshot: snapshot.clone(),
        usage: usage.clone(),
        status: status.clone(),
        scanning: scanning.clone(),
        scan_done: scan_done.clone(),
        pending: pending_paths.clone(),
        apply_queue: apply_queue.clone(),
    };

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
        let count = pirsa_config::util::read_recover(&snapshot).len() as u64;
        status.update(|state| {
            state.phase = IndexPhase::Ready;
            state.entries = count;
        });
    } else {
        scan_ctx.spawn(config.clone());
    }

    let (watch_tx, watch_rx) = mpsc::unbounded_channel();
    // Shared by the initial start and live scope restarts below.
    let start_watcher = |config: &IndexConfig| match watcher::start(
        &config.roots,
        Arc::clone(&config.compiled),
        watch_tx.clone(),
    ) {
        Ok((watcher, failed_roots)) => {
            report_failed_roots(&db, &status, &failed_roots);
            Some(watcher)
        }
        Err(error) => {
            pirsa_config::util::log(format!("could not start the file watcher: {error}"));
            None
        }
    };
    let mut watcher = start_watcher(&config);
    spawn_debounce(watch_rx, command_tx.clone());

    // Commands deferred behind a coalesced search, in arrival order.
    let mut deferred: VecDeque<Command> = VecDeque::new();
    let mut usage_flusher = UsageFlusher::new(db.clone());

    'command_loop: loop {
        let command = if let Some(command) = deferred.pop_front() {
            command
        } else if usage_flusher.is_empty() {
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
                    usage_flusher.flush();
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
                usage_flusher.extend(rows);
                if usage_flusher.len() >= USAGE_FLUSH_BATCH {
                    usage_flusher.flush();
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
                usage_flusher.flush();
                // Clearing is intentional: never let a failed flush
                // resurrect the history afterwards. Also clear the shared
                // in-memory map here, not only at request time — a usage
                // seed landing after the handle-side clear would otherwise
                // repopulate it while the database stays cleared.
                usage_flusher.discard();
                pirsa_config::util::write_recover(&usage).clear();
                if let Err(error) = store::clear_usage(&db) {
                    pirsa_config::util::log(format!("could not clear launch history: {error:#}"));
                }
            }
            Command::Rebuild => {
                usage_flusher.flush();
                scan_ctx.spawn(config.clone());
            }
            Command::UpdateScope(new_config) => {
                usage_flusher.flush();
                if new_config.fingerprint != config.fingerprint {
                    config = new_config;
                    // Applies queued for the old scope's snapshot are stale.
                    pirsa_config::util::lock_recover(&pending_paths).clear();
                    // Dropping the watcher stops it; the debounce task and
                    // its channel persist, and ApplyPaths filtering below
                    // drops any stragglers from the old roots.
                    drop(watcher.take());
                    watcher = start_watcher(&config);
                    let was_scanning = scanning.load(Ordering::SeqCst);
                    scan_ctx.spawn(config.clone());
                    if was_scanning {
                        // spawn_scan dropped that job because a scan is
                        // already running; requeue a rebuild behind it.
                        // It clones the then-current config when processed,
                        // so rapid successive scope edits coalesce. Sleep
                        // on the scan-completion Notify (signalled in
                        // spawn_scan after the flag clears) instead of
                        // polling every 100 ms; re-check the flag after
                        // each wake so a notify racing the spawn cannot
                        // lose the rebuild (Notify stores no permit).
                        let rebuild_tx = command_tx.clone();
                        let scanning_wait = scanning.clone();
                        let scan_done_wait = scan_done.clone();
                        tokio::spawn(async move {
                            while scanning_wait.load(Ordering::SeqCst) {
                                scan_done_wait.notified().await;
                            }
                            let _ = rebuild_tx.send(Command::Rebuild);
                        });
                    }
                }
            }
            Command::ApplyPaths(paths) => {
                usage_flusher.flush();
                // Drop stragglers from a replaced watcher's roots: after a
                // live scope change only paths under the current roots may
                // enter the new snapshot.
                let paths: Vec<PathBuf> = paths
                    .into_iter()
                    .filter(|path| config.roots.iter().any(|root| path.starts_with(root)))
                    .collect();
                if paths.is_empty() {
                    continue 'command_loop;
                }
                // While a scan runs, paths wait in the pending queue for
                // the scan's drain. Reading the flag under the same lock
                // that extends the queue pairs with the scan's
                // clear-flag-then-drain sequence: arrivals after the flag
                // clears drain the queue themselves, so no batch is
                // stranded and the serialized apply queue keeps FIFO order.
                let was_scanning = {
                    let mut pending = pirsa_config::util::lock_recover(&pending_paths);
                    pending.extend(paths);
                    scanning.load(Ordering::Relaxed)
                };
                if !was_scanning {
                    let drained =
                        std::mem::take(&mut *pirsa_config::util::lock_recover(&pending_paths));
                    if !drained.is_empty() {
                        spawn_apply(
                            &apply_queue,
                            drained,
                            config.clone(),
                            db.clone(),
                            snapshot.clone(),
                            usage.clone(),
                            status.clone(),
                        );
                    }
                }
            }
            Command::Shutdown => {
                usage_flusher.flush();
                break 'command_loop;
            }
        }
    }

    drop(watcher);
}

use crate::scan::{ScanJob, spawn_apply, spawn_scan};

/// The shared scan state, bundled once so seed/rebuild/scope-change spawns
/// in `run` do not each rebuild the same `ScanJob` field by field.
struct ScanContext {
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    status: Arc<StatusBoard>,
    scanning: Arc<AtomicBool>,
    scan_done: Arc<Notify>,
    pending: Arc<Mutex<Vec<PathBuf>>>,
    apply_queue: Arc<crate::scan::ApplyQueue>,
}

impl ScanContext {
    fn spawn(&self, config: IndexConfig) {
        spawn_scan(ScanJob {
            config,
            db: self.db.clone(),
            snapshot: self.snapshot.clone(),
            usage: self.usage.clone(),
            status: self.status.clone(),
            scanning: self.scanning.clone(),
            scan_done: self.scan_done.clone(),
            pending: self.pending.clone(),
            apply_queue: self.apply_queue.clone(),
        });
    }
}

fn spawn_debounce(
    mut watch_rx: mpsc::UnboundedReceiver<Vec<PathBuf>>,
    command_tx: mpsc::UnboundedSender<Command>,
) {
    tokio::spawn(async move {
        let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
        // Deadline measured from the first pending event, so a steady stream
        // of changes cannot starve the flush forever.
        let mut deadline: Option<tokio::time::Instant> = None;

        loop {
            let received = if let Some(at) = deadline {
                if let Ok(received) = tokio::time::timeout_at(at, watch_rx.recv()).await {
                    received
                } else {
                    flush_watch(&mut pending, &command_tx);
                    deadline = None;
                    continue;
                }
            } else {
                watch_rx.recv().await
            };

            let Some(paths) = received else {
                flush_watch(&mut pending, &command_tx);
                break;
            };

            if pending.is_empty() {
                deadline = Some(tokio::time::Instant::now() + WATCH_DEBOUNCE);
            }
            pending.extend(paths);

            if pending.len() >= 4_096 {
                flush_watch(&mut pending, &command_tx);
                deadline = None;
            }
        }
    });
}

fn flush_watch(pending: &mut BTreeSet<PathBuf>, command_tx: &mpsc::UnboundedSender<Command>) {
    if pending.is_empty() {
        return;
    }

    let paths = std::mem::take(pending).into_iter().collect();
    let _ = command_tx.send(Command::ApplyPaths(paths));
}

/// Merges persisted usage into the shared map (rather than
/// `or_insert`): a launch recorded through the handle before this seed
/// runs already created a fresh entry, and `or_insert` would silently
/// discard the persisted history for that item.
fn seed_usage(
    usage: &Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    loaded_usage: HashMap<ItemId, UsageStats>,
) {
    use std::collections::hash_map::Entry;

    let mut map = pirsa_config::util::write_recover(usage);
    for (item_id, stats) in loaded_usage {
        match map.entry(item_id) {
            Entry::Vacant(slot) => {
                slot.insert(stats);
            }
            Entry::Occupied(mut slot) => {
                let current = slot.get_mut();
                current.launch_count = current.launch_count.saturating_add(stats.launch_count);
                current.first_seen = if current.first_seen == 0 {
                    stats.first_seen
                } else {
                    current.first_seen.min(stats.first_seen)
                };
                current.last_used = current.last_used.max(stats.last_used);
            }
        }
    }
}

/// Surfaces roots the watcher could not watch: an unwatched root serves
/// stale entries indefinitely, so mark the stored index incomplete (the
/// next start rescans) and downgrade an already-ready status.
fn report_failed_roots(db: &Database, status: &StatusBoard, failed_roots: &[PathBuf]) {
    if failed_roots.is_empty() {
        return;
    }

    let failed = failed_roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    pirsa_config::util::log(format!(
        "file watcher is not watching {} root(s) ({failed}); \
         contents there can go stale until the next scan",
        failed_roots.len()
    ));
    if let Err(error) = store::set_meta(db, store::META_INDEX_COMPLETE, "0") {
        pirsa_config::util::log(format!(
            "could not mark the index incomplete after partial watcher failure: {error:#}"
        ));
    }
    status.update(|state| {
        if state.phase == IndexPhase::Ready {
            state.phase = IndexPhase::Failed;
        }
    });
}

fn mark_idle(status: &StatusBoard) {
    status.update(|state| state.phase = IndexPhase::Failed);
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

#[cfg(test)]
mod tests;
