//! Queue/usage helpers for the index worker: coalesced usage flushing,
//! watcher debounce, and persisted-usage seeding.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::ItemId;
use pirsa_store::{self as store, Database};
use tokio::sync::mpsc;

use super::{Command, WATCH_DEBOUNCE};

/// Pending launch-usage rows waiting for the next coalesced journal
/// flush. The in-memory usage map is updated at record time, so ranking
/// never waits for this; only durability is batched.
pub(super) struct UsageFlusher {
    db: Arc<Database>,
    pending: Vec<(ItemId, UsageStats)>,
    failures: u32,
}

impl UsageFlusher {
    pub(super) fn new(db: Arc<Database>) -> Self {
        Self {
            db,
            pending: Vec::new(),
            failures: 0,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub(super) fn extend(&mut self, rows: Vec<(ItemId, UsageStats)>) {
        self.pending.extend(rows);
    }

    pub(super) fn len(&self) -> usize {
        self.pending.len()
    }

    /// Drops every pending row without writing (usage reset path).
    pub(super) fn discard(&mut self) {
        self.pending.clear();
        self.failures = 0;
    }

    /// Flushes pending rows. A failed flush requeues its rows for the
    /// next trigger instead of dropping history on the floor; after three
    /// consecutive failures the batch is dropped with a log line so a
    /// broken store cannot spin the flush timer forever. `failures`
    /// resets on success.
    pub(super) fn flush(&mut self) {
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

pub(super) fn spawn_debounce(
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
pub(super) fn seed_usage(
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
