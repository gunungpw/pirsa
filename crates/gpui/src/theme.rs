//! Theme application: converts Pirsa's configured palettes and corner
//! radius presets into the component crate's runtime `Theme` global.

use super::*;

pub(crate) use crate::theme_data::theme_spec;

/// Applies the configured theme's colors to the component theme.
pub(crate) fn apply_theme(choice: ThemeChoice, cx: &mut App) {
    let colors = theme_spec(choice);
    Theme::update(cx, |theme| {
        theme.background = colors.background;
        theme.foreground = colors.foreground;
        theme.muted_foreground = colors.muted_foreground;
        theme.border = colors.border;
        theme.accent = colors.accent;
        theme.secondary = colors.secondary;
        theme.danger = colors.danger;
        theme.warning = colors.warning;
        theme.success = colors.success;
    });
}

/// Applies a corner radius preset's tiers to the component theme.
pub(crate) fn apply_corner_radius(choice: CornerRadius, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.radius_sm = px(choice.radius() / 2.);
        theme.radius_md = px(choice.radius());
        theme.radius_lg = px(choice.radius_lg());
        theme.radius_full = if choice == CornerRadius::Square {
            px(0.)
        } else {
            px(9999.)
        };
        // No window tier: the window corners follow the system setting
        // (see `follow_system_corners` in the shell), not this preset.
    });
}
