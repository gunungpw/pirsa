//! Nucleo-based application search with the shared frecency boost.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};

use crate::frecency::{self, FrecencyConfig, UsageStats};
use crate::model::AppEntry;

/// One ranked application.
#[derive(Debug, Clone, PartialEq)]
pub struct AppHit {
    /// Stable search key, also the suffix of the usage item id.
    pub key: String,
    /// Final combined score.
    pub score: u32,
    /// Normalized frecency in [0, 1].
    pub frecency: f64,
}

/// Ranks applications for a query.
///
/// An empty query orders everything by raw frecency and then by the original
/// Start Menu order. A non-empty query matches with nucleo, adds a match-tier
/// bonus, and finally a bounded frecency boost. The tier gap is larger than
/// the maximum boost, so an exact match always beats a weaker match with more
/// usage.
#[must_use]
pub fn rank_apps<S: std::hash::BuildHasher>(
    apps: &[AppEntry],
    query: &str,
    usage: &HashMap<String, UsageStats, S>,
    config: &FrecencyConfig,
    limit: usize,
) -> Vec<AppHit> {
    let now = now_secs();
    let term = query.trim();
    let limit = limit.max(1);

    if term.is_empty() {
        let mut hits: Vec<(f64, usize, AppHit)> = apps
            .iter()
            .enumerate()
            .map(|(position, app)| {
                let stats = usage
                    .get(&item_id(app.search_key()))
                    .copied()
                    .unwrap_or_default();
                let raw = frecency::raw(&stats, now, config);
                (
                    raw,
                    position,
                    AppHit {
                        key: app.search_key().to_owned(),
                        score: u32::try_from(position).unwrap_or(u32::MAX),
                        frecency: frecency::normalized(&stats, now, config),
                    },
                )
            })
            .collect();

        hits.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        hits.truncate(limit.min(config.empty_query_top_n));

        return hits.into_iter().map(|(_, _, hit)| hit).collect();
    }

    let needle = term.to_lowercase();
    let pattern = Pattern::parse(term, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
    let mut buffer = Vec::new();
    let mut hits = Vec::new();

    for app in apps {
        let name = app.name();
        let Some(nucleo_score) = pattern.score(Utf32Str::new(name, &mut buffer), &mut matcher)
        else {
            continue;
        };

        let stats = usage
            .get(&item_id(app.search_key()))
            .copied()
            .unwrap_or_default();
        let frecency_norm = frecency::normalized(&stats, now, config);
        let score = match_tier(name, &needle) * 1_000_000
            + nucleo_score.min(999_999)
            + frecency::boost_points(frecency_norm, config);

        hits.push(AppHit {
            key: app.search_key().to_owned(),
            score,
            frecency: frecency_norm,
        });
    }

    hits.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.key.cmp(&right.key))
    });
    hits.truncate(limit);
    hits
}

/// Stable usage item id for an application.
#[must_use]
pub fn item_id(key: &str) -> String {
    format!("app:{key}")
}

/// Match strength tier for a display name. Higher is better.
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

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LaunchTarget;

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
        stats.insert(item_id("alpha"), usage(3, now));
        stats.insert(item_id("bravo"), usage(30, now));

        let hits = rank_apps(&apps, "", &stats, &FrecencyConfig::default(), usize::MAX);

        assert_eq!(
            hits.iter().map(|hit| hit.key.as_str()).collect::<Vec<_>>(),
            ["bravo", "alpha", "charlie"]
        );
    }

    #[test]
    fn exact_match_beats_a_heavily_used_prefix() {
        let apps = [app("Reports"), app("Reports 2025")];
        let now = now_secs();
        let mut stats = HashMap::new();
        stats.insert(item_id("reports 2025"), usage(1_000_000, now));

        let hits = rank_apps(&apps, "reports", &stats, &FrecencyConfig::default(), 10);

        assert_eq!(hits[0].key, "reports");
    }

    #[test]
    fn frecency_breaks_ties_within_a_tier() {
        let apps = [app("Alpha A"), app("Alpha B")];
        let now = now_secs();
        let mut stats = HashMap::new();
        stats.insert(item_id("alpha b"), usage(50, now));

        let hits = rank_apps(&apps, "alpha", &stats, &FrecencyConfig::default(), 10);

        assert_eq!(hits[0].key, "alpha b");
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
