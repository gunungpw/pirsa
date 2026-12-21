//! Pirsa's bundled Material SVG icons rasterized once through
//! Rune's `ImageCache` and drawn as alpha masks tinted per theme
//! color (the Rune equivalent of GPUI's `svg().data(...)`).

use std::sync::{Arc, OnceLock};

use pirsa::app::{Mode, SettingsCategory};
use rune::{Color, El, ImageCache, Pixels, el};

const SEARCH_SVG: &[u8] = include_bytes!("../../../assets/material/search.svg");
const FOLDER_SVG: &[u8] = include_bytes!("../../../assets/material/folder.svg");
const CALCULATOR_SVG: &[u8] = include_bytes!("../../../assets/material/calculator.svg");
const CLIPBOARD_SVG: &[u8] = include_bytes!("../../../assets/material/clipboard.svg");
const CLOSE_SVG: &[u8] = include_bytes!("../../../assets/material/close.svg");
const DELETE_SVG: &[u8] = include_bytes!("../../../assets/material/delete.svg");
const SETTINGS_SVG: &[u8] = include_bytes!("../../../assets/material/settings.svg");
const QUIT_SVG: &[u8] = include_bytes!("../../../assets/material/power_settings_new.svg");
const PALETTE_SVG: &[u8] = include_bytes!("../../../assets/material/palette.svg");
const KEYBOARD_SVG: &[u8] = include_bytes!("../../../assets/material/keyboard.svg");
const BUILD_SVG: &[u8] = include_bytes!("../../../assets/material/build.svg");
const RESTART_SVG: &[u8] = include_bytes!("../../../assets/material/restart_alt.svg");
const ARROW_SVG: &[u8] = include_bytes!("../../../assets/material/arrow_forward.svg");
const UNICODE_SVG: &[u8] = include_bytes!("../../../assets/material/unicode.svg");

/// Every launcher/settings icon, rasterized at 64×64 so drawing at
/// 14–24 pt stays crisp on scaled displays.
pub(crate) struct Icons {
    pub(crate) search: Pixels,
    pub(crate) folder: Pixels,
    pub(crate) calculator: Pixels,
    pub(crate) clipboard: Pixels,
    pub(crate) close: Pixels,
    pub(crate) delete: Pixels,
    pub(crate) settings: Pixels,
    pub(crate) quit: Pixels,
    pub(crate) palette: Pixels,
    pub(crate) keyboard: Pixels,
    pub(crate) build: Pixels,
    pub(crate) restart: Pixels,
    pub(crate) arrow: Pixels,
    pub(crate) unicode: Pixels,
}

fn rasterize(cache: &ImageCache, bytes: &[u8]) -> Pixels {
    let image = cache.svg(bytes.to_vec(), 32.0, 2.0);
    let _ = image.wait();
    image.pixels().clone()
}

/// Loads and caches all icons once per process.
pub(crate) fn set() -> &'static Icons {
    static ICONS: OnceLock<Icons> = OnceLock::new();
    ICONS.get_or_init(|| {
        let cache = ImageCache::new(Arc::new(|| {}));
        Icons {
            search: rasterize(&cache, SEARCH_SVG),
            folder: rasterize(&cache, FOLDER_SVG),
            calculator: rasterize(&cache, CALCULATOR_SVG),
            clipboard: rasterize(&cache, CLIPBOARD_SVG),
            close: rasterize(&cache, CLOSE_SVG),
            delete: rasterize(&cache, DELETE_SVG),
            settings: rasterize(&cache, SETTINGS_SVG),
            quit: rasterize(&cache, QUIT_SVG),
            palette: rasterize(&cache, PALETTE_SVG),
            keyboard: rasterize(&cache, KEYBOARD_SVG),
            build: rasterize(&cache, BUILD_SVG),
            restart: rasterize(&cache, RESTART_SVG),
            arrow: rasterize(&cache, ARROW_SVG),
            unicode: rasterize(&cache, UNICODE_SVG),
        }
    })
}

pub(crate) fn mode_icon(mode: Mode) -> &'static Pixels {
    let icons = set();
    match mode {
        Mode::Search => &icons.search,
        Mode::Files => &icons.folder,
        Mode::Calculator => &icons.calculator,
        Mode::Clipboard => &icons.clipboard,
        Mode::Unicode => &icons.unicode,
    }
}

pub(crate) fn category_icon(category: SettingsCategory) -> &'static Pixels {
    let icons = set();
    match category {
        SettingsCategory::Appearance => &icons.palette,
        SettingsCategory::Keybindings => &icons.keyboard,
        SettingsCategory::FileSearch => &icons.folder,
        SettingsCategory::Maintenance => &icons.build,
    }
}

/// One SVG icon drawn as a tinted alpha mask at `size` points.
pub(crate) fn icon(pixels: &Pixels, color: Color, size: f32) -> El {
    el().size(size, size).pixels(pixels).pixels_tint(color)
}
