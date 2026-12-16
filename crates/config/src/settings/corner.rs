//! Corner radius presets.

use std::fmt;

/// Corner radius preset for windows, cards, and controls.
///
/// Medium preserves the historical look (6px controls, 8px large
/// surfaces, 10px window corners); every other preset scales all three
/// tiers together, and Square removes rounding everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerRadius {
    Square,
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl CornerRadius {
    pub const ALL: &'static [Self] = &[
        Self::Square,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Small => "s",
            Self::Medium => "m",
            Self::Large => "l",
            Self::ExtraLarge => "xl",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
            Self::ExtraLarge => "XL",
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
            Self::ExtraLarge => 12.,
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
            Self::ExtraLarge => 16.,
        }
    }

    /// Corner radius in pixels for the window itself.
    #[must_use]
    pub const fn window_radius(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 4.,
            Self::Medium => 10.,
            Self::Large => 12.,
            Self::ExtraLarge => 16.,
        }
    }

    pub(super) fn from_key(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(' ', "-");

        match normalized.as_str() {
            "square" => Some(Self::Square),
            "s" | "small" => Some(Self::Small),
            "m" | "medium" => Some(Self::Medium),
            "l" | "large" => Some(Self::Large),
            "xl" | "extra-large" => Some(Self::ExtraLarge),
            _ => None,
        }
    }
}

impl fmt::Display for CornerRadius {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}
