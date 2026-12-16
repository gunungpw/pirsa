//! Per-theme color sets. The raw hex palettes live with the theme
//! metadata in `pirsa-config` (`ThemeChoice::palette_hex`); this module
//! only converts them to GPUI colors. See `theme.rs` for application.

use super::*;

/// The color set that gives each theme choice its own identity.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ThemeColors {
    pub(crate) background: Hsla,
    pub(crate) foreground: Hsla,
    pub(crate) muted_foreground: Hsla,
    pub(crate) border: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) secondary: Hsla,
    pub(crate) danger: Hsla,
    pub(crate) warning: Hsla,
    pub(crate) success: Hsla,
}

fn c(hex: u32) -> Hsla {
    Hsla::from(rgb(hex))
}

pub(crate) fn theme_spec(choice: ThemeChoice) -> (ThemeMode, ThemeColors) {
    let mode = if choice.dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };

    let hex = choice.palette_hex();
    let colors = ThemeColors {
        background: c(hex[0]),
        foreground: c(hex[1]),
        muted_foreground: c(hex[2]),
        border: c(hex[3]),
        accent: c(hex[4]),
        secondary: c(hex[5]),
        danger: c(hex[6]),
        warning: c(hex[7]),
        success: c(hex[8]),
    };

    (mode, colors)
}
