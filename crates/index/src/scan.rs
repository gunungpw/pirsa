//! Full scans and incremental path application for the file index.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use anyhow::{Context, Result};
use pirsa_store::Database;

use pirsa_config::search_scope::{IndexPhase, IndexStatus};
use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::ItemId;
use pirsa_rank::ids::{file_item_id as item_id, path_key};

use pirsa_fs::walker;
use pirsa_store as store;
use pirsa_store::EntryMeta;

use super::IndexConfig;
use crate::search::Snapshot;
use crate::service::StatusBoard;

/// Everything a background scan needs, bundled so `spawn_scan` stays
/// under the argument-count lint as the shared index state grows.
pub(crate) struct ScanJob {
    pub config: IndexConfig,
    pub db: Arc<Database>,
    pub snapshot: Arc<RwLock<Snapshot>>,
    pub usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    pub status: Arc<StatusBoard>,
    pub scanning: Arc<AtomicBool>,
    /// Signalled after `scanning` clears in `spawn_scan`, so waiters can
    /// sleep on completion instead of polling the flag.
    pub scan_done: Arc<Notify>,
    pub pending: Arc<Mutex<Vec<PathBuf>>>,
    pub apply_queue: Arc<ApplyQueue>,
}

pub(crate) fn spawn_scan(job: ScanJob) {
    let ScanJob {
        config,
        db,
        snapshot,
        usage,
        status,
        scanning,
        scan_done,
        pending,
        apply_queue,
    } = job;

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
            status.update(|state| {
                state.entries = count;
                if state.phase == IndexPhase::Building {
                    state.phase = IndexPhase::Failed;
                }
            });
        }

        // Clear the flag first, then drain: ApplyPaths arrivals during the
        // drain observe scanning==false and drain the pending queue
        // themselves (see the service loop), so batches can neither be
        // stranded nor applied out of order relative to the drain.
        scanning.store(false, Ordering::SeqCst);
        scan_done.notify_waiters();
        loop {
            let pending_paths = std::mem::take(&mut *pirsa_config::util::lock_recover(&pending));
            if pending_paths.is_empty() {
                break;
            }
            spawn_apply(
                &apply_queue,
                pending_paths,
                config.clone(),
                db.clone(),
                snapshot.clone(),
                usage.clone(),
                status.clone(),
            );
        }
    });
}

pub(crate) fn scan(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
    status: &StatusBoard,
) -> Result<()> {
    let previous = status.get();

    if !config.roots.iter().any(|root| root.is_dir()) {
        // A disconnected drive must not wipe a usable index.
        restore_status(snapshot, status, previous.phase);
        return Ok(());
    }

    status.update(|state| {
        state.phase = IndexPhase::Building;
        state.entries = 0;
        state.heartbeat = state.heartbeat.wrapping_add(1);
    });

    let result = scan_entries(config, db, snapshot, status);

    match &result {
        Ok(complete) => {
            if *complete {
                prune_usage(db, snapshot, usage);
            } else {
                pirsa_config::util::log(
                    "file index is incomplete: a search root was unavailable during the scan",
                );
            }

            let count = pirsa_config::util::read_recover(snapshot).len() as u64;
            status.update(|state| {
                state.entries = count;
                state.phase = IndexPhase::Ready;
                state.heartbeat = state.heartbeat.wrapping_add(1);
            });

            if *complete {
                pirsa_config::util::log(format!("file index ready: {count} entries"));
            }
        }
        Err(_) => restore_status(snapshot, status, previous.phase),
    }

    result.map(|_| ())
}

pub(crate) fn scan_entries(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    status: &StatusBoard,
) -> Result<bool> {
    let mut entries: Vec<Arc<EntryMeta>> = Vec::new();
    let mut total = 0_u64;
    // Heartbeat cadence during the walk: the entry-count publish every
    // 4,096 entries, plus a time-throttled bump so a slow-but-healthy
    // scan (cold HDD, sparse trees) still reads as progressing.
    let mut last_heartbeat = Instant::now();

    let report = walker::walk(&config.roots, &config.compiled, |entry| {
        entries.push(Arc::new(entry));
        total += 1;

        if total.is_multiple_of(4_096) {
            status.update(|state| {
                state.entries = total;
                state.heartbeat = state.heartbeat.wrapping_add(1);
            });
            last_heartbeat = Instant::now();
        } else if total.is_multiple_of(512)
            && last_heartbeat.elapsed() >= Duration::from_millis(500)
        {
            status.heartbeat();
            last_heartbeat = Instant::now();
        }
    });

    let complete = report.is_complete(config.roots.len());

    // The snapshot write can take a while on huge indexes and publishes
    // nothing; bracket it with heartbeats so the UI stall decision ages
    // on real work, not on the write's duration.
    status.heartbeat();
    store::replace_entries(db, &entries, &config.fingerprint.to_string(), complete)?;

    let next = Snapshot::new(entries);
    *pirsa_config::util::write_recover(snapshot) = next;
    status.heartbeat();

    Ok(complete)
}

