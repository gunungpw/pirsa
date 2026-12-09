//! Match strength tiers for display names.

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
    fn exact_match_beats_prefix_and_partial_matches() {
        assert_eq!(match_tier("reports", "reports"), 5);
        assert_eq!(match_tier("reports 2025", "reports"), 4);
        assert_eq!(match_tier("my reports", "reports"), 3);
        assert_eq!(match_tier("xreport", "report"), 2);
        assert_eq!(match_tier("unrelated", "report"), 1);
    }
}
