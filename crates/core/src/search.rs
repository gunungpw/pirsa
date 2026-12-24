//! In-memory application search with the shared frecency boost.

use std::collections::HashMap;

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

/// An in-memory text index over one app list, built once per scan.
///
/// Owning the index (instead of a process-global fingerprint cache)
/// removes the stale-index risk entirely: the list and its index are
/// created together in `apply_scan`, so a reused generation, a recycled
/// slice pointer, or sampled ids can never match the wrong list, and
/// no lock is held while building.
#[derive(Debug, Default)]
pub struct AppIndex {
    index: TextIndex,
}

impl AppIndex {
    /// Builds the text index for `apps` (slot = position in the slice).
    #[must_use]
    pub fn new(apps: &[AppEntry]) -> Self {
        let mut index = TextIndex::new();
        for (position, app) in apps.iter().enumerate() {
            index.insert_with_lowercase(position as u32, app.name(), app.name_lower());
        }
        Self { index }
    }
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
    app_index: &AppIndex,
    query_text: &str,
    usage: &HashMap<ItemId, UsageStats, S>,
    config: &FrecencyConfig,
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
        let mut candidates = app_index.index.search(&needle, 4_000);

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
        let hits = rank_apps(
            &apps,
            &AppIndex::new(&apps),
            "",
            &stats,
            &config,
            usize::MAX,
        );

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

        let hits = rank_apps(
            &apps,
            &AppIndex::new(&apps),
            "reports",
            &stats,
            &FrecencyConfig::default(),
            10,
        );

        assert_eq!(apps[hits[0].index].search_key(), "reports");
    }

    #[test]
    fn frecency_breaks_ties_within_a_tier() {
        let apps = [app("Alpha A"), app("Alpha B")];
        let now = util::now_secs();
        let mut stats = HashMap::new();
        stats.insert(app_item_id("alpha b"), usage(50, now));

        let hits = rank_apps(
            &apps,
            &AppIndex::new(&apps),
            "alpha",
            &stats,
            &FrecencyConfig::default(),
            10,
        );

        assert_eq!(apps[hits[0].index].search_key(), "alpha b");
    }

    #[test]
    fn substring_query_finds_the_app() {
        let apps = [app("TaskSlinger"), app("Calculator")];

        let hits = rank_apps(
            &apps,
            &AppIndex::new(&apps),
            "slinger",
            &HashMap::new(),
            &FrecencyConfig::default(),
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
                &AppIndex::new(&apps),
                query,
                &HashMap::new(),
                &FrecencyConfig::default(),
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
            &AppIndex::new(&apps),
            "zzz",
            &HashMap::new(),
            &FrecencyConfig::default(),
            10,
        );

        assert!(hits.is_empty());
    }
}
