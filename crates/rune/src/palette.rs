//! The shell palette, sourced from the per-theme data
//! (`ThemeChoice::palette_hex`:
//! background, foreground, muted, border, accent, secondary,
//! danger, warning, success) so every bundled theme matches.

use pirsa_config::settings::{CornerRadius, ThemeChoice};
use rune::Color;

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) background: Color,
    pub(crate) foreground: Color,
    pub(crate) muted: Color,
    pub(crate) border: Color,
    pub(crate) accent: Color,
    pub(crate) secondary: Color,
    pub(crate) danger: Color,
    pub(crate) warning: Color,
    pub(crate) success: Color,
    /// Component radius tiers derived from the CornerRadius preset.
    pub(crate) radius_sm: f32,
    pub(crate) radius_md: f32,
    pub(crate) radius_lg: f32,
    pub(crate) radius_full: f32,
}

impl Palette {
    pub(crate) fn new(theme: ThemeChoice, corner_radius: CornerRadius) -> Self {
        let p = theme.palette_hex();
        // Decode the sRGB hex triples straight to Rune's linear Color
        // (no per-color format!/parse allocation in the theme grid).
        let color = |hex: u32| Color {
            r: rune::color::srgb_decode(((hex >> 16) & 0xff) as f32 / 255.0),
            g: rune::color::srgb_decode(((hex >> 8) & 0xff) as f32 / 255.0),
            b: rune::color::srgb_decode((hex & 0xff) as f32 / 255.0),
            a: 1.0,
        };
        Self {
            background: color(p[0]),
            foreground: color(p[1]),
            muted: color(p[2]),
            border: color(p[3]),
            accent: color(p[4]),
            secondary: color(p[5]),
            danger: color(p[6]),
            warning: color(p[7]),
            success: color(p[8]),
            radius_sm: corner_radius.radius() / 2.0,
            radius_md: corner_radius.radius(),
            radius_lg: corner_radius.radius_lg(),
            radius_full: if corner_radius == CornerRadius::Square {
                0.0
            } else {
                9999.0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_radius_updates_palette_tiers() {
        let m = Palette::new(ThemeChoice::Dark, CornerRadius::Medium);
        let square = Palette::new(ThemeChoice::Dark, CornerRadius::Square);
        let large = Palette::new(ThemeChoice::Dark, CornerRadius::Large);
        assert_eq!((m.radius_sm, m.radius_md, m.radius_lg), (3.0, 6.0, 8.0));
        assert_eq!(
            (
                square.radius_sm,
                square.radius_md,
                square.radius_lg,
                square.radius_full
            ),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            (large.radius_sm, large.radius_md, large.radius_lg),
            (4.5, 9.0, 12.0)
        );
    }

    /// Ignored timing probe (Phase 1 palette-cache measurement, 2026-12-24):
    /// measured ~727–740 ns per `Palette::new` in release — negligible per
    /// frame (one launcher palette, plus 9 theme preview cards in Settings),
    /// so no palette cache was added. Re-run explicitly to re-check:
    /// `cargo test -p pirsa-rune palette_new_timing_probe --release -- --ignored --nocapture`
    #[test]
    #[ignore = "timing probe; run explicitly with --ignored"]
    fn palette_new_timing_probe() {
        use std::hint::black_box;
        use std::time::Instant;

        let iterations = 1_000_000_u32;
        let start = Instant::now();
        let mut sink = 0.0_f32;
        for i in 0..iterations {
            let theme = ThemeChoice::ALL[(i as usize) % ThemeChoice::ALL.len()];
            let radius = CornerRadius::ALL[(i as usize) % CornerRadius::ALL.len()];
            let palette = Palette::new(theme, radius);
            sink += palette.background.r + palette.radius_md;
        }
        let elapsed = start.elapsed();
        let calibrated = black_box(sink);
        eprintln!(
            "Palette::new: {iterations} iterations in {elapsed:?} ({:.1} ns each, sink={calibrated})",
            elapsed.as_nanos() as f64 / f64::from(iterations),
        );
    }
}
