//! Corner radius presets.

use std::fmt;

/// Corner radius preset for cards and controls.
///
/// Medium preserves the historical look (6px controls, 8px large
/// surfaces); every other preset scales both tiers together, and Square
/// removes rounding everywhere. The window corners themselves are not
/// part of the preset: they always follow the system setting (see
/// `pirsa_platform::window::follow_system_corners`), so the painted
/// content never fights the system's own corner clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerRadius {
    Square,
    Small,
    #[default]
    Medium,
    Large,
}

impl CornerRadius {
    pub const ALL: &'static [Self] = &[Self::Square, Self::Small, Self::Medium, Self::Large];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Small => "s",
            Self::Medium => "m",
            Self::Large => "l",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
        }
    }

    /// Base corner radius in pixels, for controls and medium surfaces.
    #[must_use]
    pub const fn radius(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 3.,
            Self::Medium => 6.,
            Self::Large => 9.,
        }
    }

    /// Corner radius in pixels for large surfaces such as cards.
    #[must_use]
    pub const fn radius_lg(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 4.,
            Self::Medium => 8.,
            Self::Large => 12.,
        }
    }

    pub(super) fn from_key(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(' ', "-");

        match normalized.as_str() {
            "square" => Some(Self::Square),
            "s" | "small" => Some(Self::Small),
            "m" | "medium" => Some(Self::Medium),
            // `xl`/`extra-large` (the removed XL preset) migrates to the
            // nearest remaining size instead of resetting to Medium.
            "l" | "large" | "xl" | "extra-large" => Some(Self::Large),
            _ => None,
        }
    }
}

impl fmt::Display for CornerRadius {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}