pub(crate) fn restore_status(
    snapshot: &RwLock<Snapshot>,
    status: &StatusBoard,
    previous_phase: IndexPhase,
) {
    let count = pirsa_config::util::read_recover(snapshot).len() as u64;
    status.update(|state| {
        state.entries = count;
        state.heartbeat = state.heartbeat.wrapping_add(1);
        // A previously-ready index keeps serving its old snapshot; anything
        // else means the build failed with nothing usable to show as ready.
        state.phase = match previous_phase {
            IndexPhase::Ready => IndexPhase::Ready,
            _ => IndexPhase::Failed,
        };
    });
}

/// FIFO queue serializing incremental path application. Concurrent
/// fire-and-forget applies could interleave inserts/removes and resurrect
/// deleted files (or lose updates), so batches run one at a time in
/// arrival order. The worker-active flag lives under the same mutex as
/// the queue: enqueuing either flips it and spawns the worker, or the
/// already-running worker is guaranteed to see the batch when it pops.
#[derive(Debug)]
pub(crate) struct ApplyQueue {
    state: Mutex<ApplyQueueState>,
}

#[derive(Debug, Default)]
struct ApplyQueueState {
    batches: VecDeque<Vec<PathBuf>>,
    worker_active: bool,
}

impl ApplyQueue {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(ApplyQueueState::default()),
        }
    }
}

pub(crate) fn spawn_apply(
    queue: &Arc<ApplyQueue>,
    paths: Vec<PathBuf>,
    config: IndexConfig,
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    status: Arc<StatusBoard>,
) {
    let spawn_worker = {
        let mut state = pirsa_config::util::lock_recover(&queue.state);
        state.batches.push_back(paths);
        if state.worker_active {
            false
        } else {
            state.worker_active = true;
            true
        }
    };

    if !spawn_worker {
        return;
    }

    let queue = Arc::clone(queue);
    tokio::spawn(async move {
        loop {
            let batch = {
                let mut state = pirsa_config::util::lock_recover(&queue.state);
                let Some(batch) = state.batches.pop_front() else {
                    state.worker_active = false;
                    break;
                };
                batch
            };

            let config = config.clone();
            let db = db.clone();
            let snapshot = snapshot.clone();
            let usage = usage.clone();
            let status = status.clone();
            let _ = tokio::task::spawn_blocking(move || {
                apply_paths(&batch, &config, &db, &snapshot, &usage, &status);
            })
            .await;
        }
    });
}

pub(crate) fn apply_paths(
    paths: &[PathBuf],
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
    status: &StatusBoard,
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
    status.update(|state| state.entries = count);
}

/// Upper bound on tracked usage rows. File orphans are pruned exactly,
/// but app/file items that still exist accumulate forever without a
/// bound; past this many rows the least-recently-used entries are
/// evicted (their launch counts restart from zero if launched again).
const MAX_TRACKED_USAGE: usize = 8_192;

pub(crate) fn prune_usage(
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
) {
    let snapshot = pirsa_config::util::read_recover(snapshot);
    let mut usage = pirsa_config::util::write_recover(usage);

    let mut removed: Vec<ItemId> = usage
        .keys()
        .filter(|item| item.starts_with("file:") && !snapshot.contains(item))
        .cloned()
        .collect();

    for item in &removed {
        usage.remove(item);
    }

    let excess = usage.len().saturating_sub(MAX_TRACKED_USAGE);
    if excess > 0 {
        let mut by_age: Vec<(i64, ItemId)> = usage
            .iter()
            .map(|(item_id, stats)| (stats.last_used, item_id.clone()))
            .collect();
        by_age.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        let victims: Vec<ItemId> = by_age
            .into_iter()
            .take(excess)
            .map(|(_, item_id)| item_id)
            .collect();
        for item in &victims {
            usage.remove(item);
        }
        removed.extend(victims);
    }
    drop(usage);

    if let Err(error) = store::remove_usage(db, &removed) {
        pirsa_config::util::log(format!("could not prune old usage: {error:#}"));
    }
}

