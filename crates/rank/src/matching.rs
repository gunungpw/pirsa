//! Match strength tiers for display names.

use std::cmp::Ordering;

/// Keeps the first `limit` items under `order` (best first), then sorts
/// the survivors. `select_nth_unstable_by` + truncate avoids sorting
/// candidates that cannot be displayed; this is the shared form of the
/// idiom every ranking path uses. `limit == 0` means "no limit" (keeps
/// and sorts everything), matching the historical call-site guards.
#[must_use]
pub fn top_k<T>(mut items: Vec<T>, limit: usize, order: impl Fn(&T, &T) -> Ordering) -> Vec<T> {
    if limit > 0 && items.len() > limit {
        items.select_nth_unstable_by(limit, &order);
        items.truncate(limit);
    }
    items.sort_unstable_by(order);
    items
}

/// Combined ranking score: match tier dominates (each tier is spaced
/// wider than the maximum below-tier terms), then the capped text score,
/// then the bounded frecency boost. Shared by app and file ranking so the
/// formula cannot drift between them.
#[must_use]
pub fn combined_score(tier: u32, text_score: u32, boost_points: u32) -> u32 {
    tier * 1_000_000 + text_score.saturating_mul(10_000).min(999_999) + boost_points
}

/// Match strength tier for an already-lowercased name. Higher is better.
#[must_use]
pub fn match_tier(name: &str, needle: &str) -> u32 {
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

    #[test]
    fn top_k_keeps_and_sorts_the_best_items() {
        let descending = |left: &u32, right: &u32| right.cmp(left);
        assert_eq!(top_k(vec![3, 1, 4, 1, 5], 3, descending), [5, 4, 3]);
        assert_eq!(top_k(vec![3, 1, 4], 10, descending), [4, 3, 1]);
        assert_eq!(top_k(vec![3, 1, 4], 0, descending), [4, 3, 1]);
        assert_eq!(top_k(Vec::<u32>::new(), 4, descending), Vec::<u32>::new());
    }

    #[test]
    fn exact_match_beats_prefix_and_partial_matches() {
        assert_eq!(match_tier("reports", "reports"), 5);
        assert_eq!(match_tier("reports 2025", "reports"), 4);
        assert_eq!(match_tier("my reports", "reports"), 3);
        assert_eq!(match_tier("xreport", "report"), 2);
        assert_eq!(match_tier("unrelated", "report"), 1);
    }
}
