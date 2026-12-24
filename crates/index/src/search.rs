//! In-memory snapshot and ranked file search.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;
use pirsa_rank::matching::{combined_score, match_tier};
use pirsa_search::TextIndex;

use pirsa_store::EntryMeta;

type Hit<'a> = (u32, &'a str, usize);
type HeapEntry<'a> = Reverse<(u32, Reverse<&'a str>, usize)>;

/// The searchable in-memory view of the stored entries.
///
/// Entries use stable slots with tombstones, so removing an entry does not
/// renumber the text indexes. Tombstones are compacted when they grow.
pub struct Snapshot {
    entries: Vec<Option<Arc<EntryMeta>>>,
    /// Slot-aligned lowercase names for match-tier scoring, computed once
    /// at insert time instead of per candidate per keystroke. This is an
    /// intentional third copy of each name (beside `EntryMeta` and the text
    /// index tokens): it is bounded by the live entry count, and dropping
    /// it would mean re-lowercasing per candidate per keystroke.
    names_lower: Vec<Option<Box<str>>>,
    index: HashMap<ItemId, u32>,
    names: TextIndex,
    paths: TextIndex,
    live: usize,
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Snapshot")
            .field("live", &self.live)
            .field("slots", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Snapshot {
    #[must_use]
    pub fn new(entries: Vec<Arc<EntryMeta>>) -> Self {
        let mut snapshot = Self {
            entries: Vec::with_capacity(entries.len()),
            names_lower: Vec::with_capacity(entries.len()),
            index: HashMap::with_capacity(entries.len()),
            names: TextIndex::new(),
            paths: TextIndex::new(),
            live: 0,
        };

        for entry in entries {
            // Duplicate ids (e.g. the same folder reached through two
            // roots or a junction) keep only their first slot; indexing
            // both would double-count `live` and return duplicate hits.
            if snapshot.index.contains_key(&entry.item_id) {
                continue;
            }
            snapshot.push_new_slot(entry);
        }

        snapshot
    }

    /// Appends an entry at a fresh slot, indexing its name and path and
    /// caching its lowercase name for match-tier scoring. Callers remove
    /// any existing slot for the same id first (`new` skips duplicates
    /// instead, keeping only the first occurrence).
    fn push_new_slot(&mut self, meta: Arc<EntryMeta>) {
        let slot = self.entries.len() as u32;
        let name_lower = meta.name.to_lowercase();
        self.names
            .insert_with_lowercase(slot, &meta.name, &name_lower);
        self.paths.insert_lowercased(slot, meta.path_key());
        self.index.insert(meta.item_id.clone(), slot);
        self.names_lower.push(Some(name_lower.into_boxed_str()));
        self.entries.push(Some(meta));
        self.live += 1;
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.live
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    #[must_use]
    pub fn contains(&self, item_id: &str) -> bool {
        self.index.contains_key(item_id)
    }

    /// Returns the display path for a file item id, if it is indexed.
    #[must_use]
    pub fn display_for(&self, item_id: &str) -> Option<&str> {
        let slot = *self.index.get(item_id)?;
        self.entries
            .get(slot as usize)?
            .as_ref()
            .map(|entry| entry.display.as_str())
    }

    /// Inserts or replaces one entry.
    #[cfg(test)]
    pub fn insert(&mut self, meta: Arc<EntryMeta>) {
        self.insert_batch(std::slice::from_ref(&meta));
    }

    /// Inserts or replaces a batch of entries.
    pub fn insert_batch(&mut self, batch: &[Arc<EntryMeta>]) {
        if batch.is_empty() {
            return;
        }

        for meta in batch {
            let _ = self.remove_slot(&meta.item_id);
            self.push_new_slot(Arc::clone(meta));
        }

        self.maybe_compact();
    }

    /// Removes one entry by id.
    #[cfg(test)]
    pub fn remove(&mut self, item_id: &str) -> Option<Arc<EntryMeta>> {
        let removed = self.remove_slot(item_id);
        self.maybe_compact();
        removed
    }

    /// Removes a batch of entries.
    pub fn remove_batch(&mut self, item_ids: &[ItemId]) {
        if item_ids.is_empty() {
            return;
        }

        for item_id in item_ids {
            let _ = self.remove_slot(item_id);
        }

        self.maybe_compact();
    }

    fn remove_slot(&mut self, item_id: &str) -> Option<Arc<EntryMeta>> {
        let slot = self.index.remove(item_id)?;
        let entry = self.entries.get_mut(slot as usize)?.take()?;
        if let Some(lower) = self.names_lower.get_mut(slot as usize) {
            *lower = None;
        }
        self.names.remove(slot);
        self.paths.remove(slot);
        self.live = self.live.saturating_sub(1);
        Some(entry)
    }

    fn maybe_compact(&mut self) {
        let tombstones = self.entries.len().saturating_sub(self.live);

        // Compaction rebuilds both text indexes (and every lowercase name)
        // from scratch, so under watcher churn it must be rare: tombstone
        // slots are cheap (a `None` plus generation-filtered stale postings
        // in `TextIndex`). Waiting until tombstones reach half the live set
        // (plus slack for small indexes) bounds the waste to ~2x live slots
        // while halving rebuild frequency versus a quarter threshold.
        if tombstones > self.live / 2 + 4096 {
            let live: Vec<Arc<EntryMeta>> =
                self.entries.iter_mut().filter_map(Option::take).collect();
            *self = Self::new(live);
        }
    }

    /// Searches files and folders. Names and paths are matched by the text
    /// index, then ranked by a tier bonus and a bounded frecency boost.
    #[must_use]
    #[cfg(test)] // the worker uses the cancellable variant
    pub fn search<S: std::hash::BuildHasher>(
        &self,
        term: &str,
        limit: usize,
        usage: &HashMap<ItemId, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<Arc<EntryMeta>> {
        self.search_with_cancel(term, limit, usage, config, now, None)
            .unwrap_or_default()
    }

    /// Search variant that aborts early when the cancellation flag is set.
    pub fn search_with_cancel<S: std::hash::BuildHasher>(
        &self,
        term: &str,
        limit: usize,
        usage: &HashMap<ItemId, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<Arc<EntryMeta>>> {
        let term = term.trim();
        let limit = limit.clamp(1, 5_000);

        if self.is_empty() {
            return Some(Vec::new());
        }

        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return None;
        }

        if term.is_empty() {
            return Some(self.empty_query(limit, usage, config, now));
        }

        let needle = term.to_lowercase();
        let candidates = limit.saturating_mul(100).max(2_000).min(self.entries.len());
        let mut merged: HashMap<u32, u32> = HashMap::new();

        for candidate in self.names.search_with_cancel(&needle, candidates, cancel) {
            merged
                .entry(candidate.slot)
                .and_modify(|score| *score = (*score).max(candidate.score))
                .or_insert(candidate.score);
        }
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return None;
        }

        for candidate in self.paths.search_with_cancel(&needle, candidates, cancel) {
            merged
                .entry(candidate.slot)
                .and_modify(|score| *score = (*score).max(candidate.score))
                .or_insert(candidate.score);
        }

        if merged.is_empty() {
            return Some(Vec::new());
        }

        let mut heap: BinaryHeap<HeapEntry<'_>> = BinaryHeap::with_capacity(limit + 1);
        let max_boost = frecency::boost_points(1.0, config);

        for (slot, text_score) in merged {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return None;
            }

            let Some(entry) = self.entries.get(slot as usize).and_then(Option::as_ref) else {
                continue;
            };

            let fallback;
            let name_lower: &str = if let Some(lower) = self
                .names_lower
                .get(slot as usize)
                .and_then(Option::as_deref)
            {
                lower
            } else {
                fallback = entry.name.to_lowercase();
                &fallback
            };
            let tier = match_tier(name_lower, &needle);

            // Skip candidates that cannot enter the bounded heap even with
            // the maximum frecency boost, before paying for their usage
            // lookup and frecency computation.
            if heap.len() >= limit
                && let Some(minimum) = heap.peek()
                && combined_score(tier, text_score, max_boost) < minimum.0.0
            {
                continue;
            }

            let stats = usage.get(&*entry.item_id).copied().unwrap_or_default();
            let normalized = frecency::normalized(&stats, now, config);
            let score =
                combined_score(tier, text_score, frecency::boost_points(normalized, config));

            heap.push(Reverse((
                score,
                Reverse(entry.item_id.as_str()),
                slot as usize,
            )));
            if heap.len() > limit {
                let _ = heap.pop();
            }
        }

        let mut hits: Vec<Hit<'_>> = heap
            .into_iter()
            .map(|Reverse((score, Reverse(item_id), position))| (score, item_id, position))
            .collect();
        hits.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(right.1)));

        Some(
            hits.into_iter()
                .filter_map(|(_, _, position)| {
                    self.entries
                        .get(position)
                        .and_then(Option::as_ref)
                        .map(Arc::clone)
                })
                .collect(),
        )
    }

