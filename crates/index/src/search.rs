//! In-memory nucleo snapshot and ranked file search.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32String};

use pirsa_core::FileEntry;
use pirsa_core::frecency::{self, FrecencyConfig, UsageStats};

use crate::schema::EntryMeta;

struct SnapshotEntry {
    meta: EntryMeta,
    name_utf32: Utf32String,
}

/// The searchable in-memory view of the redb entries.
pub struct Snapshot {
    entries: Vec<SnapshotEntry>,
    index: HashMap<String, usize>,
}

impl Snapshot {
    #[must_use]
    pub fn new(entries: Vec<EntryMeta>) -> Self {
        let mut snapshot = Self {
            entries: Vec::with_capacity(entries.len()),
            index: HashMap::with_capacity(entries.len()),
        };

        for entry in entries {
            snapshot.insert(entry);
        }

        snapshot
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

    /// Inserts or replaces one entry.
    pub fn insert(&mut self, meta: EntryMeta) {
        let name_utf32 = Utf32String::from(meta.name.as_str());

        if let Some(&position) = self.index.get(&meta.item_id) {
            self.entries[position] = SnapshotEntry { meta, name_utf32 };
            return;
        }

        let position = self.entries.len();
        self.index.insert(meta.item_id.clone(), position);
        self.entries.push(SnapshotEntry { meta, name_utf32 });
    }

    /// Removes one entry by id.
    pub fn remove(&mut self, item_id: &str) -> Option<EntryMeta> {
        let position = self.index.remove(item_id)?;
        let removed = self.entries.swap_remove(position);

        if position < self.entries.len() {
            let moved = self.entries[position].meta.item_id.clone();
            self.index.insert(moved, position);
        }

        Some(removed.meta)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
    }

    /// Searches files and folders. Paths are ranked by a nucleo name match
    /// plus a tier bonus and a bounded, additive frecency boost.
    #[must_use]
    pub fn search<S: std::hash::BuildHasher>(
        &self,
        term: &str,
        limit: usize,
        usage: &HashMap<String, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<FileEntry> {
        let term = term.trim();
        let limit = limit.clamp(1, 5_000);

        if term.is_empty() {
            return self.empty_query(limit, usage, config, now);
        }

        let needle = term.to_lowercase();
        let pattern = Pattern::parse(term, CaseMatching::Smart, Normalization::Smart);
        let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
        let mut heap: BinaryHeap<Reverse<(u32, Reverse<String>, usize)>> =
            BinaryHeap::with_capacity(limit + 1);

        for (position, entry) in self.entries.iter().enumerate() {
            let name_score = pattern.score(entry.name_utf32.slice(..), &mut matcher);
            let tier = if name_score.is_some() {
                match_tier(&entry.meta.name, &needle)
            } else if entry.meta.path_key.contains(&needle) {
                1
            } else {
                continue;
            };

            let stats = usage.get(&entry.meta.item_id).copied().unwrap_or_default();
            let normalized = frecency::normalized(&stats, now, config);
            let score = tier * 1_000_000
                + name_score.unwrap_or(0).min(999_999)
                + frecency::boost_points(normalized, config);

            heap.push(Reverse((
                score,
                Reverse(entry.meta.item_id.clone()),
                position,
            )));
            if heap.len() > limit {
                let _ = heap.pop();
            }
        }

        let mut hits: Vec<(u32, String, usize)> = heap
            .into_iter()
            .map(|Reverse((score, Reverse(item_id), position))| (score, item_id, position))
            .collect();
        hits.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

        hits.into_iter()
            .filter_map(|(_, _, position)| {
                self.entries
                    .get(position)
                    .map(|entry| file_entry(&entry.meta))
            })
            .collect()
    }

    fn empty_query<S: std::hash::BuildHasher>(
        &self,
        limit: usize,
        usage: &HashMap<String, UsageStats, S>,
        config: &FrecencyConfig,
        now: i64,
    ) -> Vec<FileEntry> {
        let top = limit.min(config.empty_query_top_n).max(1);
        let mut used: Vec<(f64, &SnapshotEntry)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                usage
                    .get(&entry.meta.item_id)
                    .map(|stats| (frecency::raw(stats, now, config), entry))
            })
            .collect();

        used.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.meta.item_id.cmp(&right.1.meta.item_id))
        });

        let mut result: Vec<FileEntry> = used
            .into_iter()
            .take(top)
            .map(|(_, entry)| file_entry(&entry.meta))
            .collect();

        if result.len() >= top {
            return result;
        }

        let seen: HashSet<String> = result
            .iter()
            .map(|entry| entry.usage_key().to_owned())
            .collect();
        let mut rest: Vec<&SnapshotEntry> = self
            .entries
            .iter()
            .filter(|entry| !seen.contains(&entry.meta.item_id))
            .collect();
        rest.sort_by(|left, right| {
            right
                .meta
                .mtime
                .cmp(&left.meta.mtime)
                .then_with(|| right.meta.indexed_at.cmp(&left.meta.indexed_at))
                .then_with(|| left.meta.item_id.cmp(&right.meta.item_id))
        });

        for entry in rest.into_iter().take(top - result.len()) {
            result.push(file_entry(&entry.meta));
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
        meta.item_id.clone(),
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
            item_id: crate::schema::item_id(&crate::schema::path_key(&path)),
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
    fn removing_an_entry_updates_the_index() {
        let mut snapshot = Snapshot::new(vec![entry("notes.txt", "C:\\work\\notes.txt", 0)]);
        let id = crate::schema::item_id("c:\\work\\notes.txt");

        assert!(snapshot.contains(&id));
        assert!(snapshot.remove(&id).is_some());
        assert!(!snapshot.contains(&id));
        assert!(snapshot.is_empty());
    }
}
