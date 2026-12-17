//! Theme palettes and corner-radius state.

use super::*;

use crate::theme_data::ThemeColors;
pub(crate) use crate::theme_data::theme_spec;

/// Pirsa's runtime theme state: the active palette colors and
/// corner-radius preset, stored as a GPUI global. Every Pirsa view reads it
/// through [`Palette::new`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct ThemeState {
    pub(crate) colors: ThemeColors,
    pub(crate) corner_radius: CornerRadius,
}

impl Default for ThemeState {
    fn default() -> Self {
        Self {
            colors: theme_spec(ThemeChoice::Dark),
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

/// Applies the configured theme to Pirsa's palette state.
pub(crate) fn apply_theme(choice: ThemeChoice, cx: &mut App) {
    ThemeState::global_mut(cx).colors = theme_spec(choice);
}

/// Applies a corner radius preset to Pirsa's surfaces (which read the tiers
/// through `Palette`).
pub(crate) fn apply_corner_radius(choice: CornerRadius, cx: &mut App) {
    ThemeState::global_mut(cx).corner_radius = choice;
}
