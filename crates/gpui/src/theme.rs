//! Theme palettes and font application.

use super::*;

pub(crate) use crate::theme_data::theme_spec;
use crate::theme_data::ThemeColors;

/// Pirsa's own runtime theme state (Tier II): the active palette colors
/// and corner-radius preset, stored as a GPUI global. Every Pirsa view
/// reads it through [`Palette::new`], so Pirsa's own surfaces no longer
/// depend on the kit's global `Theme`. The `apply_*` helpers also keep
/// pushing into the kit `Theme` while the remaining kit Input/Select
/// controls still read it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ThemeState {
    pub(crate) colors: ThemeColors,
    pub(crate) corner_radius: CornerRadius,
}

impl Default for ThemeState {
    fn default() -> Self {
        Self {
            colors: theme_spec(ThemeChoice::Dark).1,
            corner_radius: CornerRadius::default(),
        }
    }
}

impl Global for ThemeState {}

impl ThemeState {
    pub(crate) fn global(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    pub(crate) fn global_mut(cx: &mut App) -> &mut Self {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global_mut::<Self>()
    }
}

/// Applies the configured theme to Pirsa's own state and to GPUI Kit,
/// including its distinct colors.
pub(crate) fn apply_theme(choice: ThemeChoice, cx: &mut App) {
    let (mode, colors) = theme_spec(choice);
    ThemeState::global_mut(cx).colors = colors;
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

/// Applies a corner radius preset to Pirsa's own surfaces and to GPUI
/// Kit's control, surface, and window radii, so kit components (inputs,
/// selects, popovers) and Pirsa's own surfaces (which read the same
/// tiers through `Palette`) round together.
pub(crate) fn apply_corner_radius(choice: CornerRadius, cx: &mut App) {
    ThemeState::global_mut(cx).corner_radius = choice;
    component::Theme::update(cx, |theme| {
        theme.radius = px(choice.radius());
        theme.radius_lg = px(choice.radius_lg());
        theme.window_radius = px(choice.window_radius());
    });
}

/// Applies the selected body font to GPUI Kit (Pirsa's own text sets the
/// font family directly on each element).
pub(crate) fn apply_font(choice: FontChoice, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.font_family = choice.name().into();
    });
}
