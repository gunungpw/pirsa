//! Full scans and incremental path application for the file index.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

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

pub(crate) fn spawn_scan(
    config: IndexConfig,
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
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

pub(crate) fn scan(
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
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
            let mut state = pirsa_config::util::write_recover(status);
            state.entries = count;
            state.phase = IndexPhase::Ready;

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
    status: &RwLock<IndexStatus>,
) -> Result<bool> {
    let mut entries: Vec<Arc<EntryMeta>> = Vec::new();
    let mut total = 0_u64;

    let report = walker::walk(&config.roots, &config.compiled, |entry| {
        entries.push(Arc::new(entry));
        total += 1;

        if total.is_multiple_of(4_096) {
            let mut state = pirsa_config::util::write_recover(status);
            state.entries = total;
        }
    });

    let complete = report.is_complete(config.roots.len());

    store::replace_entries(
        db,
        &entries,
        &config.roots,
        &config.fingerprint.to_string(),
        store::now_secs(),
        complete,
    )?;

    let next = Snapshot::new(entries);
    *pirsa_config::util::write_recover(snapshot) = next;

    Ok(complete)
}

pub(crate) fn restore_status(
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

pub(crate) fn spawn_apply(
    paths: Vec<PathBuf>,
    config: IndexConfig,
    db: Arc<Database>,
    snapshot: Arc<RwLock<Snapshot>>,
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    status: Arc<RwLock<IndexStatus>>,
) {
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            apply_paths(&paths, &config, &db, &snapshot, &usage, &status);
        })
        .await;
    });
}

pub(crate) fn apply_paths(
    paths: &[PathBuf],
    config: &IndexConfig,
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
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

pub(crate) fn prune_usage(
    db: &Database,
    snapshot: &RwLock<Snapshot>,
    usage: &RwLock<HashMap<ItemId, UsageStats>>,
) {
    let snapshot = pirsa_config::util::read_recover(snapshot);
    let mut usage = pirsa_config::util::write_recover(usage);

    let orphaned: Vec<ItemId> = usage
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

pub fn load_usage(db: &Database) -> Result<HashMap<ItemId, UsageStats>> {
    store::load_usage(db)
}

pub fn load_entries(db: &Database) -> Result<Vec<Arc<EntryMeta>>> {
    store::load_entries(db)
}

pub fn clear_usage(db: &Database) -> Result<()> {
    store::clear_usage(db)
}
