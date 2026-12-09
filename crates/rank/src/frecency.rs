//! Frequency + recency scoring shared by app and file search.
//!
//! The raw score is logarithmic in the launch count and decays with a
//! configurable half-life. It is normalized to [0, 1] for the ranking boost,
//! while the raw value orders the empty-query list.

use serde::{Deserialize, Serialize};

use pirsa_config::search_scope::SearchScope;

/// The maximum number of ranking points a fully saturated item can earn.
///
/// Match tiers are spaced a million points apart, so usage can decide close
/// matches without ever letting a weaker tier beat a stronger one.
pub const MAX_BOOST_POINTS: f64 = 10_000.0;

/// Persistent usage for one app or file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageStats {
    /// Successful launches, saturating at u32::MAX.
    pub launch_count: u32,
    /// Unix seconds when the item was first launched.
    pub first_seen: i64,
    /// Unix seconds of the most recent launch.
    pub last_used: i64,
}

/// Ranking tunables for frecency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrecencyConfig {
    /// Time for the recency factor to fall to one half.
    pub half_life_secs: f64,
    /// Raw score at which the normalized boost saturates.
    pub saturation: f64,
    /// Scale for the additive ranking boost, between 0 and 1.
    pub freq_boost: f64,
    /// Number of items shown for an empty query.
    pub empty_query_top_n: usize,
}

impl Default for FrecencyConfig {
    fn default() -> Self {
        Self {
            half_life_secs: 30.0 * 86_400.0,
            saturation: 5.0,
            freq_boost: 0.5,
            empty_query_top_n: 20,
        }
    }
}

impl FrecencyConfig {
    /// Reads the frecency tunables from the persisted search scope.
    #[must_use]
    pub fn from_scope(scope: &SearchScope) -> Self {
        Self {
            half_life_secs: (scope.frecency_half_life_days.max(0.01)) * 86_400.0,
            saturation: 5.0,
            freq_boost: scope.frecency_boost.max(0.0),
            empty_query_top_n: scope.empty_query_top_n.max(1),
        }
    }
}

/// Raw frecency: log-scaled launch count with exponential recency decay.
#[must_use]
pub fn raw(stats: &UsageStats, now: i64, config: &FrecencyConfig) -> f64 {
    // ln(1 + 0) == 0, so never-launched items are always exactly zero.
    // This is the common case during ranking, so skip the transcendentals.
    if stats.launch_count == 0 {
        return 0.0;
    }

    let age_secs = (now - stats.last_used).max(0) as f64;
    let decay = if config.half_life_secs > 0.0 {
        0.5_f64.powf(age_secs / config.half_life_secs)
    } else {
        0.0
    };

    (1.0 + f64::from(stats.launch_count)).ln() * decay
}

/// Raw frecency clamped to [0, 1] by the saturation constant.
#[must_use]
pub fn normalized(stats: &UsageStats, now: i64, config: &FrecencyConfig) -> f64 {
    if config.saturation <= 0.0 {
        return 0.0;
    }

    (raw(stats, now, config) / config.saturation).clamp(0.0, 1.0)
}

/// Additive ranking points for a normalized frecency.
#[must_use]
pub fn boost_points(normalized: f64, config: &FrecencyConfig) -> u32 {
    let points = normalized.clamp(0.0, 1.0) * config.freq_boost.max(0.0) * MAX_BOOST_POINTS;
    points.clamp(0.0, MAX_BOOST_POINTS) as u32
}

/// Updates one usage row for a launch at now.
pub fn record(stats: &mut UsageStats, now: i64) {
    if stats.first_seen == 0 {
        stats.first_seen = now;
    }

    stats.launch_count = stats.launch_count.saturating_add(1);
    stats.last_used = now;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(count: u32, last_used: i64) -> UsageStats {
        UsageStats {
            launch_count: count,
            first_seen: last_used,
            last_used,
        }
    }

    #[test]
    fn older_launches_rank_lower() {
        let config = FrecencyConfig::default();
        let now = 10_000_000;
        let fresh = stats(5, now);
        let old = stats(5, now - 30 * 86_400);

        assert!(raw(&fresh, now, &config) > raw(&old, now, &config));
    }

    #[test]
    fn more_launches_rank_higher_at_the_same_age() {
        let config = FrecencyConfig::default();
        let now = 10_000_000;

        assert!(raw(&stats(20, now), now, &config) > raw(&stats(2, now), now, &config));
    }

    #[test]
    fn half_life_halves_the_decay() {
        let config = FrecencyConfig::default();
        let now = 10_000_000;
        let fresh = stats(8, now);
        let half_life_old = stats(8, now - 30 * 86_400);

        let ratio = raw(&half_life_old, now, &config) / raw(&fresh, now, &config);
        assert!((ratio - 0.5).abs() < 1e-9);
    }

    #[test]
    fn never_launched_is_always_zero() {
        let config = FrecencyConfig::default();

        assert_eq!(raw(&UsageStats::default(), 10_000_000, &config), 0.0);
        assert_eq!(normalized(&UsageStats::default(), 10_000_000, &config), 0.0);
    }

    #[test]
    fn normalization_saturates() {
        let config = FrecencyConfig::default();
        let now = 10_000_000;
        let huge = stats(1_000_000, now);

        assert_eq!(normalized(&huge, now, &config), 1.0);
        assert_eq!(normalized(&UsageStats::default(), now, &config), 0.0);
    }

    #[test]
    fn boost_is_bounded() {
        let config = FrecencyConfig::default();
        assert_eq!(boost_points(1.0, &config), 5_000);
        assert_eq!(boost_points(0.0, &config), 0);
        assert_eq!(boost_points(2.0, &config), 5_000);
    }

    #[test]
    fn recording_sets_first_seen_once() {
        let mut usage = UsageStats::default();
        record(&mut usage, 100);
        record(&mut usage, 200);

        assert_eq!(usage.launch_count, 2);
        assert_eq!(usage.first_seen, 100);
        assert_eq!(usage.last_used, 200);
    }
}
