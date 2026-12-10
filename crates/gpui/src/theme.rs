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
    use ThemeChoice::{
        Abyss, AyuDark, AyuLight, AyuMirage, CatppuccinFrappe, CatppuccinLatte,
        CatppuccinMacchiato, CatppuccinMocha, Cobalt2, Dark, DarkModern, Dracula, EverforestDark,
        GitHubDark, GitHubDarkDimmed, GitHubLight, GruvboxDark, GruvboxLight, Horizon, Kanagawa,
        Light, LightModern, LightOwl, MaterialOcean, MaterialPalenight, MaterialTheme, Monokai,
        NightOwl, Nord, OneDarkPro, OneLight, QuietLight, RosePine, RosePineDawn, RosePineMoon,
        ShadesOfPurple, SolarizedDark, SolarizedLight, SynthWave84, TokyoNight, TokyoNightLight,
        TokyoNightStorm, TomorrowNightBlue, WinterIsComing,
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
        OneDarkPro => ThemeColors {
            background: c(0x0028_2c34),
            foreground: c(0x00ab_b2bf),
            muted_foreground: c(0x005c_6370),
            border: c(0x003e_4453),
            accent: c(0x0061_afef),
            secondary: c(0x0033_373f),
            danger: c(0x00e0_6c75),
            warning: c(0x00d1_9a66),
            success: c(0x0098_c379),
        },
        NightOwl => ThemeColors {
            background: c(0x0001_1627),
            foreground: c(0x00d6_deeb),
            muted_foreground: c(0x0063_7777),
            border: c(0x0010_2a44),
            accent: c(0x0082_aaff),
            secondary: c(0x000e_2c44),
            danger: c(0x00ef_5350),
            warning: c(0x00ff_cb8b),
            success: c(0x0022_da6e),
        },
        MaterialTheme => ThemeColors {
            background: c(0x0026_3238),
            foreground: c(0x00ee_ffff),
            muted_foreground: c(0x007e_8e95),
            border: c(0x003a_4750),
            accent: c(0x0089_ddff),
            secondary: c(0x001e_272d),
            danger: c(0x00ff_5370),
            warning: c(0x00ff_cb6b),
            success: c(0x00c3_e88d),
        },
        MaterialPalenight => ThemeColors {
            background: c(0x0029_2d3e),
            foreground: c(0x00a6_accd),
            muted_foreground: c(0x0067_6e95),
            border: c(0x003b_4055),
            accent: c(0x00c7_92ea),
            secondary: c(0x0032_374d),
            danger: c(0x00ff_5370),
            warning: c(0x00ff_cb6b),
            success: c(0x00c3_e88d),
        },
        MaterialOcean => ThemeColors {
            background: c(0x000f_111a),
            foreground: c(0x00b0_bec5),
            muted_foreground: c(0x005a_6f8c),
            border: c(0x002a_3042),
            accent: c(0x0084_ffff),
            secondary: c(0x001a_1e2e),
            danger: c(0x00ff_5572),
            warning: c(0x00ff_cb6b),
            success: c(0x00c3_e88d),
        },
        AyuDark => ThemeColors {
            background: c(0x000f_1419),
            foreground: c(0x00bf_bdb6),
            muted_foreground: c(0x0056_5b66),
            border: c(0x001f_242c),
            accent: c(0x00ff_b454),
            secondary: c(0x0019_1f26),
            danger: c(0x00f0_7178),
            warning: c(0x00ff_ee99),
            success: c(0x00aa_d94c),
        },
        AyuMirage => ThemeColors {
            background: c(0x001f_2430),
            foreground: c(0x00cc_cac2),
            muted_foreground: c(0x006a_737d),
            border: c(0x002e_3542),
            accent: c(0x00ff_cc66),
            secondary: c(0x0027_2d3b),
            danger: c(0x00ff_a759),
            warning: c(0x00ff_d580),
            success: c(0x00aa_d94c),
        },
        Cobalt2 => ThemeColors {
            background: c(0x0019_3549),
            foreground: c(0x00ff_ffff),
            muted_foreground: c(0x005c_7e96),
            border: c(0x002a_4a63),
            accent: c(0x00ff_c600),
            secondary: c(0x0012_2a3f),
            danger: c(0x00ff_628c),
            warning: c(0x00ff_c88a),
            success: c(0x00a4_e07f),
        },
        GitHubDark => ThemeColors {
            background: c(0x000d_1117),
            foreground: c(0x00e6_edf3),
            muted_foreground: c(0x007d_8590),
            border: c(0x0030_363d),
            accent: c(0x0058_a6ff),
            secondary: c(0x0016_1b22),
            danger: c(0x00f8_5149),
            warning: c(0x00d2_9922),
            success: c(0x003f_b950),
        },
        GitHubDarkDimmed => ThemeColors {
            background: c(0x0027_2e37),
            foreground: c(0x00ad_bac7),
            muted_foreground: c(0x0076_8390),
            border: c(0x0044_4c56),
            accent: c(0x0053_9bf5),
            secondary: c(0x002d_333b),
            danger: c(0x00e5_534b),
            warning: c(0x00c6_9026),
            success: c(0x0057_ab5a),
        },
        SynthWave84 => ThemeColors {
            background: c(0x0026_2335),
            foreground: c(0x00ff_ffff),
            muted_foreground: c(0x008a_7ca8),
            border: c(0x0049_5495),
            accent: c(0x00ff_7edb),
            secondary: c(0x002a_2139),
            danger: c(0x00fe_4450),
            warning: c(0x00fe_de5d),
            success: c(0x0072_f1b8),
        },
        ShadesOfPurple => ThemeColors {
            background: c(0x002d_2b55),
            foreground: c(0x00c9_c5e8),
            muted_foreground: c(0x0073_6fa0),
            border: c(0x003d_3a6b),
            accent: c(0x00ff_d866),
            secondary: c(0x0037_335f),
            danger: c(0x00ef_6b73),
            warning: c(0x00f5_a97f),
            success: c(0x0026_a69a),
        },
        WinterIsComing => ThemeColors {
            background: c(0x0005_2026),
            foreground: c(0x00d6_deeb),
            muted_foreground: c(0x005a_7786),
            border: c(0x000f_3a44),
            accent: c(0x0082_aaff),
            secondary: c(0x000a_2e38),
            danger: c(0x00ff_5874),
            warning: c(0x00ff_cb6b),
            success: c(0x00c3_e88d),
        },
        Horizon => ThemeColors {
            background: c(0x001a_1c23),
            foreground: c(0x00d5_d8da),
            muted_foreground: c(0x006c_6f75),
            border: c(0x002e_303e),
            accent: c(0x00e9_5678),
            secondary: c(0x0023_2530),
            danger: c(0x00e9_5678),
            warning: c(0x00fa_b795),
            success: c(0x0029_beb0),
        },
        EverforestDark => ThemeColors {
            background: c(0x002d_353b),
            foreground: c(0x00d3_c6aa),
            muted_foreground: c(0x0085_9289),
            border: c(0x0047_5258),
            accent: c(0x00a7_c080),
            secondary: c(0x0034_3f44),
            danger: c(0x00e6_7e80),
            warning: c(0x00db_bc7f),
            success: c(0x00a7_c080),
        },
        RosePine => ThemeColors {
            background: c(0x0019_1724),
            foreground: c(0x00e0_def4),
            muted_foreground: c(0x006e_6a86),
            border: c(0x0040_3d52),
            accent: c(0x00c4_a7e7),
            secondary: c(0x001f_1d2e),
            danger: c(0x00eb_6f92),
            warning: c(0x00f6_c177),
            success: c(0x009c_cfd8),
        },
        RosePineMoon => ThemeColors {
            background: c(0x0023_2136),
            foreground: c(0x00e0_def4),
            muted_foreground: c(0x006e_6a86),
            border: c(0x0044_415a),
            accent: c(0x00c4_a7e7),
            secondary: c(0x002a_273f),
            danger: c(0x00eb_6f92),
            warning: c(0x00f6_c177),
            success: c(0x009c_cfd8),
        },
        Kanagawa => ThemeColors {
            background: c(0x001f_1f28),
            foreground: c(0x00dc_d7ba),
            muted_foreground: c(0x0072_7169),
            border: c(0x002a_2a37),
            accent: c(0x007e_9cd8),
            secondary: c(0x002a_2a37),
            danger: c(0x00c3_4043),
            warning: c(0x00e6_c384),
            success: c(0x0076_946a),
        },
        Monokai => ThemeColors {
            background: c(0x0027_2822),
            foreground: c(0x00f8_f8f2),
            muted_foreground: c(0x0075_715e),
            border: c(0x003e_3d32),
            accent: c(0x0066_d9ef),
            secondary: c(0x002d_2e27),
            danger: c(0x00f9_2672),
            warning: c(0x00fd_971f),
            success: c(0x00a6_e22e),
        },
        SolarizedDark => ThemeColors {
            background: c(0x0000_2b36),
            foreground: c(0x0083_9496),
            muted_foreground: c(0x0058_6e75),
            border: c(0x0007_3642),
            accent: c(0x0026_8bd2),
            secondary: c(0x0007_3642),
            danger: c(0x00dc_322f),
            warning: c(0x00b5_8900),
            success: c(0x0085_9900),
        },
        CatppuccinFrappe => ThemeColors {
            background: c(0x0030_3446),
            foreground: c(0x00c6_d0f5),
            muted_foreground: c(0x0094_9cbb),
            border: c(0x0041_4559),
            accent: c(0x00ca_9ee6),
            secondary: c(0x0029_2c3c),
            danger: c(0x00e7_8284),
            warning: c(0x00e5_c890),
            success: c(0x00a6_d189),
        },
        CatppuccinMacchiato => ThemeColors {
            background: c(0x0024_273a),
            foreground: c(0x00ca_d3f5),
            muted_foreground: c(0x0093_9ab7),
            border: c(0x0036_3a4f),
            accent: c(0x00c6_a0f6),
            secondary: c(0x001e_2030),
            danger: c(0x00ed_8796),
            warning: c(0x00ee_d49f),
            success: c(0x00a6_da95),
        },
        TokyoNightStorm => ThemeColors {
            background: c(0x0024_283b),
            foreground: c(0x00c0_caf5),
            muted_foreground: c(0x0056_5f89),
            border: c(0x0041_4868),
            accent: c(0x007a_a2f7),
            secondary: c(0x0029_2e42),
            danger: c(0x00f7_768e),
            warning: c(0x00e0_af68),
            success: c(0x009e_ce6a),
        },
        DarkModern => ThemeColors {
            background: c(0x001f_1f1f),
            foreground: c(0x00cc_cccc),
            muted_foreground: c(0x009d_9d9d),
            border: c(0x003c_3c3c),
            accent: c(0x0037_94ff),
            secondary: c(0x002b_2b2b),
            danger: c(0x00f4_8771),
            warning: c(0x00cc_a700),
            success: c(0x0089_d185),
        },
        Abyss => ThemeColors {
            background: c(0x0000_0c18),
            foreground: c(0x00d6_deeb),
            muted_foreground: c(0x005a_6b7a),
            border: c(0x0012_263f),
            accent: c(0x007f_dbca),
            secondary: c(0x0008_1626),
            danger: c(0x00ef_5350),
            warning: c(0x00ff_eb95),
            success: c(0x0022_da6e),
        },
        TomorrowNightBlue => ThemeColors {
            background: c(0x0000_2451),
            foreground: c(0x00ff_ffff),
            muted_foreground: c(0x0082_a6c7),
            border: c(0x0000_3a73),
            accent: c(0x0082_aaff),
            secondary: c(0x0000_3b73),
            danger: c(0x00ff_5874),
            warning: c(0x00ff_cb6b),
            success: c(0x00c3_e88d),
        },
        GitHubLight => ThemeColors {
            background: c(0x00ff_ffff),
            foreground: c(0x001f_2328),
            muted_foreground: c(0x0059_636e),
            border: c(0x00d1_d9e0),
            accent: c(0x0009_69da),
            secondary: c(0x00f6_f8fa),
            danger: c(0x00d1_242f),
            warning: c(0x009a_6700),
            success: c(0x001a_7f37),
        },
        AyuLight => ThemeColors {
            background: c(0x00fa_fafa),
            foreground: c(0x005c_6166),
            muted_foreground: c(0x008a_9199),
            border: c(0x00e6_e6e6),
            accent: c(0x00e0_7b24),
            secondary: c(0x00f0_f0f0),
            danger: c(0x00d4_5d67),
            warning: c(0x00b0_7d10),
            success: c(0x005c_8a1e),
        },
        LightModern => ThemeColors {
            background: c(0x00ff_ffff),
            foreground: c(0x003b_3b3b),
            muted_foreground: c(0x0076_7676),
            border: c(0x00e0_e0e0),
            accent: c(0x0000_78d4),
            secondary: c(0x00f3_f3f3),
            danger: c(0x00c5_0f1f),
            warning: c(0x008a_6d00),
            success: c(0x0010_7c10),
        },
        QuietLight => ThemeColors {
            background: c(0x00f5_f5f5),
            foreground: c(0x0033_3333),
            muted_foreground: c(0x008c_8c8c),
            border: c(0x00dd_dddd),
            accent: c(0x007a_68a6),
            secondary: c(0x00eb_e8f0),
            danger: c(0x00b8_5450),
            warning: c(0x00a6_7c00),
            success: c(0x004a_7c59),
        },
        OneLight => ThemeColors {
            background: c(0x00fa_fafa),
            foreground: c(0x0038_3a42),
            muted_foreground: c(0x00a0_a1a7),
            border: c(0x00e3_e4e6),
            accent: c(0x0040_78f2),
            secondary: c(0x00f0_f0f1),
            danger: c(0x00e4_5649),
            warning: c(0x00c9_8a1b),
            success: c(0x0050_a14f),
        },
        LightOwl => ThemeColors {
            background: c(0x00ff_ffff),
            foreground: c(0x0001_1627),
            muted_foreground: c(0x0063_7777),
            border: c(0x00d6_deeb),
            accent: c(0x0000_77cc),
            secondary: c(0x00f3_f6fa),
            danger: c(0x00d3_2f2f),
            warning: c(0x00b0_7d2b),
            success: c(0x001e_9e57),
        },
        RosePineDawn => ThemeColors {
            background: c(0x00fa_f4ed),
            foreground: c(0x0057_5279),
            muted_foreground: c(0x0098_93a5),
            border: c(0x00e4_ddd5),
            accent: c(0x0090_7aa9),
            secondary: c(0x00f5_eee6),
            danger: c(0x00b4_637a),
            warning: c(0x00ea_9d34),
            success: c(0x0028_6a7a),
        },
    };

    let mode = match choice {
        Light | SolarizedLight | GruvboxLight | CatppuccinLatte | TokyoNightLight | GitHubLight
        | AyuLight | LightModern | QuietLight | OneLight | LightOwl | RosePineDawn => {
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
