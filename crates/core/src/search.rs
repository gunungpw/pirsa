//! In-memory application search with the shared frecency boost.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::matching::match_tier;
use pirsa_search::TextIndex;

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

fn build(apps: &[AppEntry], fingerprint: u64) -> AppSearch {
    let mut index = TextIndex::new();

    for (position, app) in apps.iter().enumerate() {
        index.insert(position as u32, app.name());
    }

    AppSearch { index, fingerprint }
}

/// Runs `search` against the cached index, rebuilding it when the app list
/// changed.
fn with_search<R>(apps: &[AppEntry], search: impl FnOnce(&AppSearch) -> R) -> R {
    let mut guard = cache();
    let current = fingerprint(apps);

    if guard
        .as_ref()
        .is_none_or(|index| index.fingerprint != current)
    {
        *guard = Some(build(apps, current));
    }

    guard.as_ref().map(search).unwrap()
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

    let mut hits = with_search(apps, |index| {
        let candidates = index.index.search(&needle, 4_000);
        let mut hits = Vec::with_capacity(candidates.len());

        for candidate in candidates {
            let position = candidate.slot as usize;
            let Some(app) = apps.get(position) else {
                continue;
            };

            let stats = usage.get(app.item_id()).copied().unwrap_or_default();
            let frecency_norm = frecency::normalized(&stats, now, config);
            let text_score = candidate.score.saturating_mul(10_000).min(999_999);
            let combined = match_tier(app.name_lower(), &needle) * 1_000_000
                + text_score
                + frecency::boost_points(frecency_norm, config);

            hits.push(AppHit {
                index: position,
                score: combined,
                frecency: frecency_norm,
            });
        }

        hits
    });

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
