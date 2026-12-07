//! Match strength tiers for display names.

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
