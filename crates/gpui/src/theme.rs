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

/// Per-theme palettes as raw hex values in `ThemeColors` field order:
/// background, foreground, muted_foreground, border, accent, secondary,
/// danger, warning, success. Data-only table (the previous 44-arm match
/// transcribed mechanically; completeness is enforced by the config-side
/// THEMES/ALL test plus the expect() in `theme_spec`).
const THEME_COLORS: &[(ThemeChoice, [u32; 9])] = &[
    (
        ThemeChoice::Light,
        [
            0x00ff_ffff,
            0x001f_2937,
            0x006b_7280,
            0x00e5_e7eb,
            0x0025_63eb,
            0x00f3_f4f6,
            0x00dc_2626,
            0x00d9_7706,
            0x0005_9669,
        ],
    ),
    (
        ThemeChoice::Dark,
        [
            0x0018_181b,
            0x00f4_f4f5,
            0x00a1_a1aa,
            0x003f_3f46,
            0x0060_a5fa,
            0x0027_272a,
            0x00ef_4444,
            0x00f5_9e0b,
            0x0010_b981,
        ],
    ),
    (
        ThemeChoice::Nord,
        [
            0x002e_3440,
            0x00d8_dee9,
            0x0088_c0d0,
            0x004c_566a,
            0x0088_c0d0,
            0x003b_4252,
            0x00bf_616a,
            0x00eb_cb8b,
            0x00a3_be8c,
        ],
    ),
    (
        ThemeChoice::Dracula,
        [
            0x0028_2a36,
            0x00f8_f8f2,
            0x0062_72a4,
            0x0044_475a,
            0x00bd_93f9,
            0x0034_3746,
            0x00ff_5555,
            0x00f1_fa8c,
            0x0050_fa7b,
        ],
    ),
    (
        ThemeChoice::GruvboxDark,
        [
            0x0028_2828,
            0x00eb_dbb2,
            0x0092_8374,
            0x0050_4945,
            0x00fe_8019,
            0x003c_3836,
            0x00fb_4934,
            0x00fa_bd2f,
            0x00b8_bb26,
        ],
    ),
    (
        ThemeChoice::CatppuccinMocha,
        [
            0x001e_1e2e,
            0x00cd_d6f4,
            0x006c_7086,
            0x0031_3244,
            0x00cb_a6f7,
            0x0031_3244,
            0x00f3_8ba8,
            0x00f9_e2af,
            0x00a6_e3a1,
        ],
    ),
    (
        ThemeChoice::TokyoNight,
        [
            0x001a_1b26,
            0x00c0_caf5,
            0x0056_5f89,
            0x0029_2e42,
            0x007a_a2f7,
            0x0024_283b,
            0x00f7_768e,
            0x00e0_af68,
            0x009e_ce6a,
        ],
    ),
    (
        ThemeChoice::SolarizedLight,
        [
            0x00fd_f6e3,
            0x0065_7b83,
            0x0093_a1a1,
            0x00d3_d7cf,
            0x0026_8bd2,
            0x00ee_e8d5,
            0x00dc_322f,
            0x00b5_8900,
            0x0085_9900,
        ],
    ),
    (
        ThemeChoice::GruvboxLight,
        [
            0x00fb_f1c7,
            0x003c_3836,
            0x0092_8374,
            0x00d5_c4a1,
            0x00af_3a03,
            0x00eb_dbb2,
            0x00cc_241d,
            0x00d7_9921,
            0x0079_840f,
        ],
    ),
    (
        ThemeChoice::CatppuccinLatte,
        [
            0x00ef_f1f5,
            0x004c_4f69,
            0x008c_8fa1,
            0x00cc_d0da,
            0x0088_39ef,
            0x00e6_e9ef,
            0x00d2_0f39,
            0x00df_8e1d,
            0x0040_a02b,
        ],
    ),
    (
        ThemeChoice::TokyoNightLight,
        [
            0x00ea_eaf0,
            0x0034_3b58,
            0x006f_7692,
            0x00c0_c5d5,
            0x0034_548a,
            0x00dc_e0ee,
            0x00c5_3b53,
            0x00a4_761c,
            0x0040_8564,
        ],
    ),
    (
        ThemeChoice::OneDarkPro,
        [
            0x0028_2c34,
            0x00ab_b2bf,
            0x005c_6370,
            0x003e_4453,
            0x0061_afef,
            0x0033_373f,
            0x00e0_6c75,
            0x00d1_9a66,
            0x0098_c379,
        ],
    ),
    (
        ThemeChoice::NightOwl,
        [
            0x0001_1627,
            0x00d6_deeb,
            0x0063_7777,
            0x0010_2a44,
            0x0082_aaff,
            0x000e_2c44,
            0x00ef_5350,
            0x00ff_cb8b,
            0x0022_da6e,
        ],
    ),
    (
        ThemeChoice::MaterialTheme,
        [
            0x0026_3238,
            0x00ee_ffff,
            0x007e_8e95,
            0x003a_4750,
            0x0089_ddff,
            0x001e_272d,
            0x00ff_5370,
            0x00ff_cb6b,
            0x00c3_e88d,
        ],
    ),
    (
        ThemeChoice::MaterialPalenight,
        [
            0x0029_2d3e,
            0x00a6_accd,
            0x0067_6e95,
            0x003b_4055,
            0x00c7_92ea,
            0x0032_374d,
            0x00ff_5370,
            0x00ff_cb6b,
            0x00c3_e88d,
        ],
    ),
    (
        ThemeChoice::MaterialOcean,
        [
            0x000f_111a,
            0x00b0_bec5,
            0x005a_6f8c,
            0x002a_3042,
            0x0084_ffff,
            0x001a_1e2e,
            0x00ff_5572,
            0x00ff_cb6b,
            0x00c3_e88d,
        ],
    ),
    (
        ThemeChoice::AyuDark,
        [
            0x000f_1419,
            0x00bf_bdb6,
            0x0056_5b66,
            0x001f_242c,
            0x00ff_b454,
            0x0019_1f26,
            0x00f0_7178,
            0x00ff_ee99,
            0x00aa_d94c,
        ],
    ),
    (
        ThemeChoice::AyuMirage,
        [
            0x001f_2430,
            0x00cc_cac2,
            0x006a_737d,
            0x002e_3542,
            0x00ff_cc66,
            0x0027_2d3b,
            0x00ff_a759,
            0x00ff_d580,
            0x00aa_d94c,
        ],
    ),
    (
        ThemeChoice::Cobalt2,
        [
            0x0019_3549,
            0x00ff_ffff,
            0x005c_7e96,
            0x002a_4a63,
            0x00ff_c600,
            0x0012_2a3f,
            0x00ff_628c,
            0x00ff_c88a,
            0x00a4_e07f,
        ],
    ),
    (
        ThemeChoice::GitHubDark,
        [
            0x000d_1117,
            0x00e6_edf3,
            0x007d_8590,
            0x0030_363d,
            0x0058_a6ff,
            0x0016_1b22,
            0x00f8_5149,
            0x00d2_9922,
            0x003f_b950,
        ],
    ),
    (
        ThemeChoice::GitHubDarkDimmed,
        [
            0x0027_2e37,
            0x00ad_bac7,
            0x0076_8390,
            0x0044_4c56,
            0x0053_9bf5,
            0x002d_333b,
            0x00e5_534b,
            0x00c6_9026,
            0x0057_ab5a,
        ],
    ),
    (
        ThemeChoice::SynthWave84,
        [
            0x0026_2335,
            0x00ff_ffff,
            0x008a_7ca8,
            0x0049_5495,
            0x00ff_7edb,
            0x002a_2139,
            0x00fe_4450,
            0x00fe_de5d,
            0x0072_f1b8,
        ],
    ),
    (
        ThemeChoice::ShadesOfPurple,
        [
            0x002d_2b55,
            0x00c9_c5e8,
            0x0073_6fa0,
            0x003d_3a6b,
            0x00ff_d866,
            0x0037_335f,
            0x00ef_6b73,
            0x00f5_a97f,
            0x0026_a69a,
        ],
    ),
    (
        ThemeChoice::WinterIsComing,
        [
            0x0005_2026,
            0x00d6_deeb,
            0x005a_7786,
            0x000f_3a44,
            0x0082_aaff,
            0x000a_2e38,
            0x00ff_5874,
            0x00ff_cb6b,
            0x00c3_e88d,
        ],
    ),
    (
        ThemeChoice::Horizon,
        [
            0x001a_1c23,
            0x00d5_d8da,
            0x006c_6f75,
            0x002e_303e,
            0x00e9_5678,
            0x0023_2530,
            0x00e9_5678,
            0x00fa_b795,
            0x0029_beb0,
        ],
    ),
    (
        ThemeChoice::EverforestDark,
        [
            0x002d_353b,
            0x00d3_c6aa,
            0x0085_9289,
            0x0047_5258,
            0x00a7_c080,
            0x0034_3f44,
            0x00e6_7e80,
            0x00db_bc7f,
            0x00a7_c080,
        ],
    ),
    (
        ThemeChoice::RosePine,
        [
            0x0019_1724,
            0x00e0_def4,
            0x006e_6a86,
            0x0040_3d52,
            0x00c4_a7e7,
            0x001f_1d2e,
            0x00eb_6f92,
            0x00f6_c177,
            0x009c_cfd8,
        ],
    ),
    (
        ThemeChoice::RosePineMoon,
        [
            0x0023_2136,
            0x00e0_def4,
            0x006e_6a86,
            0x0044_415a,
            0x00c4_a7e7,
            0x002a_273f,
            0x00eb_6f92,
            0x00f6_c177,
            0x009c_cfd8,
        ],
    ),
    (
        ThemeChoice::Kanagawa,
        [
            0x001f_1f28,
            0x00dc_d7ba,
            0x0072_7169,
            0x002a_2a37,
            0x007e_9cd8,
            0x002a_2a37,
            0x00c3_4043,
            0x00e6_c384,
            0x0076_946a,
        ],
    ),
    (
        ThemeChoice::Monokai,
        [
            0x0027_2822,
            0x00f8_f8f2,
            0x0075_715e,
            0x003e_3d32,
            0x0066_d9ef,
            0x002d_2e27,
            0x00f9_2672,
            0x00fd_971f,
            0x00a6_e22e,
        ],
    ),
    (
        ThemeChoice::SolarizedDark,
        [
            0x0000_2b36,
            0x0083_9496,
            0x0058_6e75,
            0x0007_3642,
            0x0026_8bd2,
            0x0007_3642,
            0x00dc_322f,
            0x00b5_8900,
            0x0085_9900,
        ],
    ),
    (
        ThemeChoice::CatppuccinFrappe,
        [
            0x0030_3446,
            0x00c6_d0f5,
            0x0094_9cbb,
            0x0041_4559,
            0x00ca_9ee6,
            0x0029_2c3c,
            0x00e7_8284,
            0x00e5_c890,
            0x00a6_d189,
        ],
    ),
    (
        ThemeChoice::CatppuccinMacchiato,
        [
            0x0024_273a,
            0x00ca_d3f5,
            0x0093_9ab7,
            0x0036_3a4f,
            0x00c6_a0f6,
            0x001e_2030,
            0x00ed_8796,
            0x00ee_d49f,
            0x00a6_da95,
        ],
    ),
    (
        ThemeChoice::TokyoNightStorm,
        [
            0x0024_283b,
            0x00c0_caf5,
            0x0056_5f89,
            0x0041_4868,
            0x007a_a2f7,
            0x0029_2e42,
            0x00f7_768e,
            0x00e0_af68,
            0x009e_ce6a,
        ],
    ),
    (
        ThemeChoice::DarkModern,
        [
            0x001f_1f1f,
            0x00cc_cccc,
            0x009d_9d9d,
            0x003c_3c3c,
            0x0037_94ff,
            0x002b_2b2b,
            0x00f4_8771,
            0x00cc_a700,
            0x0089_d185,
        ],
    ),
    (
        ThemeChoice::Abyss,
        [
            0x0000_0c18,
            0x00d6_deeb,
            0x005a_6b7a,
            0x0012_263f,
            0x007f_dbca,
            0x0008_1626,
            0x00ef_5350,
            0x00ff_eb95,
            0x0022_da6e,
        ],
    ),
    (
        ThemeChoice::TomorrowNightBlue,
        [
            0x0000_2451,
            0x00ff_ffff,
            0x0082_a6c7,
            0x0000_3a73,
            0x0082_aaff,
            0x0000_3b73,
            0x00ff_5874,
            0x00ff_cb6b,
            0x00c3_e88d,
        ],
    ),
    (
        ThemeChoice::GitHubLight,
        [
            0x00ff_ffff,
            0x001f_2328,
            0x0059_636e,
            0x00d1_d9e0,
            0x0009_69da,
            0x00f6_f8fa,
            0x00d1_242f,
            0x009a_6700,
            0x001a_7f37,
        ],
    ),
    (
        ThemeChoice::AyuLight,
        [
            0x00fa_fafa,
            0x005c_6166,
            0x008a_9199,
            0x00e6_e6e6,
            0x00e0_7b24,
            0x00f0_f0f0,
            0x00d4_5d67,
            0x00b0_7d10,
            0x005c_8a1e,
        ],
    ),
    (
        ThemeChoice::LightModern,
        [
            0x00ff_ffff,
            0x003b_3b3b,
            0x0076_7676,
            0x00e0_e0e0,
            0x0000_78d4,
            0x00f3_f3f3,
            0x00c5_0f1f,
            0x008a_6d00,
            0x0010_7c10,
        ],
    ),
    (
        ThemeChoice::QuietLight,
        [
            0x00f5_f5f5,
            0x0033_3333,
            0x008c_8c8c,
            0x00dd_dddd,
            0x007a_68a6,
            0x00eb_e8f0,
            0x00b8_5450,
            0x00a6_7c00,
            0x004a_7c59,
        ],
    ),
    (
        ThemeChoice::OneLight,
        [
            0x00fa_fafa,
            0x0038_3a42,
            0x00a0_a1a7,
            0x00e3_e4e6,
            0x0040_78f2,
            0x00f0_f0f1,
            0x00e4_5649,
            0x00c9_8a1b,
            0x0050_a14f,
        ],
    ),
    (
        ThemeChoice::LightOwl,
        [
            0x00ff_ffff,
            0x0001_1627,
            0x0063_7777,
            0x00d6_deeb,
            0x0000_77cc,
            0x00f3_f6fa,
            0x00d3_2f2f,
            0x00b0_7d2b,
            0x001e_9e57,
        ],
    ),
    (
        ThemeChoice::RosePineDawn,
        [
            0x00fa_f4ed,
            0x0057_5279,
            0x0098_93a5,
            0x00e4_ddd5,
            0x0090_7aa9,
            0x00f5_eee6,
            0x00b4_637a,
            0x00ea_9d34,
            0x0028_6a7a,
        ],
    ),
];

pub(crate) fn theme_spec(choice: ThemeChoice) -> (ThemeMode, ThemeColors) {
    let mode = if choice.dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };

    let colors = THEME_COLORS
        .iter()
        .find(|(candidate, _)| *candidate == choice)
        .map(|(_, hex)| ThemeColors {
            background: c(hex[0]),
            foreground: c(hex[1]),
            muted_foreground: c(hex[2]),
            border: c(hex[3]),
            accent: c(hex[4]),
            secondary: c(hex[5]),
            danger: c(hex[6]),
            warning: c(hex[7]),
            success: c(hex[8]),
        })
        .expect("every ThemeChoice has a palette row");

    (mode, colors)
}

/// Applies the selected body font to GPUI Kit.
pub(crate) fn apply_font(choice: FontChoice, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.font_family = choice.name().into();
    });
}
