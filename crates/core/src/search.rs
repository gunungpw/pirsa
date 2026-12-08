//! Tantivy-based application search with the shared frecency boost.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, FuzzyTermQuery, Occur, Query, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, STORED, STRING, Schema, TEXT, Value};
use tantivy::{Index, IndexReader, ReloadPolicy, Term, doc};

use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::matching::match_tier;

use crate::model::AppEntry;

/// One ranked application.
#[derive(Debug, Clone, PartialEq)]
pub struct AppHit {
    /// Position of the app in the ranked slice.
    pub index: usize,
    /// Final combined score.
    pub score: u32,
    /// Normalized frecency in [0, 1].
    pub frecency: f64,
}

/// An in-memory Tantivy index over the current app list.
struct AppSearch {
    reader: IndexReader,
    name: Field,
    item_id: Field,
    /// App position by search key.
    positions: HashMap<String, usize>,
    fingerprint: u64,
}

static APP_SEARCH: OnceLock<Mutex<Option<AppSearch>>> = OnceLock::new();

fn cache() -> MutexGuard<'static, Option<AppSearch>> {
    APP_SEARCH
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn fingerprint(apps: &[AppEntry]) -> u64 {
    let mut hasher = DefaultHasher::new();

    for (position, app) in apps.iter().enumerate() {
        position.hash(&mut hasher);
        app.search_key().hash(&mut hasher);
        app.name().hash(&mut hasher);
    }

    hasher.finish()
}

fn build(apps: &[AppEntry], fingerprint: u64) -> Option<AppSearch> {
    let mut schema = Schema::builder();
    let item_id = schema.add_text_field("item_id", STRING | STORED);
    let name = schema.add_text_field("name", TEXT);
    let schema = schema.build();
    let index = Index::create_in_ram(schema);
    let mut writer = index.writer(15_000_000).ok()?;

    for app in apps {
        writer
            .add_document(doc!(item_id => app.search_key(), name => app.name()))
            .ok()?;
    }

    writer.commit().ok()?;

    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .ok()?;
    let positions = apps
        .iter()
        .enumerate()
        .map(|(position, app)| (app.search_key().to_owned(), position))
        .collect();

    Some(AppSearch {
        reader,
        name,
        item_id,
        positions,
        fingerprint,
    })
}

/// Runs `search` against the cached index, rebuilding it when the app list
/// changed.
fn with_search<R>(apps: &[AppEntry], search: impl FnOnce(&AppSearch) -> R) -> Option<R> {
    let mut guard = cache();
    let current = fingerprint(apps);

    if guard
        .as_ref()
        .is_none_or(|index| index.fingerprint != current)
    {
        *guard = build(apps, current);
    }

    guard.as_ref().map(search)
}

/// Builds the launcher query: every whitespace-separated word must match the
/// name as an exact token, a prefix, or a one-edit prefix.
fn query(index: &AppSearch, needle: &str) -> Option<BooleanQuery> {
    let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();

    for word in crate::text::words(needle) {
        let term = Term::from_field_text(index.name, word);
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

        clauses.push((Occur::Must, Box::new(BooleanQuery::new(alternatives))));
    }

    (!clauses.is_empty()).then(|| BooleanQuery::new(clauses))
}

