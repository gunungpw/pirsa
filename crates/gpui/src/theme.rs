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
    // which can reset the family to the registered default.
    let font_family = component::Theme::global(cx).font_family.clone();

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
        theme.window_radius = px(10.);
    });
}

/// The color set that gives each theme choice its own identity.
#[derive(Debug, Clone, Copy)]
struct ThemeColors {
    background: Hsla,
    foreground: Hsla,
    muted_foreground: Hsla,
    border: Hsla,
    accent: Hsla,
    secondary: Hsla,
    danger: Hsla,
    warning: Hsla,
    success: Hsla,
}

fn c(hex: u32) -> Hsla {
    Hsla::from(rgb(hex))
}

fn theme_spec(choice: ThemeChoice) -> (ThemeMode, ThemeColors) {
    use ThemeChoice::{
        CatppuccinLatte, CatppuccinMocha, Dark, Dracula, GruvboxDark, GruvboxLight, Light, Nord,
        SolarizedLight, TokyoNight, TokyoNightLight,
    };

    let colors = match choice {
        Light => ThemeColors {
            background: c(0x00ff_ffff),
            foreground: c(0x001f_2937),
            muted_foreground: c(0x006b_7280),
            border: c(0x00e5_e7eb),
            accent: c(0x0025_63eb),
            secondary: c(0x00f3_f4f6),
            danger: c(0x00dc_2626),
            warning: c(0x00d9_7706),
            success: c(0x0005_9669),
        },
        Dark => ThemeColors {
            background: c(0x0018_181b),
            foreground: c(0x00f4_f4f5),
            muted_foreground: c(0x00a1_a1aa),
            border: c(0x003f_3f46),
            accent: c(0x0060_a5fa),
            secondary: c(0x0027_272a),
            danger: c(0x00ef_4444),
            warning: c(0x00f5_9e0b),
            success: c(0x0010_b981),
        },
        Nord => ThemeColors {
            background: c(0x002e_3440),
            foreground: c(0x00d8_dee9),
            muted_foreground: c(0x0088_c0d0),
            border: c(0x004c_566a),
            accent: c(0x0088_c0d0),
            secondary: c(0x003b_4252),
            danger: c(0x00bf_616a),
            warning: c(0x00eb_cb8b),
            success: c(0x00a3_be8c),
        },
        Dracula => ThemeColors {
            background: c(0x0028_2a36),
            foreground: c(0x00f8_f8f2),
            muted_foreground: c(0x0062_72a4),
            border: c(0x0044_475a),
            accent: c(0x00bd_93f9),
            secondary: c(0x0034_3746),
            danger: c(0x00ff_5555),
            warning: c(0x00f1_fa8c),
            success: c(0x0050_fa7b),
        },
        GruvboxDark => ThemeColors {
            background: c(0x0028_2828),
            foreground: c(0x00eb_dbb2),
            muted_foreground: c(0x0092_8374),
            border: c(0x0050_4945),
            accent: c(0x00fe_8019),
            secondary: c(0x003c_3836),
            danger: c(0x00fb_4934),
            warning: c(0x00fa_bd2f),
            success: c(0x00b8_bb26),
        },
        CatppuccinMocha => ThemeColors {
            background: c(0x001e_1e2e),
            foreground: c(0x00cd_d6f4),
            muted_foreground: c(0x006c_7086),
            border: c(0x0031_3244),
            accent: c(0x00cb_a6f7),
            secondary: c(0x0031_3244),
            danger: c(0x00f3_8ba8),
            warning: c(0x00f9_e2af),
            success: c(0x00a6_e3a1),
        },
        TokyoNight => ThemeColors {
            background: c(0x001a_1b26),
            foreground: c(0x00c0_caf5),
            muted_foreground: c(0x0056_5f89),
            border: c(0x0029_2e42),
            accent: c(0x007a_a2f7),
            secondary: c(0x0024_283b),
            danger: c(0x00f7_768e),
            warning: c(0x00e0_af68),
            success: c(0x009e_ce6a),
        },
        SolarizedLight => ThemeColors {
            background: c(0x00fd_f6e3),
            foreground: c(0x0065_7b83),
            muted_foreground: c(0x0093_a1a1),
            border: c(0x00d3_d7cf),
            accent: c(0x0026_8bd2),
            secondary: c(0x00ee_e8d5),
            danger: c(0x00dc_322f),
            warning: c(0x00b5_8900),
            success: c(0x0085_9900),
        },
        GruvboxLight => ThemeColors {
            background: c(0x00fb_f1c7),
            foreground: c(0x003c_3836),
            muted_foreground: c(0x0092_8374),
            border: c(0x00d5_c4a1),
            accent: c(0x00af_3a03),
            secondary: c(0x00eb_dbb2),
            danger: c(0x00cc_241d),
            warning: c(0x00d7_9921),
            success: c(0x0079_840f),
        },
        CatppuccinLatte => ThemeColors {
            background: c(0x00ef_f1f5),
            foreground: c(0x004c_4f69),
            muted_foreground: c(0x008c_8fa1),
            border: c(0x00cc_d0da),
            accent: c(0x0088_39ef),
            secondary: c(0x00e6_e9ef),
            danger: c(0x00d2_0f39),
            warning: c(0x00df_8e1d),
            success: c(0x0040_a02b),
        },
        TokyoNightLight => ThemeColors {
            background: c(0x00ea_eaf0),
            foreground: c(0x0034_3b58),
            muted_foreground: c(0x006f_7692),
            border: c(0x00c0_c5d5),
            accent: c(0x0034_548a),
            secondary: c(0x00dc_e0ee),
            danger: c(0x00c5_3b53),
            warning: c(0x00a4_761c),
            success: c(0x0040_8564),
        },
    };

    let mode = match choice {
        Light | SolarizedLight | GruvboxLight | CatppuccinLatte | TokyoNightLight => {
            ThemeMode::Light
        }
        _ => ThemeMode::Dark,
    };

    (mode, colors)
}

/// Applies the selected body font to GPUI Kit.
pub(crate) fn apply_font(choice: FontChoice, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.font_family = choice.name().into();
    });
}
