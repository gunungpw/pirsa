//! In-memory nucleo snapshot and ranked file search.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32String};

use pirsa_core::FileEntry;
use pirsa_core::frecency::{self, FrecencyConfig, UsageStats};

use crate::schema::EntryMeta;

type Ranked = (u32, Reverse<Arc<str>>, usize);
type Hit = (u32, Arc<str>, usize);

/// The searchable in-memory view of the redb entries.
///
/// Entries and their nucleo names live in parallel vectors so loading the
/// index does not allocate a second copy of every entry just to wrap it.
#[derive(Default)]
pub struct Snapshot {
    entries: Vec<EntryMeta>,
    names: Vec<Utf32String>,
    index: HashMap<Arc<str>, usize>,
}

impl Snapshot {
    #[must_use]
    pub fn new(entries: Vec<EntryMeta>) -> Self {
        let mut index = HashMap::with_capacity(entries.len());
        let mut names = Vec::with_capacity(entries.len());

        for (position, entry) in entries.iter().enumerate() {
            index.insert(Arc::clone(&entry.item_id), position);
            names.push(Utf32String::from(entry.name.as_str()));
        }

        Self {
            entries,
            names,
            index,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, item_id: &str) -> bool {
        self.index.contains_key(item_id)
    }

    /// Returns the display path for a file item id, if it is indexed.
    #[must_use]
    pub fn display_for(&self, item_id: &str) -> Option<&str> {
        let position = *self.index.get(item_id)?;
        self.entries
            .get(position)
            .map(|entry| entry.display.as_str())
    }

    /// Inserts or replaces one entry.
    pub fn insert(&mut self, meta: EntryMeta) {
        let name = Utf32String::from(meta.name.as_str());

        if let Some(&position) = self.index.get(&*meta.item_id) {
            let old_id = Arc::clone(&self.entries[position].item_id);
            self.entries[position] = meta;
            self.names[position] = name;
            self.index.remove(&*old_id);
            self.index
                .insert(Arc::clone(&self.entries[position].item_id), position);
            return;
        }

        let position = self.entries.len();
        self.index.insert(Arc::clone(&meta.item_id), position);
        self.entries.push(meta);
        self.names.push(name);
    }

    /// Removes one entry by id.
    pub fn remove(&mut self, item_id: &str) -> Option<EntryMeta> {
        let position = self.index.remove(item_id)?;
        let removed = self.entries.swap_remove(position);
        let _ = self.names.swap_remove(position);

        if position < self.entries.len() {
            let moved = Arc::clone(&self.entries[position].item_id);
            self.index.insert(moved, position);
        }

        Some(removed)
    }

    /// Searches files and folders. Paths are ranked by a nucleo name match
    /// plus a tier bonus and a bounded, additive frecency boost.
    #[allow(dead_code)] // cancellable variant is used by the worker
    #[must_use]
    pub fn search<S: std::hash::BuildHasher>(
        &self,
        term: &str,
        limit: usize,
        usage: &HashMap<String, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<FileEntry> {
        self.search_with_cancel(term, limit, usage, config, now, None)
            .unwrap_or_default()
    }

    /// Search variant that aborts early when the cancellation flag is set.
    pub fn search_with_cancel<S: std::hash::BuildHasher>(
        &self,
        term: &str,
        limit: usize,
        usage: &HashMap<String, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<FileEntry>> {
        let term = term.trim();
        let limit = limit.clamp(1, 5_000);

        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return None;
        }

        if term.is_empty() {
            return Some(self.empty_query(limit, usage, config, now));
        }

        let needle = term.to_lowercase();
        let pattern = Pattern::parse(term, CaseMatching::Smart, Normalization::Smart);
        let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
        let mut heap: BinaryHeap<Reverse<Ranked>> = BinaryHeap::with_capacity(limit + 1);

        for (position, entry) in self.entries.iter().enumerate() {
            if position % 1_024 == 0 && cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return None;
            }

            let name_score = pattern.score(self.names[position].slice(..), &mut matcher);
            let tier = if name_score.is_some() {
                match_tier(&entry.name, &needle)
            } else if entry.path_key.contains(&needle) {
                1
            } else {
                continue;
            };

            let stats = usage.get(&*entry.item_id).copied().unwrap_or_default();
            let normalized = frecency::normalized(&stats, now, config);
            let score = tier * 1_000_000
                + name_score.unwrap_or(0).min(999_999)
                + frecency::boost_points(normalized, config);

            heap.push(Reverse((
                score,
                Reverse(Arc::clone(&entry.item_id)),
                position,
            )));
            if heap.len() > limit {
                let _ = heap.pop();
            }
        }

        let mut hits: Vec<Hit> = heap
            .into_iter()
            .map(|Reverse((score, Reverse(item_id), position))| (score, item_id, position))
            .collect();
        hits.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

        Some(
            hits.into_iter()
                .filter_map(|(_, _, position)| self.entries.get(position).map(file_entry))
                .collect(),
        )
    }

    fn empty_query<S: std::hash::BuildHasher>(
        &self,
        limit: usize,
        usage: &HashMap<String, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<FileEntry> {
        let top = limit.min(config.empty_query_top_n).max(1);
        let mut used: Vec<(f64, &EntryMeta)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                usage
                    .get(&*entry.item_id)
                    .map(|stats| (frecency::raw(stats, now, config), entry))
            })
            .collect();

        used.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.item_id.cmp(&right.1.item_id))
        });

        let mut result: Vec<FileEntry> = used
            .into_iter()
            .take(top)
            .map(|(_, entry)| file_entry(entry))
            .collect();

        if result.len() >= top {
            return result;
        }

        let seen: HashSet<String> = result
            .iter()
            .map(|entry| entry.usage_key().to_owned())
            .collect();
        let mut rest: Vec<&EntryMeta> = self
            .entries
            .iter()
            .filter(|entry| !seen.contains(&*entry.item_id))
            .collect();
        rest.sort_by(|left, right| {
            right
                .mtime
                .cmp(&left.mtime)
                .then_with(|| right.indexed_at.cmp(&left.indexed_at))
                .then_with(|| left.item_id.cmp(&right.item_id))
        });

        for entry in rest.into_iter().take(top - result.len()) {
            result.push(file_entry(entry));
        }

        result
    }
}