/// Ranks applications for a query.
///
/// An empty query orders everything by raw frecency and then by the original
/// Start Menu order. A non-empty query matches through an in-memory Tantivy
/// index, adds a match-tier bonus, and finally a bounded frecency boost. The
/// tier gap is larger than the maximum boost, so an exact match always beats
/// a weaker match with more usage.
#[must_use]
pub fn rank_apps<S: std::hash::BuildHasher>(
    apps: &[AppEntry],
    query_text: &str,
    usage: &HashMap<String, UsageStats, S>,
    config: &FrecencyConfig,
    limit: usize,
) -> Vec<AppHit> {
    if apps.is_empty() {
        return Vec::new();
    }

    let now = now_secs();
    let term = query_text.trim();
    let limit = limit.max(1);

    if term.is_empty() {
        let limit = limit.min(config.empty_query_top_n);
        let mut hits: Vec<(f64, usize)> = apps
            .iter()
            .enumerate()
            .map(|(position, app)| {
                let stats = usage.get(app.item_id()).copied().unwrap_or_default();
                (frecency::raw(&stats, now, config), position)
            })
            .collect();

        hits.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        hits.truncate(limit);

        return hits
            .into_iter()
            .map(|(_, position)| {
                let stats = usage
                    .get(apps[position].item_id())
                    .copied()
                    .unwrap_or_default();
                AppHit {
                    index: position,
                    score: u32::try_from(position).unwrap_or(u32::MAX),
                    frecency: frecency::normalized(&stats, now, config),
                }
            })
            .collect();
    }

    let needle = term.to_lowercase();

    let Some(mut hits) = with_search(apps, |index| {
        let Some(query) = query(index, &needle) else {
            return Vec::new();
        };
        let searcher = index.reader.searcher();
        let Ok(top) = searcher.search(&query, &TopDocs::with_limit(apps.len()).order_by_score())
        else {
            return Vec::new();
        };
        let mut hits = Vec::new();

        for (score, address) in top {
            let Ok(document) = searcher.doc::<tantivy::TantivyDocument>(address) else {
                continue;
            };
            let Some(key) = document
                .get_first(index.item_id)
                .and_then(|value| value.as_str())
            else {
                continue;
            };
            let Some(&position) = index.positions.get(key) else {
                continue;
            };

            let stats = usage
                .get(apps[position].item_id())
                .copied()
                .unwrap_or_default();
            let frecency_norm = frecency::normalized(&stats, now, config);
            let text_score = (score * 10_000.0).round().min(999_999.0) as u32;
            let combined = match_tier(apps[position].name_lower(), &needle) * 1_000_000
                + text_score
                + frecency::boost_points(frecency_norm, config);

            hits.push(AppHit {
                index: position,
                score: combined,
                frecency: frecency_norm,
            });
        }

        hits
    }) else {
        return Vec::new();
    };

    hits.sort_by(|left, right| {
        right.score.cmp(&left.score).then_with(|| {
            apps[left.index]
                .search_key()
                .cmp(apps[right.index].search_key())
        })
    });
    hits.truncate(limit);
    hits
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LaunchTarget;
    use pirsa_rank::ids::app_item_id;

    fn app(name: &str) -> AppEntry {
        AppEntry::new(
            name.to_owned(),
            "Start Menu".to_owned(),
            LaunchTarget::Shell(format!("test:{name}")),
        )
    }

    fn usage(count: u32, last_used: i64) -> UsageStats {
        UsageStats {
            launch_count: count,
            first_seen: last_used,
            last_used,
        }
    }

    #[test]
    fn empty_query_orders_by_frecency_then_app_order() {
        let apps = [app("Alpha"), app("Bravo"), app("Charlie")];
        let now = now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("alpha"), usage(3, now));
        stats.insert(app_item_id("bravo"), usage(30, now));

        let hits = rank_apps(&apps, "", &stats, &FrecencyConfig::default(), usize::MAX);

        assert_eq!(
            hits.iter()
                .map(|hit| apps[hit.index].search_key())
                .collect::<Vec<_>>(),
            ["bravo", "alpha", "charlie"]
        );
    }

    #[test]
    fn exact_match_beats_a_heavily_used_prefix() {
        let apps = [app("Reports"), app("Reports 2025")];
        let now = now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("reports 2025"), usage(1_000_000, now));

        let hits = rank_apps(&apps, "reports", &stats, &FrecencyConfig::default(), 10);

        assert_eq!(apps[hits[0].index].search_key(), "reports");
    }

    #[test]
    fn frecency_breaks_ties_within_a_tier() {
        let apps = [app("Alpha A"), app("Alpha B")];
        let now = now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("alpha b"), usage(50, now));

        let hits = rank_apps(&apps, "alpha", &stats, &FrecencyConfig::default(), 10);

        assert_eq!(apps[hits[0].index].search_key(), "alpha b");
    }

    #[test]
    fn non_matches_are_excluded() {
        let apps = [app("Alpha"), app("Bravo")];

        let hits = rank_apps(
            &apps,
            "zzz",
            &HashMap::new(),
            &FrecencyConfig::default(),
            10,
        );

        assert!(hits.is_empty());
    }
}
