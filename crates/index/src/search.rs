//! In-memory Tantivy snapshot and ranked file search.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, FuzzyTermQuery, Occur, Query, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, STORED, STRING, Schema, TEXT, Value};
use tantivy::{Index, IndexReader, ReloadPolicy, Term, doc};

use pirsa_core::FileEntry;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::matching::match_tier;

use pirsa_store::EntryMeta;

type Hit = (u32, Arc<str>, usize);
type HeapEntry = Reverse<(u32, Reverse<Arc<str>>, usize)>;

/// The searchable in-memory view of the stored entries.
///
/// Entries live in a vector with an id index; the Tantivy index used for
/// matching is rebuilt lazily after a mutation and cached until the next one.
#[derive(Default)]
pub struct Snapshot {
    entries: Vec<EntryMeta>,
    index: HashMap<Arc<str>, usize>,
    revision: u64,
    cache: Mutex<Option<Cache>>,
}

struct Cache {
    revision: u64,
    reader: IndexReader,
    name: Field,
    path: Field,
    item_id: Field,
}

impl Snapshot {
    #[must_use]
    pub fn new(entries: Vec<EntryMeta>) -> Self {
        let index = entries
            .iter()
            .enumerate()
            .map(|(position, entry)| (Arc::clone(&entry.item_id), position))
            .collect();

        Self {
            entries,
            index,
            revision: 0,
            cache: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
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
        if let Some(&position) = self.index.get(&*meta.item_id) {
            let old_id = Arc::clone(&self.entries[position].item_id);
            self.entries[position] = meta;
            self.index.remove(&*old_id);
            self.index
                .insert(Arc::clone(&self.entries[position].item_id), position);
        } else {
            let position = self.entries.len();
            self.index.insert(Arc::clone(&meta.item_id), position);
            self.entries.push(meta);
        }

        self.revision = self.revision.wrapping_add(1);
    }

    /// Removes one entry by id.
    pub fn remove(&mut self, item_id: &str) -> Option<EntryMeta> {
        let position = self.index.remove(item_id)?;
        let removed = self.entries.swap_remove(position);

        if position < self.entries.len() {
            let moved = Arc::clone(&self.entries[position].item_id);
            self.index.insert(moved, position);
        }

        self.revision = self.revision.wrapping_add(1);

        Some(removed)
    }

    /// Searches files and folders. Names are matched by a Tantivy query, then
    /// ranked by a tier bonus and a bounded, additive frecency boost.
    #[must_use]
    #[cfg(test)] // the worker uses the cancellable variant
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
        let mut guard = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        if guard
            .as_ref()
            .is_none_or(|cache| cache.revision != self.revision)
        {
            *guard = self.build_cache();
        }

        let cache = guard.as_ref()?;
        let query = cache.query(&needle)?;
        let searcher = cache.reader.searcher();
        let top = searcher
            .search(
                &query,
                &TopDocs::with_limit(self.entries.len()).order_by_score(),
            )
            .ok()?;
        let mut heap: BinaryHeap<HeapEntry> = BinaryHeap::with_capacity(limit + 1);

        for (text_score, address) in top {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return None;
            }

            let Ok(document) = searcher.doc::<tantivy::TantivyDocument>(address) else {
                continue;
            };
            let Some(id) = document
                .get_first(cache.item_id)
                .and_then(|value| value.as_str())
            else {
                continue;
            };
            let Some(&position) = self.index.get(id) else {
                continue;
            };

            let entry = &self.entries[position];
            let stats = usage.get(&*entry.item_id).copied().unwrap_or_default();
            let normalized = frecency::normalized(&stats, now, config);
            let score = match_tier(&entry.name.to_lowercase(), &needle) * 1_000_000
                + (text_score * 10_000.0).round().min(999_999.0) as u32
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

    fn build_cache(&self) -> Option<Cache> {
        let mut builder = Schema::builder();
        let item_id = builder.add_text_field("item_id", STRING | STORED);
        let name = builder.add_text_field("name", TEXT);
        let path = builder.add_text_field("path", TEXT);
        let schema = builder.build();
        let index = Index::create_in_ram(schema);
        let mut writer = index.writer(15_000_000).ok()?;

        for entry in &self.entries {
            writer
                .add_document(doc!(
                    item_id => entry.item_id.to_string(),
                    name => entry.name.clone(),
                    path => entry.path_key.clone(),
                ))
                .ok()?;
        }

        writer.commit().ok()?;

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .ok()?;

        Some(Cache {
            revision: self.revision,
            reader,
            name,
            path,
            item_id,
        })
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

impl Cache {
    /// Every word must match the name, or every word must match the path.
    fn query(&self, needle: &str) -> Option<BooleanQuery> {
        let words = pirsa_core::text::words(needle);

        if words.is_empty() {
            return None;
        }

        let name = Self::field_query(self.name, &words);
        let path = Self::field_query(self.path, &words);

        Some(BooleanQuery::new(vec![
            (Occur::Should, Box::new(name) as Box<dyn Query>),
            (Occur::Should, Box::new(path)),
        ]))
    }

    fn field_query(field: Field, words: &[&str]) -> BooleanQuery {
        let clauses: Vec<(Occur, Box<dyn Query>)> = words
            .iter()
            .map(|word| {
                let term = Term::from_field_text(field, word);
                let alternatives: Vec<(Occur, Box<dyn Query>)> = vec![
                    (
                        Occur::Should,
                        Box::new(TermQuery::new(term.clone(), IndexRecordOption::WithFreqs)),
                    ),
                    (
                        Occur::Should,
                        Box::new(FuzzyTermQuery::new_prefix(term.clone(), 0, true)),
                    ),
                    (
                        Occur::Should,
                        Box::new(FuzzyTermQuery::new_prefix(term, 1, true)),
                    ),
                ];

                (
                    Occur::Must,
                    Box::new(BooleanQuery::new(alternatives)) as Box<dyn Query>,
                )
            })
            .collect();

        BooleanQuery::new(clauses)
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

#[cfg(test)]
mod tests {
    use super::*;
    use pirsa_rank::ids::{file_item_id as item_id, path_key};

    fn entry(name: &str, path: &str, mtime: i64) -> EntryMeta {
        let path = PathBuf::from(path);
        EntryMeta {
            item_id: item_id(&path_key(&path)).into(),
            display: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            path_key: path_key(&path),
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
        usage_map.insert(item_id("c:\\work\\alpha.txt"), usage(3, now));
        usage_map.insert(item_id("c:\\work\\charlie.txt"), usage(30, now));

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
        usage_map.insert(item_id("c:\\work\\reports-2025"), usage(1_000_000, now));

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
