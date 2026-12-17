//! Runtime component theme: the palette colors and corner-radius tiers
//! every component reads while rendering, stored as a GPUI global.
//!
//! The owning application sets the colors/radii for its chosen theme
//! (see `Theme::update`); [`Theme::global`] falls back to a neutral dark
//! palette so components render sensibly before any theme is applied
//! (tests, previews).

use gpui::{App, Global, Hsla, Pixels, px, rgb};

/// Palette colors plus corner-radius tiers for component surfaces.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub background: Hsla,
    pub foreground: Hsla,
    pub muted_foreground: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub secondary: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
    /// Small-surface radius (half the base tier).
    pub radius_sm: Pixels,
    /// Base radius for controls and medium surfaces.
    pub radius_md: Pixels,
    /// Radius for large surfaces such as cards.
    pub radius_lg: Pixels,
    /// Pill radius; zero for square corners.
    pub radius_full: Pixels,
    /// Radius for the window corners themselves.
    pub window_radius: Pixels,
}

fn c(hex: u32) -> Hsla {
    Hsla::from(rgb(hex))
}

impl Default for Theme {
    /// Neutral dark fallback (mirrors Pirsa's Dark palette at the Medium
    /// corner-radius preset); applications overwrite it via
    /// [`Theme::update`] before opening windows.
    fn default() -> Self {
        Self {
            background: c(0x0018_181B),
            foreground: c(0x00F4_F4F5),
            muted_foreground: c(0x00A1_A1AA),
            border: c(0x003F_3F46),
            accent: c(0x0060_A5FA),
            secondary: c(0x0027_272A),
            danger: c(0x00EF_4444),
            warning: c(0x00F5_9E0B),
            success: c(0x0010_B981),
            radius_sm: px(3.),
            radius_md: px(6.),
            radius_lg: px(8.),
            radius_full: px(9999.),
            window_radius: px(10.),
        }
    }
}

impl Global for Theme {}

impl Theme {
    /// The active theme, or the dark fallback before one is applied.
    #[must_use]
    pub fn global(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Edits the active theme in place, installing the fallback first
    /// when no theme was applied yet.
    pub fn update(cx: &mut App, edit: impl FnOnce(&mut Theme)) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        edit(cx.global_mut::<Self>());
    }
}
