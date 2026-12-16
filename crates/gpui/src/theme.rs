//! Theme palettes and font application.

use super::*;

/// Runtime for the app's async tasks (debounce, scans, hotkeys).
///
/// GPUI has its own executor, but the state machine's futures use tokio time
/// and task APIs, so they must run inside a Tokio context.
/// Applies the configured theme to GPUI Kit, including its distinct colors.
pub(crate) fn apply_theme(choice: ThemeChoice, cx: &mut App) {
    let (mode, colors) = theme_spec(choice);
    // Preserve the user's font choice: `change` reloads the mode's config,
    // which can reset the family to the registered default. The corner
    // radius preset has the same problem, so preserve its three tiers too.
    let global = component::Theme::global(cx);
    let font_family = global.font_family.clone();
    let radius = global.radius;
    let radius_lg = global.radius_lg;
    let window_radius = global.window_radius;

    component::Theme::change(mode, None, cx);
    component::Theme::update(cx, |theme| {
        theme.background = colors.background;
        theme.foreground = colors.foreground;
        theme.muted = colors.secondary;
        theme.muted_foreground = colors.muted_foreground;
        theme.border = colors.border;
        theme.accent = colors.accent;
        theme.accent_foreground = colors.background;
        theme.secondary = colors.secondary;
        theme.secondary_foreground = colors.foreground;
        theme.danger = colors.danger;
        theme.warning = colors.warning;
        theme.success = colors.success;
        theme.popover = colors.background;
        theme.popover_foreground = colors.foreground;
        theme.input = colors.border;
        theme.ring = colors.accent;
        theme.selection = colors.accent.alpha(0.25);
        theme.font_family = font_family;
        theme.radius = radius;
        theme.radius_lg = radius_lg;
        theme.window_radius = window_radius;
    });
}

/// Applies a corner radius preset to GPUI Kit's control, surface, and
/// window radii, so kit components (buttons, inputs, selects, popovers)
/// and Pirsa's own surfaces (which read the same tiers through `Palette`)
/// round together.
pub(crate) fn apply_corner_radius(choice: CornerRadius, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.radius = px(choice.radius());
        theme.radius_lg = px(choice.radius_lg());
        theme.window_radius = px(choice.window_radius());
    });
}

pub(crate) use crate::theme_data::theme_spec;

/// Applies the selected body font to GPUI Kit.
pub(crate) fn apply_font(choice: FontChoice, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.font_family = choice.name().into();
    });
}
