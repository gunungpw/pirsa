//! Ranking primitives shared by app search and the file index.
//!
//! Frecency scoring, match-strength tiers, and stable usage ids live here so
//! both search paths rank results the same way. The crate has no Windows,
//! GUI, or storage dependencies.

pub mod frecency;
pub mod ids;
pub mod matching;

pub use frecency::{
    FrecencyConfig, MAX_BOOST_POINTS, UsageStats, boost_points, normalized, raw, record,
};
pub use ids::{app_item_id, file_item_id, path_key};
pub use matching::match_tier;