    fn empty_query<S: std::hash::BuildHasher>(
        &self,
        limit: usize,
        usage: &HashMap<ItemId, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<Arc<EntryMeta>> {
        let top = limit.min(config.empty_query_top_n).max(1);

        // Bounded top-N pass over usage-bearing entries: no collect of
        // the whole index just to keep the best `top` of them.
        let mut used_heap: BinaryHeap<Reverse<UsedHeapEntry<'_>>> =
            BinaryHeap::with_capacity(top + 1);
        for entry in self.entries.iter().flatten() {
            let Some(stats) = usage.get(&*entry.item_id) else {
                continue;
            };
            let score = frecency::raw(stats, now, config);
            let key = score_key(score);

            if used_heap.len() >= top
                && let Some(worst) = used_heap.peek()
            {
                let worst = &worst.0;
                if key < worst.key || (key == worst.key && entry.item_id.as_str() > worst.item_id) {
                    continue;
                }
            }

            used_heap.push(Reverse(UsedHeapEntry {
                key,
                item_id: entry.item_id.as_str(),
                score,
                entry: Arc::clone(entry),
            }));
            if used_heap.len() > top {
                let _ = used_heap.pop();
            }
        }

        let mut used: Vec<(f64, Arc<EntryMeta>)> = used_heap
            .into_iter()
            .map(|Reverse(entry)| (entry.score, entry.entry))
            .collect();
        used.sort_by(used_order);

        let mut result: Vec<Arc<EntryMeta>> = used.into_iter().map(|(_, entry)| entry).collect();

        if result.len() >= top {
            return result;
        }

        // Fill the remainder with the most recent unused entries, again
        // through a bounded heap instead of collecting the whole index.
        let seen: HashSet<&str> = result.iter().map(|entry| entry.item_id.as_str()).collect();
        let remaining = top - result.len();
        let mut recent_heap: BinaryHeap<Reverse<RecentHeapEntry<'_>>> =
            BinaryHeap::with_capacity(remaining + 1);
        for entry in self.entries.iter().flatten() {
            if seen.contains(entry.item_id.as_str()) {
                continue;
            }
            if recent_heap.len() >= remaining
                && let Some(worst) = recent_heap.peek()
            {
                let worst = &worst.0;
                let below_worst = (entry.mtime, entry.indexed_at) < (worst.mtime, worst.indexed_at)
                    || ((entry.mtime, entry.indexed_at) == (worst.mtime, worst.indexed_at)
                        && entry.item_id.as_str() > worst.item_id);
                if below_worst {
                    continue;
                }
            }

            recent_heap.push(Reverse(RecentHeapEntry {
                mtime: entry.mtime,
                indexed_at: entry.indexed_at,
                item_id: entry.item_id.as_str(),
                entry: Arc::clone(entry),
            }));
            if recent_heap.len() > remaining {
                let _ = recent_heap.pop();
            }
        }

        let mut rest: Vec<Arc<EntryMeta>> = recent_heap
            .into_iter()
            .map(|Reverse(entry)| entry.entry)
            .collect();
        rest.sort_by(recent_order);

        result.extend(rest);

        result
    }
}

fn used_order(left: &(f64, Arc<EntryMeta>), right: &(f64, Arc<EntryMeta>)) -> std::cmp::Ordering {
    right
        .0
        .total_cmp(&left.0)
        .then_with(|| left.1.item_id.cmp(&right.1.item_id))
}

fn recent_order(left: &Arc<EntryMeta>, right: &Arc<EntryMeta>) -> std::cmp::Ordering {
    right
        .mtime
        .cmp(&left.mtime)
        .then_with(|| right.indexed_at.cmp(&left.indexed_at))
        .then_with(|| left.item_id.cmp(&right.item_id))
}

/// Monotonic `u64` key for an `f64` score (radix-transform total order),
/// so heap ordering matches `total_cmp` exactly.
fn score_key(score: f64) -> u64 {
    let bits = score.to_bits();
    if bits >> 63 == 1 {
        !bits
    } else {
        bits | (1 << 63)
    }
}

/// Heap entry for the used-entries pass of `empty_query`. Ordered worst
/// first (lowest score, then largest id) so a `Reverse` heap's peek is
/// the weakest kept entry.
struct UsedHeapEntry<'a> {
    key: u64,
    item_id: &'a str,
    score: f64,
    entry: Arc<EntryMeta>,
}