/// Rebuilds the index synchronously. Used by the CLI and integration tests.
pub fn reindex(db_path: PathBuf, config: IndexConfig) -> Result<()> {
    let db = store::open(&db_path)?;
    store::ensure_schema(&db)?;
    let snapshot = RwLock::new(Snapshot::new(Vec::new()));
    let usage = RwLock::new(store::load_usage(&db).unwrap_or_default());
    let status = StatusBoard::new(IndexStatus::default());

    scan(&config, &db, &snapshot, &usage, &status)?;
    Ok(())
}

/// Opens the database for read-only CLI helpers.
pub fn open_database(db_path: &std::path::Path) -> Result<Database> {
    store::open(db_path).context("opening the file index")
}

pub fn load_usage(db: &Database) -> Result<HashMap<ItemId, UsageStats>> {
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
    use std::path::Path;

    use pirsa_config::search_scope::{CompiledScope, SearchScope};
    use pirsa_rank::frecency::FrecencyConfig;

    use super::*;

    fn test_config(roots: Vec<PathBuf>) -> IndexConfig {
        let scope = SearchScope {
            exclude: Vec::new(),
            skip_dotfiles: false,
            depth: 8,
            ..SearchScope::default()
        };
        IndexConfig {
            roots,
            compiled: Arc::new(CompiledScope::new(&scope)),
            fingerprint: 1,
            frecency: FrecencyConfig::default(),
        }
    }

    fn test_db(directory: &Path) -> Database {
        let db = store::open(&directory.join("index")).unwrap();
        store::ensure_schema(&db).unwrap();
        db
    }

    fn entry_for(path: &Path) -> Arc<EntryMeta> {
        Arc::new(EntryMeta::from_path(
            path,
            &std::fs::metadata(path).unwrap(),
            0,
        ))
    }

    #[test]
    fn restore_status_keeps_ready_phase_and_counts_the_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("a.txt");
        std::fs::write(&file, b"x").unwrap();

        let snapshot = RwLock::new(Snapshot::new(vec![entry_for(&file)]));
        let status = StatusBoard::new(IndexStatus {
            phase: IndexPhase::Building,
            entries: 999,
            heartbeat: 0,
        });

        restore_status(&snapshot, &status, IndexPhase::Ready);
        let state = status.get();
        assert_eq!(state.phase, IndexPhase::Ready);
        assert_eq!(state.entries, 1);

        restore_status(&snapshot, &status, IndexPhase::Building);
        let state = status.get();
        assert_eq!(state.phase, IndexPhase::Failed);
        assert_eq!(state.entries, 1);
    }

    #[test]
    fn scan_without_an_existing_root_preserves_the_ready_index() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("kept.txt");
        std::fs::write(&file, b"x").unwrap();

        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(vec![entry_for(&file)]));
        let usage = RwLock::new(HashMap::new());
        let status = StatusBoard::new(IndexStatus {
            phase: IndexPhase::Ready,
            entries: 42,
            heartbeat: 0,
        });
        let config = test_config(vec![directory.path().join("missing-drive")]);

        scan(&config, &db, &snapshot, &usage, &status).unwrap();

        assert_snapshot_len(&snapshot, 1);
        let state = status.get();
        assert_eq!(state.phase, IndexPhase::Ready);
        assert_eq!(state.entries, 1);
        assert!(state.heartbeat > 0, "the scan must advance the heartbeat");
    }

    #[test]
    fn scan_without_an_existing_root_and_no_ready_history_marks_failed() {
        let directory = tempfile::tempdir().unwrap();
        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(Vec::new()));
        let usage = RwLock::new(HashMap::new());
        let status = StatusBoard::new(IndexStatus {
            phase: IndexPhase::Building,
            entries: 0,
            heartbeat: 0,
        });
        let config = test_config(vec![directory.path().join("missing-drive")]);

        scan(&config, &db, &snapshot, &usage, &status).unwrap();

        let state = status.get();
        assert_eq!(state.phase, IndexPhase::Failed);
        assert_eq!(state.entries, 0);
    }

    #[test]
    fn apply_paths_inserts_then_removes_a_file() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("probe.txt");
        std::fs::write(&file, b"probe").unwrap();

        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(Vec::new()));
        let usage = RwLock::new(HashMap::new());
        let status = StatusBoard::new(IndexStatus::default());
        let config = test_config(vec![root]);
        let item = item_id(&path_key(&file));

        apply_paths(
            std::slice::from_ref(&file),
            &config,
            &db,
            &snapshot,
            &usage,
            &status,
        );
        assert!(pirsa_config::util::read_recover(&snapshot).contains(&item));
        assert_eq!(
            status.get().entries,
            1,
            "status entry count should follow the insert"
        );

        std::fs::remove_file(&file).unwrap();
        apply_paths(&[file], &config, &db, &snapshot, &usage, &status);
        assert!(!pirsa_config::util::read_recover(&snapshot).contains(&item));
        assert_eq!(status.get().entries, 0);
    }

    #[test]
    fn prune_usage_removes_only_orphaned_file_items() {
        let directory = tempfile::tempdir().unwrap();
        let live_file = directory.path().join("live.txt");
        std::fs::write(&live_file, b"x").unwrap();

        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(vec![entry_for(&live_file)]));
        let live = item_id(&path_key(&live_file));
        let orphaned = item_id(&path_key(&directory.path().join("gone.txt")));
        let app = ItemId::from("app:example");

        let usage = RwLock::new(HashMap::from([
            (live.clone(), UsageStats::default()),
            (orphaned.clone(), UsageStats::default()),
            (app.clone(), UsageStats::default()),
        ]));

        prune_usage(&db, &snapshot, &usage);

        let usage = pirsa_config::util::read_recover(&usage);
        assert!(usage.contains_key(&live), "live file usage must survive");
        assert!(!usage.contains_key(&orphaned), "orphaned file usage pruned");
        assert!(
            usage.contains_key(&app),
            "app usage is not file-index business"
        );
    }

    #[test]
    fn prune_usage_caps_the_map_evicting_the_oldest() {
        let directory = tempfile::tempdir().unwrap();
        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(Vec::new()));

        let mut entries = HashMap::new();
        for index in 0..(MAX_TRACKED_USAGE + 3) {
            entries.insert(
                ItemId::from(format!("app:item{index}")),
                UsageStats {
                    launch_count: 1,
                    first_seen: 0,
                    last_used: index as i64,
                },
            );
        }
        let usage = RwLock::new(entries);

        prune_usage(&db, &snapshot, &usage);

        let usage = pirsa_config::util::read_recover(&usage);
        assert_eq!(usage.len(), MAX_TRACKED_USAGE);
        assert!(!usage.contains_key(&ItemId::from("app:item0")));
        assert!(!usage.contains_key(&ItemId::from("app:item2")));
        assert!(
            usage.contains_key(&ItemId::from(format!("app:item{}", MAX_TRACKED_USAGE + 2))),
            "newest entries survive the cap"
        );
    }

    #[test]
    fn scan_entries_walks_persists_and_swaps_the_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("sub").join("b.txt"), b"b").unwrap();

        let db = test_db(directory.path());
        let snapshot = RwLock::new(Snapshot::new(Vec::new()));
        let status = StatusBoard::new(IndexStatus::default());
        let config = test_config(vec![root.clone()]);

        let complete = scan_entries(&config, &db, &snapshot, &status).unwrap();

        assert!(complete, "a fully readable root scans complete");
        let snapshot_len = pirsa_config::util::read_recover(&snapshot).len();
        assert!(snapshot_len >= 3, "root, subdir and files are indexed");
        assert_eq!(
            store::load_entries(&db).unwrap().len(),
            snapshot_len,
            "persisted entries match the live snapshot"
        );
        let item = item_id(&path_key(&root.join("a.txt")));
        assert!(pirsa_config::util::read_recover(&snapshot).contains(&item));
    }

    fn assert_snapshot_len(snapshot: &RwLock<Snapshot>, expected: usize) {
        assert_eq!(pirsa_config::util::read_recover(snapshot).len(), expected);
    }
}
