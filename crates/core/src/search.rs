//! In-memory application search with the shared frecency boost.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use pirsa_config::util;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;
use pirsa_rank::matching::{combined_score, match_tier, top_k};
use pirsa_search::{Candidate, TextIndex};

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

/// An in-memory text index over the current app list.
struct AppSearch {
    index: TextIndex,
    fingerprint: u64,
}

static APP_SEARCH: OnceLock<Mutex<Option<Arc<AppSearch>>>> = OnceLock::new();

fn cache() -> std::sync::MutexGuard<'static, Option<Arc<AppSearch>>> {
    util::lock_recover(APP_SEARCH.get_or_init(|| Mutex::new(None)))
}

/// Cheap identity of the app list for cache purposes. The caller passes a
/// generation that changes whenever the list is replaced, so the full
/// per-app hash on every keystroke is unnecessary; slice identity plus a
/// few sampled ids guard against unrelated lists sharing a generation.
fn fingerprint(apps: &[AppEntry], generation: u64) -> u64 {
    let mut hasher = DefaultHasher::new();

    generation.hash(&mut hasher);
    apps.len().hash(&mut hasher);
    (apps.as_ptr() as usize).hash(&mut hasher);
    for position in [0, apps.len() / 2, apps.len().saturating_sub(1)] {
        if let Some(app) = apps.get(position) {
            app.item_id().hash(&mut hasher);
        }
    }

    hasher.finish()
}

fn build(apps: &[AppEntry], fingerprint: u64) -> AppSearch {
    let mut index = TextIndex::new();

    for (position, app) in apps.iter().enumerate() {
        index.insert_with_lowercase(position as u32, app.name(), app.name_lower());
    }

    AppSearch { index, fingerprint }
}

/// Returns the cached index for this app list, rebuilding it when the list
/// changed. The returned `Arc` is used after the lock is released, so
/// searching never blocks on the cache mutex.
fn cached_index(apps: &[AppEntry], generation: u64) -> Arc<AppSearch> {
    let current = fingerprint(apps, generation);
    let mut guard = cache();

    if let Some(cached) = guard.as_ref().filter(|index| index.fingerprint == current) {
        return Arc::clone(cached);
    }

    let built = Arc::new(build(apps, current));
    *guard = Some(Arc::clone(&built));
    built
}

/// Apps whose alphanumeric name contains the query's alphanumeric
/// characters as a subsequence ("letters in order"), at the lowest text
/// score. Only used when the indexed phases found nothing.
fn subsequence_candidates(apps: &[AppEntry], needle: &str) -> Vec<Candidate> {
    let wanted: Vec<char> = needle.chars().filter(|c| c.is_alphanumeric()).collect();

    if wanted.is_empty() {
        return Vec::new();
    }

    apps.iter()
        .enumerate()
        .filter(|(_, app)| {
            is_subsequence(
                &wanted,
                app.name_lower()
                    .chars()
                    .filter(|character| character.is_alphanumeric()),
            )
        })
        .map(|(position, _)| Candidate {
            slot: position as u32,
            score: 1,
        })
        .collect()
}

/// Whether every wanted character occurs in order in the haystack.
fn is_subsequence(needle: &[char], haystack: impl Iterator<Item = char>) -> bool {
    let mut rest = haystack;
    needle.iter().all(|want| rest.by_ref().any(|c| c == *want))
}