impl PartialEq for UsedHeapEntry<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.item_id == other.item_id
    }
}
impl Eq for UsedHeapEntry<'_> {}
impl PartialOrd for UsedHeapEntry<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for UsedHeapEntry<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key
            .cmp(&other.key)
            .then_with(|| other.item_id.cmp(self.item_id))
    }
}

/// Heap entry for the recents pass of `empty_query`, ordered least
/// recent first (oldest mtime, then oldest indexed_at, then largest id).
struct RecentHeapEntry<'a> {
    mtime: i64,
    indexed_at: i64,
    item_id: &'a str,
    entry: Arc<EntryMeta>,
}

impl PartialEq for RecentHeapEntry<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.mtime == other.mtime
            && self.indexed_at == other.indexed_at
            && self.item_id == other.item_id
    }
}
impl Eq for RecentHeapEntry<'_> {}
impl PartialOrd for RecentHeapEntry<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for RecentHeapEntry<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.mtime
            .cmp(&other.mtime)
            .then_with(|| self.indexed_at.cmp(&other.indexed_at))
            .then_with(|| other.item_id.cmp(self.item_id))
    }
}
#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use pirsa_rank::ids::{file_item_id as item_id, path_key};

    fn entry(name: &str, path: &str, mtime: i64) -> Arc<EntryMeta> {
        let path = PathBuf::from(path);
        Arc::new(EntryMeta {
            item_id: item_id(&path_key(&path)),
            display: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            is_dir: false,
            size: 0,
            mtime,
            indexed_at: 0,
        })
    }
    fn usage(count: u32, now: i64) -> UsageStats {
        UsageStats {
            launch_count: count,
            first_seen: now,
            last_used: now,
        }
    }

    #[test]
    fn empty_query_orders_by_frecency_then_recent_mtime() {
        let snapshot = Snapshot::new(vec![
            entry("alpha.txt", "C:\\work\\alpha.txt", 10),
            entry("bravo.txt", "C:\\work\\bravo.txt", 30),
            entry("charlie.txt", "C:\\work\\charlie.txt", 20),
        ]);
        let now = 10_000_000;
        let mut usage_map = HashMap::new();
        usage_map.insert(item_id("c:\\work\\alpha.txt"), usage(3, now));
        usage_map.insert(item_id("c:\\work\\charlie.txt"), usage(30, now));

        let hits = snapshot.search("", 10, &usage_map, &FrecencyConfig::default(), now);
        assert_eq!(hits[0].name, "charlie.txt");
        assert_eq!(hits[1].name, "alpha.txt");
        assert_eq!(hits[2].name, "bravo.txt");
    }

    #[test]
    fn exact_match_beats_heavy_usage_on_a_prefix() {
        let snapshot = Snapshot::new(vec![
            entry("reports", "C:\\work\\reports", 0),
            entry("reports-2025", "C:\\work\\reports-2025", 0),
        ]);
        let now = 10_000_000;
        let mut usage_map = HashMap::new();
        usage_map.insert(item_id("c:\\work\\reports-2025"), usage(1_000_000, now));

        let hits = snapshot.search("reports", 10, &usage_map, &FrecencyConfig::default(), now);
        assert_eq!(hits[0].name, "reports");
    }

    #[test]
    fn path_only_matches_are_included() {
        let snapshot = Snapshot::new(vec![entry(
            "notes.txt",
            "C:\\work\\projects\\alpha\\notes.txt",
            0,
        )]);

        let hits = snapshot.search(
            "projects",
            10,
            &HashMap::new(),
            &FrecencyConfig::default(),
            0,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "notes.txt");
    }

    #[test]
    fn non_matches_are_excluded() {
        let snapshot = Snapshot::new(vec![entry("notes.txt", "C:\\work\\notes.txt", 0)]);

        let hits = snapshot.search("zzz", 10, &HashMap::new(), &FrecencyConfig::default(), 0);
        assert!(hits.is_empty());
    }

    #[test]
    fn cancelled_search_returns_none() {
        let snapshot = Snapshot::new(vec![entry("notes.txt", "C:\\work\\notes.txt", 0)]);
        let cancel = AtomicBool::new(true);

        let hits = snapshot.search_with_cancel(
            "notes",
            10,
            &HashMap::new(),
            &FrecencyConfig::default(),
            0,
            Some(&cancel),
        );

        assert!(hits.is_none());
    }

    #[test]
    fn removing_an_entry_updates_the_index() {
        let mut snapshot = Snapshot::new(vec![entry("notes.txt", "C:\\work\\notes.txt", 0)]);
        let id = item_id("c:\\work\\notes.txt");

        assert!(snapshot.contains(&id));
        assert!(snapshot.remove(&id).is_some());
        assert!(!snapshot.contains(&id));
        assert!(snapshot.is_empty());
    }

    #[test]
    fn removing_an_entry_keeps_the_remaining_name_aligned() {
        let mut snapshot = Snapshot::new(vec![
            entry("alpha.txt", "C:\\work\\alpha.txt", 0),
            entry("bravo.txt", "C:\\work\\bravo.txt", 0),
        ]);
        let id = item_id("c:\\work\\alpha.txt");

        assert!(snapshot.remove(&id).is_some());

        let hits = snapshot.search("bravo", 10, &HashMap::new(), &FrecencyConfig::default(), 0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "bravo.txt");
    }

    #[test]
    fn batch_updates_are_searchable() {
        let mut snapshot = Snapshot::default();
        snapshot.insert_batch(&[
            entry("alpha.txt", "C:\\work\\alpha.txt", 0),
            entry("bravo.txt", "C:\\work\\bravo.txt", 0),
        ]);

        let hits = snapshot.search("alpha", 10, &HashMap::new(), &FrecencyConfig::default(), 0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "alpha.txt");

        snapshot.remove_batch(&[item_id("c:\\work\\alpha.txt")]);
        let hits = snapshot.search("alpha", 10, &HashMap::new(), &FrecencyConfig::default(), 0);
        assert!(hits.is_empty());
        assert_eq!(snapshot.len(), 1);
    }

    #[test]
    fn an_empty_snapshot_accepts_inserts() {
        let mut snapshot = Snapshot::default();

        snapshot.insert(entry("other.txt", "C:\\work\\other.txt", 0));
        assert_eq!(snapshot.len(), 1);
        assert!(snapshot.contains("file:c:\\work\\other.txt"));
    }
}