fn file_entry(meta: &EntryMeta) -> FileEntry {
    FileEntry::new(
        PathBuf::from(&meta.display),
        meta.name.clone(),
        meta.is_dir,
        meta.size,
        meta.mtime.max(0) as u64,
        meta.item_id.to_string(),
    )
}

fn match_tier(name: &str, needle: &str) -> u32 {
    let name = name.to_lowercase();

    if name == needle {
        5
    } else if name.starts_with(needle) {
        4
    } else if name
        .split(|character: char| !character.is_alphanumeric())
        .any(|part| part.starts_with(needle))
    {
        3
    } else if name.contains(needle) {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, path: &str, mtime: i64) -> EntryMeta {
        let path = PathBuf::from(path);
        EntryMeta {
            item_id: crate::schema::item_id(&crate::schema::path_key(&path)).into(),
            display: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            path_key: crate::schema::path_key(&path),
            is_dir: false,
            mtime,
            size: 0,
            indexed_at: 0,
        }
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
        usage_map.insert(crate::schema::item_id("c:\\work\\alpha.txt"), usage(3, now));
        usage_map.insert(
            crate::schema::item_id("c:\\work\\charlie.txt"),
            usage(30, now),
        );

        let hits = snapshot.search("", 10, &usage_map, &FrecencyConfig::default(), now);
        assert_eq!(hits[0].name(), "charlie.txt");
        assert_eq!(hits[1].name(), "alpha.txt");
        assert_eq!(hits[2].name(), "bravo.txt");
    }

    #[test]
    fn exact_match_beats_heavy_usage_on_a_prefix() {
        let snapshot = Snapshot::new(vec![
            entry("reports", "C:\\work\\reports", 0),
            entry("reports-2025", "C:\\work\\reports-2025", 0),
        ]);
        let now = 10_000_000;
        let mut usage_map = HashMap::new();
        usage_map.insert(
            crate::schema::item_id("c:\\work\\reports-2025"),
            usage(1_000_000, now),
        );

        let hits = snapshot.search("reports", 10, &usage_map, &FrecencyConfig::default(), now);
        assert_eq!(hits[0].name(), "reports");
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
        assert_eq!(hits[0].name(), "notes.txt");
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
        let id = crate::schema::item_id("c:\\work\\notes.txt");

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
        let id = crate::schema::item_id("c:\\work\\alpha.txt");

        assert!(snapshot.remove(&id).is_some());

        let hits = snapshot.search("bravo", 10, &HashMap::new(), &FrecencyConfig::default(), 0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name(), "bravo.txt");
    }

    #[test]
    fn an_empty_snapshot_accepts_inserts() {
        let mut snapshot = Snapshot::default();

        snapshot.insert(entry("other.txt", "C:\\work\\other.txt", 0));
        assert_eq!(snapshot.len(), 1);
        assert!(snapshot.contains("file:c:\\work\\other.txt"));
    }
}