/// Ranks applications for a query.
///
/// An empty query orders everything by raw frecency and then by the original
/// Start Menu order. A non-empty query matches through an in-memory text
/// index, adds a match-tier bonus, and finally a bounded frecency boost. The
/// tier gap is larger than the maximum boost, so an exact match always beats
/// a weaker match with more usage.
#[must_use]
pub fn rank_apps<S: std::hash::BuildHasher>(
    apps: &[AppEntry],
    query_text: &str,
    usage: &HashMap<ItemId, UsageStats, S>,
    config: &FrecencyConfig,
    generation: u64,
    limit: usize,
) -> Vec<AppHit> {
    if apps.is_empty() {
        return Vec::new();
    }

    let now = util::now_secs();
    let term = query_text.trim();
    let limit = limit.max(1);

    if term.is_empty() {
        let limit = limit.min(config.empty_query_top_n);
        // (raw, normalized, position): one usage lookup per app, then
        // top-K selection instead of sorting the whole list.
        let hits: Vec<(f64, f64, usize)> = apps
            .iter()
            .enumerate()
            .map(|(position, app)| {
                let stats = usage.get(app.item_id()).copied().unwrap_or_default();
                (
                    frecency::raw(&stats, now, config),
                    frecency::normalized(&stats, now, config),
                    position,
                )
            })
            .collect();

        let order = |left: &(f64, f64, usize), right: &(f64, f64, usize)| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.2.cmp(&right.2))
        };
        let hits = top_k(hits, limit, order);

        return hits
            .into_iter()
            .map(|(_, normalized, position)| AppHit {
                index: position,
                // No tier/text match exists for an empty query, so the
                // score is the frecency boost alone (tier 0, text 0 in
                // `combined_score` terms) — comparable in meaning to
                // non-empty scores, unlike the scan position. Ordering
                // above is by raw frecency; the boost saturates at the
                // clamp, so vec order remains authoritative.
                score: frecency::boost_points(normalized, config),
                frecency: normalized,
            })
            .collect();
    }

    let needle = term.to_lowercase();

    let hits = {
        let search = cached_index(apps, generation);
        let mut candidates = search.index.search(&needle, 4_000);

        // Letters-in-order fallback for queries no single token matches,
        // such as "vscode" for "Visual Studio Code": a linear scan is fine
        // at app-list sizes and only runs when the index found nothing.
        if candidates.is_empty() {
            candidates = subsequence_candidates(apps, &needle);
        }
        let mut hits = Vec::with_capacity(candidates.len());

        for candidate in candidates {
            let position = candidate.slot as usize;
            let Some(app) = apps.get(position) else {
                continue;
            };

            let stats = usage.get(app.item_id()).copied().unwrap_or_default();
            let frecency_norm = frecency::normalized(&stats, now, config);
            let combined = combined_score(
                match_tier(app.name_lower(), &needle),
                candidate.score,
                frecency::boost_points(frecency_norm, config),
            );

            hits.push(AppHit {
                index: position,
                score: combined,
                frecency: frecency_norm,
            });
        }

        hits
    };

    let order = |left: &AppHit, right: &AppHit| {
        right.score.cmp(&left.score).then_with(|| {
            apps[left.index]
                .search_key()
                .cmp(apps[right.index].search_key())
        })
    };
    top_k(hits, limit, order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LaunchTarget;
    use pirsa_rank::ids::app_item_id;

    fn app(name: &str) -> AppEntry {
        AppEntry::new(name.to_owned(), LaunchTarget::Shell(format!("test:{name}")))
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
        let now = util::now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("alpha"), usage(3, now));
        stats.insert(app_item_id("bravo"), usage(30, now));

        let config = FrecencyConfig::default();
        let hits = rank_apps(&apps, "", &stats, &config, 1, usize::MAX);

        assert_eq!(
            hits.iter()
                .map(|hit| apps[hit.index].search_key())
                .collect::<Vec<_>>(),
            ["bravo", "alpha", "charlie"]
        );
        // Empty-query scores are the frecency boost alone (tier 0,
        // text 0), never the scan position.
        for hit in &hits {
            assert_eq!(hit.score, frecency::boost_points(hit.frecency, &config));
        }
        assert_eq!(hits[2].score, 0, "never-launched apps score zero");
    }

    #[test]
    fn exact_match_beats_a_heavily_used_prefix() {
        let apps = [app("Reports"), app("Reports 2025")];
        let now = util::now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("reports 2025"), usage(1_000_000, now));

        let hits = rank_apps(&apps, "reports", &stats, &FrecencyConfig::default(), 2, 10);

        assert_eq!(apps[hits[0].index].search_key(), "reports");
    }

    #[test]
    fn frecency_breaks_ties_within_a_tier() {
        let apps = [app("Alpha A"), app("Alpha B")];
        let now = util::now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("alpha b"), usage(50, now));

        let hits = rank_apps(&apps, "alpha", &stats, &FrecencyConfig::default(), 3, 10);

        assert_eq!(apps[hits[0].index].search_key(), "alpha b");
    }

    #[test]
    fn substring_query_finds_the_app() {
        let apps = [app("TaskSlinger"), app("Calculator")];

        let hits = rank_apps(
            &apps,
            "slinger",
            &HashMap::new(),
            &FrecencyConfig::default(),
            5,
            10,
        );

        assert_eq!(hits.len(), 1);
        assert_eq!(apps[hits[0].index].search_key(), "taskslinger");
    }
    #[test]
    fn acronym_and_letter_sequence_queries_find_the_app() {
        let apps = [app("Visual Studio Code"), app("Calculator")];

        for query in ["vsc", "vscode"] {
            let hits = rank_apps(
                &apps,
                query,
                &HashMap::new(),
                &FrecencyConfig::default(),
                9,
                10,
            );
            assert_eq!(hits.len(), 1, "{query} should find exactly one app");
            assert_eq!(apps[hits[0].index].search_key(), "visual studio code");
        }
    }

    #[test]
    fn non_matches_are_excluded() {
        let apps = [app("Alpha"), app("Bravo")];

        let hits = rank_apps(
            &apps,
            "zzz",
            &HashMap::new(),
            &FrecencyConfig::default(),
            4,
            10,
        );

        assert!(hits.is_empty());
    }
}
