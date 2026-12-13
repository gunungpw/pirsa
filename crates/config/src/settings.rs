//! Persistent appearance settings.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use crate::config::ConfigError;
use crate::keybind::{BindingAction, KeyChord};
use toml::{Table, Value};

/// A font offered by the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    SegoeUi,
    SegoeUiVariable,
    Arial,
    Calibri,
    Cambria,
    CascadiaCode,
    CascadiaMono,
    Consolas,
    Georgia,
    MicrosoftYaHei,
    Tahoma,
    TrebuchetMs,
    Verdana,
    /// A font family loaded from the user's local font directory
    /// (`~/.local/share/fonts`).
    Custom {
        family: &'static str,
        key: &'static str,
    },
}

impl FontChoice {
    pub const ALL: &'static [Self] = &[
        Self::SegoeUi,
        Self::SegoeUiVariable,
        Self::Arial,
        Self::Calibri,
        Self::Cambria,
        Self::CascadiaCode,
        Self::CascadiaMono,
        Self::Consolas,
        Self::Georgia,
        Self::MicrosoftYaHei,
        Self::Tahoma,
        Self::TrebuchetMs,
        Self::Verdana,
    ];

    /// The Windows font family name. Always static so it can feed
    /// GPUI text styles directly.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SegoeUi => "Segoe UI",
            Self::SegoeUiVariable => "Segoe UI Variable",
            Self::Arial => "Arial",
            Self::Calibri => "Calibri",
            Self::Cambria => "Cambria",
            Self::CascadiaCode => "Cascadia Code",
            Self::CascadiaMono => "Cascadia Mono",
            Self::Consolas => "Consolas",
            Self::Georgia => "Georgia",
            Self::MicrosoftYaHei => "Microsoft YaHei",
            Self::Tahoma => "Tahoma",
            Self::TrebuchetMs => "Trebuchet MS",
            Self::Verdana => "Verdana",
            Self::Custom { family, .. } => family,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::SegoeUi => "segoe-ui",
            Self::SegoeUiVariable => "segoe-ui-variable",
            Self::Arial => "arial",
            Self::Calibri => "calibri",
            Self::Cambria => "cambria",
            Self::CascadiaCode => "cascadia-code",
            Self::CascadiaMono => "cascadia-mono",
            Self::Consolas => "consolas",
            Self::Georgia => "georgia",
            Self::MicrosoftYaHei => "microsoft-yahei",
            Self::Tahoma => "tahoma",
            Self::TrebuchetMs => "trebuchet-ms",
            Self::Verdana => "verdana",
            Self::Custom { key, .. } => key,
        }
    }

    /// Creates a choice for a font family discovered in the user's local font
    /// directory. The family name is kept for the lifetime of the process so
    /// it can feed GPUI text styles, which require `'static` names.
    #[must_use]
    pub fn custom(family: &str) -> Self {
        let family = Box::leak(family.trim().to_owned().into_boxed_str());
        let key = Box::leak(format!("custom:{family}").into_boxed_str());

        Self::Custom { family, key }
    }

    fn from_key(value: &str) -> Option<Self> {
        let value = value.trim();

        if let Some(family) = value.strip_prefix("custom:") {
            let family = family.trim();

            return (!family.is_empty()).then(|| Self::custom(family));
        }

        let normalized = value.to_ascii_lowercase().replace(' ', "-");

        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.key() == normalized)
    }
}

impl fmt::Display for FontChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A theme offered in the settings window. There is intentionally no
/// "follow system" option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
    Nord,
    Dracula,
    GruvboxDark,
    CatppuccinMocha,
    TokyoNight,
    SolarizedLight,
    GruvboxLight,
    CatppuccinLatte,
    TokyoNightLight,
    OneDarkPro,
    NightOwl,
    MaterialTheme,
    MaterialPalenight,
    MaterialOcean,
    AyuDark,
    AyuMirage,
    Cobalt2,
    GitHubDark,
    GitHubDarkDimmed,
    SynthWave84,
    ShadesOfPurple,
    WinterIsComing,
    Horizon,
    EverforestDark,
    RosePine,
    RosePineMoon,
    Kanagawa,
    Monokai,
    SolarizedDark,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    TokyoNightStorm,
    DarkModern,
    Abyss,
    TomorrowNightBlue,
    GitHubLight,
    AyuLight,
    LightModern,
    QuietLight,
    OneLight,
    LightOwl,
    RosePineDawn,
}

/// One row of the theme metadata table: storage key, display label, and
/// light/dark classification for a [`ThemeChoice`].
struct ThemeMeta {
    choice: ThemeChoice,
    key: &'static str,
    label: &'static str,
    dark: bool,
}

impl ThemeChoice {
    pub const ALL: &'static [Self] = &[
        Self::Light,
        Self::Dark,
        Self::Nord,
        Self::Dracula,
        Self::GruvboxDark,
        Self::CatppuccinMocha,
        Self::TokyoNight,
        Self::SolarizedLight,
        Self::GruvboxLight,
        Self::CatppuccinLatte,
        Self::TokyoNightLight,
        Self::OneDarkPro,
        Self::NightOwl,
        Self::MaterialTheme,
        Self::MaterialPalenight,
        Self::MaterialOcean,
        Self::AyuDark,
        Self::AyuMirage,
        Self::Cobalt2,
        Self::GitHubDark,
        Self::GitHubDarkDimmed,
        Self::SynthWave84,
        Self::ShadesOfPurple,
        Self::WinterIsComing,
        Self::Horizon,
        Self::EverforestDark,
        Self::RosePine,
        Self::RosePineMoon,
        Self::Kanagawa,
        Self::Monokai,
        Self::SolarizedDark,
        Self::CatppuccinFrappe,
        Self::CatppuccinMacchiato,
        Self::TokyoNightStorm,
        Self::DarkModern,
        Self::Abyss,
        Self::TomorrowNightBlue,
        Self::GitHubLight,
        Self::AyuLight,
        Self::LightModern,
        Self::QuietLight,
        Self::OneLight,
        Self::LightOwl,
        Self::RosePineDawn,
    ];

    /// Single metadata table behind `key()`/`label()`/`dark()`: adding a
    /// theme is one row here plus one `ALL` entry (a completeness test
    /// pins the two lists together). `dark` drives the GPUI light/dark
    /// mode selection, which previously kept its own variant list.
    const THEMES: &'static [ThemeMeta] = &[
        ThemeMeta {
            choice: Self::Light,
            key: "light",
            label: "Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::Dark,
            key: "dark",
            label: "Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Nord,
            key: "nord",
            label: "Nord",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Dracula,
            key: "dracula",
            label: "Dracula",
            dark: true,
        },
        ThemeMeta {
            choice: Self::GruvboxDark,
            key: "gruvbox-dark",
            label: "Gruvbox Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::CatppuccinMocha,
            key: "catppuccin-mocha",
            label: "Catppuccin Mocha",
            dark: true,
        },
        ThemeMeta {
            choice: Self::TokyoNight,
            key: "tokyo-night",
            label: "Tokyo Night",
            dark: true,
        },
        ThemeMeta {
            choice: Self::SolarizedLight,
            key: "solarized-light",
            label: "Solarized Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::GruvboxLight,
            key: "gruvbox-light",
            label: "Gruvbox Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::CatppuccinLatte,
            key: "catppuccin-latte",
            label: "Catppuccin Latte",
            dark: false,
        },
        ThemeMeta {
            choice: Self::TokyoNightLight,
            key: "tokyo-night-light",
            label: "Tokyo Night Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::OneDarkPro,
            key: "one-dark-pro",
            label: "One Dark Pro",
            dark: true,
        },
        ThemeMeta {
            choice: Self::NightOwl,
            key: "night-owl",
            label: "Night Owl",
            dark: true,
        },
        ThemeMeta {
            choice: Self::MaterialTheme,
            key: "material-theme",
            label: "Material Theme",
            dark: true,
        },
        ThemeMeta {
            choice: Self::MaterialPalenight,
            key: "material-palenight",
            label: "Material Palenight",
            dark: true,
        },
        ThemeMeta {
            choice: Self::MaterialOcean,
            key: "material-ocean",
            label: "Material Ocean",
            dark: true,
        },
        ThemeMeta {
            choice: Self::AyuDark,
            key: "ayu-dark",
            label: "Ayu Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::AyuMirage,
            key: "ayu-mirage",
            label: "Ayu Mirage",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Cobalt2,
            key: "cobalt2",
            label: "Cobalt2",
            dark: true,
        },
        ThemeMeta {
            choice: Self::GitHubDark,
            key: "github-dark",
            label: "GitHub Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::GitHubDarkDimmed,
            key: "github-dark-dimmed",
            label: "GitHub Dark Dimmed",
            dark: true,
        },
        ThemeMeta {
            choice: Self::SynthWave84,
            key: "synthwave-84",
            label: "SynthWave '84",
            dark: true,
        },
        ThemeMeta {
            choice: Self::ShadesOfPurple,
            key: "shades-of-purple",
            label: "Shades of Purple",
            dark: true,
        },
        ThemeMeta {
            choice: Self::WinterIsComing,
            key: "winter-is-coming",
            label: "Winter Is Coming",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Horizon,
            key: "horizon",
            label: "Horizon",
            dark: true,
        },
        ThemeMeta {
            choice: Self::EverforestDark,
            key: "everforest-dark",
            label: "Everforest Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::RosePine,
            key: "rose-pine",
            label: "Rosé Pine",
            dark: true,
        },
        ThemeMeta {
            choice: Self::RosePineMoon,
            key: "rose-pine-moon",
            label: "Rosé Pine Moon",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Kanagawa,
            key: "kanagawa",
            label: "Kanagawa",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Monokai,
            key: "monokai",
            label: "Monokai",
            dark: true,
        },
        ThemeMeta {
            choice: Self::SolarizedDark,
            key: "solarized-dark",
            label: "Solarized Dark",
            dark: true,
        },
        ThemeMeta {
            choice: Self::CatppuccinFrappe,
            key: "catppuccin-frappe",
            label: "Catppuccin Frappé",
            dark: true,
        },
        ThemeMeta {
            choice: Self::CatppuccinMacchiato,
            key: "catppuccin-macchiato",
            label: "Catppuccin Macchiato",
            dark: true,
        },
        ThemeMeta {
            choice: Self::TokyoNightStorm,
            key: "tokyo-night-storm",
            label: "Tokyo Night Storm",
            dark: true,
        },
        ThemeMeta {
            choice: Self::DarkModern,
            key: "dark-modern",
            label: "Dark Modern",
            dark: true,
        },
        ThemeMeta {
            choice: Self::Abyss,
            key: "abyss",
            label: "Abyss",
            dark: true,
        },
        ThemeMeta {
            choice: Self::TomorrowNightBlue,
            key: "tomorrow-night-blue",
            label: "Tomorrow Night Blue",
            dark: true,
        },
        ThemeMeta {
            choice: Self::GitHubLight,
            key: "github-light",
            label: "GitHub Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::AyuLight,
            key: "ayu-light",
            label: "Ayu Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::LightModern,
            key: "light-modern",
            label: "Light Modern",
            dark: false,
        },
        ThemeMeta {
            choice: Self::QuietLight,
            key: "quiet-light",
            label: "Quiet Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::OneLight,
            key: "one-light",
            label: "One Light",
            dark: false,
        },
        ThemeMeta {
            choice: Self::LightOwl,
            key: "light-owl",
            label: "Light Owl",
            dark: false,
        },
        ThemeMeta {
            choice: Self::RosePineDawn,
            key: "rose-pine-dawn",
            label: "Rosé Pine Dawn",
            dark: false,
        },
    ];

    fn meta(self) -> &'static ThemeMeta {
        Self::THEMES
            .iter()
            .find(|meta| meta.choice == self)
            .expect("every ThemeChoice has a THEMES row")
    }

    /// Whether this theme is a dark palette (drives light/dark mode
    /// selection in the UI layer).
    #[must_use]
    pub fn dark(self) -> bool {
        self.meta().dark
    }

    #[must_use]
    pub fn key(self) -> &'static str {
        self.meta().key
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        self.meta().label
    }

    fn from_key(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(' ', "-");

        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.key() == normalized)
    }
}

impl fmt::Display for ThemeChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Corner radius preset for windows, cards, and controls.
///
/// Medium preserves the historical look (6px controls, 8px large
/// surfaces, 10px window corners); every other preset scales all three
/// tiers together, and Square removes rounding everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerRadius {
    Square,
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl CornerRadius {
    pub const ALL: &'static [Self] = &[
        Self::Square,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Small => "s",
            Self::Medium => "m",
            Self::Large => "l",
            Self::ExtraLarge => "xl",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
            Self::ExtraLarge => "XL",
        }
    }

    /// Base corner radius in pixels, for controls and medium surfaces.
    #[must_use]
    pub const fn radius(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 3.,
            Self::Medium => 6.,
            Self::Large => 9.,
            Self::ExtraLarge => 12.,
        }
    }

    /// Corner radius in pixels for large surfaces such as cards.
    #[must_use]
    pub const fn radius_lg(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 4.,
            Self::Medium => 8.,
            Self::Large => 12.,
            Self::ExtraLarge => 16.,
        }
    }

    /// Corner radius in pixels for the window itself.
    #[must_use]
    pub const fn window_radius(self) -> f32 {
        match self {
            Self::Square => 0.,
            Self::Small => 4.,
            Self::Medium => 10.,
            Self::Large => 12.,
            Self::ExtraLarge => 16.,
        }
    }

    fn from_key(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(' ', "-");

        match normalized.as_str() {
            "square" => Some(Self::Square),
            "s" | "small" => Some(Self::Small),
            "m" | "medium" => Some(Self::Medium),
            "l" | "large" => Some(Self::Large),
            "xl" | "extra-large" => Some(Self::ExtraLarge),
            _ => None,
        }
    }
}

impl fmt::Display for CornerRadius {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

pub type Bindings = HashMap<BindingAction, KeyChord>;

fn default_bindings() -> Bindings {
    [
        (
            BindingAction::ToggleLauncher,
            KeyChord::new("Space").with_alt(),
        ),
        (BindingAction::Calculator, KeyChord::new("K").with_alt()),
        (BindingAction::FileSearch, KeyChord::new("L").with_alt()),
        (BindingAction::Clipboard, KeyChord::new("J").with_alt()),
        (BindingAction::Settings, KeyChord::new(",").with_alt()),
        (BindingAction::Quit, KeyChord::new("Q").with_ctrl()),
        (BindingAction::Refresh, KeyChord::new("F5")),
    ]
    .into_iter()
    .collect()
}

/// User appearance settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Font used by the search field, headings, footer, and settings window.
    pub font: FontChoice,
    /// Font used for application names in the result list.
    pub app_name_font: FontChoice,
    /// Font used for the app category/detail text.
    pub category_font: FontChoice,
    pub theme: ThemeChoice,
    /// Corner radius preset for windows, cards, and controls.
    pub corner_radius: CornerRadius,
    /// Recordable key chords for launcher commands.
    pub bindings: Bindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: FontChoice::CascadiaMono,
            app_name_font: FontChoice::CascadiaMono,
            category_font: FontChoice::CascadiaMono,
            theme: ThemeChoice::Dark,
            corner_radius: CornerRadius::Medium,
            bindings: default_bindings(),
        }
    }
}

impl Settings {
    /// Loads settings from the shared TOML configuration file.
    #[must_use]
    pub fn load() -> Self {
        crate::config::load_settings()
    }

    /// Loads settings from an explicit TOML path.
    #[must_use]
    pub fn load_from(path: &Path) -> Self {
        crate::config::load_settings_from(path)
    }

    /// Persists settings to the shared TOML configuration file.
    ///
    /// The shared path honours the process-wide test override
    /// ([`crate::config::set_test_config_path`]); callers that must not
    /// touch the real file at all should use [`Self::save_to`] with an
    /// explicit path instead of relying on `cfg(test)` behaviour.
    pub fn save(&self) -> Result<(), ConfigError> {
        crate::config::save_settings(self)
    }

    /// Persists settings to an explicit TOML path, merging other sections.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        crate::config::save_settings_to(path, self)
    }

    pub(crate) fn from_table(table: &Table) -> Self {
        let mut settings = Self::default();
        let mut app_name_font = None;
        let mut category_font = None;

        if let Some(Value::Table(appearance)) = table.get("appearance") {
            // Present-but-invalid values fall back to defaults; log them so
            // a hand-edited file does not silently change appearance.
            let font_field = |key: &str| match appearance.get(key) {
                Some(Value::String(value)) => {
                    if let Some(font) = FontChoice::from_key(value) {
                        Some(font)
                    } else {
                        crate::util::log(format!("ignoring invalid {key} {value:?} in settings"));
                        None
                    }
                }
                Some(_) => {
                    crate::util::log(format!("ignoring non-string {key} in settings"));
                    None
                }
                None => None,
            };

            if let Some(font) = font_field("font") {
                settings.font = font;
            }
            app_name_font = font_field("app-name-font");
            category_font = font_field("category-font");

            match appearance.get("theme") {
                Some(Value::String(value)) => match ThemeChoice::from_key(value) {
                    Some(theme) => settings.theme = theme,
                    None => {
                        crate::util::log(format!("ignoring invalid theme {value:?} in settings"));
                    }
                },
                Some(_) => crate::util::log("ignoring non-string theme in settings"),
                None => {}
            }

            match appearance.get("corner-radius") {
                Some(Value::String(value)) => match CornerRadius::from_key(value) {
                    Some(radius) => settings.corner_radius = radius,
                    None => {
                        crate::util::log(format!(
                            "ignoring invalid corner-radius {value:?} in settings"
                        ));
                    }
                },
                Some(_) => crate::util::log("ignoring non-string corner-radius in settings"),
                None => {}
            }
        }

        if let Some(Value::Table(bindings_table)) = table.get("bindings") {
            for action in BindingAction::ALL {
                if let Some(Value::String(value)) = bindings_table.get(action.key()) {
                    if let Ok(chord) = value.parse::<KeyChord>() {
                        settings.bindings.insert(*action, chord);
                    } else {
                        crate::util::log(format!(
                            "ignoring invalid binding {}={value:?} in settings",
                            action.key()
                        ));
                    }
                }
            }
        }

        // Older files only had one font. It applied to everything.
        settings.app_name_font = app_name_font.unwrap_or(settings.font);
        settings.category_font = category_font.unwrap_or(settings.font);

        settings
    }

    pub(crate) fn write_table(&self, table: &mut Table) {
        let mut appearance = Table::new();
        let _ = appearance.insert("font".to_owned(), Value::String(self.font.key().to_owned()));
        let _ = appearance.insert(
            "app-name-font".to_owned(),
            Value::String(self.app_name_font.key().to_owned()),
        );
        let _ = appearance.insert(
            "category-font".to_owned(),
            Value::String(self.category_font.key().to_owned()),
        );
        let _ = appearance.insert(
            "theme".to_owned(),
            Value::String(self.theme.key().to_owned()),
        );
        let _ = appearance.insert(
            "corner-radius".to_owned(),
            Value::String(self.corner_radius.key().to_owned()),
        );

        let mut bindings_table = Table::new();
        for action in BindingAction::ALL {
            if let Some(chord) = self.bindings.get(action) {
                let _ =
                    bindings_table.insert(action.key().to_owned(), Value::String(chord.storage()));
            }
        }
        let _ = table.insert("bindings".to_owned(), Value::Table(bindings_table));

        let _ = table.insert("appearance".to_owned(), Value::Table(appearance));
    }

    #[must_use]
    pub fn binding(&self, action: BindingAction) -> Option<&KeyChord> {
        self.bindings.get(&action)
    }

    /// Whether a chord is already assigned to a different action.
    #[must_use]
    pub fn binding_conflicts(&self, action: BindingAction, chord: &KeyChord) -> bool {
        self.bindings
            .iter()
            .any(|(other, existing)| *other != action && existing == chord)
    }

    /// Assigns a chord, rejecting duplicates used by another action.
    pub fn set_binding(&mut self, action: BindingAction, chord: KeyChord) -> bool {
        if self.binding_conflicts(action, &chord) {
            return false;
        }

        self.bindings.insert(action, chord);
        true
    }

    pub fn clear_binding(&mut self, action: BindingAction) {
        self.bindings.remove(&action);
    }

    /// Replaces font choices that are not in available with the first
    /// available choice. Returns true when a value changed.
    pub fn use_available_fonts(&mut self, available: &[FontChoice]) -> bool {
        let Some(fallback) = available.first().copied() else {
            return false;
        };

        let mut changed = false;

        for font in [
            &mut self.font,
            &mut self.app_name_font,
            &mut self.category_font,
        ] {
            if available.contains(font) {
                continue;
            }

            if let Some(replacement) = available
                .iter()
                .find(|choice| choice.name().eq_ignore_ascii_case(font.name()))
            {
                *font = *replacement;
            } else {
                *font = fallback;
            }

            changed = true;
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_path;

    fn settings_path() -> std::path::PathBuf {
        temp_path("pirsa-settings")
    }

    #[test]
    fn missing_file_uses_defaults() {
        let settings = Settings::load_from(&settings_path());

        assert_eq!(settings.font, FontChoice::CascadiaMono);
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert_eq!(settings.corner_radius, CornerRadius::Medium);
        assert_eq!(
            settings
                .binding(BindingAction::ToggleLauncher)
                .map(KeyChord::label),
            Some("Alt+Space".to_owned())
        );
        assert_eq!(
            settings
                .binding(BindingAction::FileSearch)
                .map(KeyChord::label),
            Some("Alt+L".to_owned())
        );
    }

    #[test]
    fn settings_round_trip() {
        let path = settings_path();
        let settings = Settings {
            font: FontChoice::Consolas,
            app_name_font: FontChoice::Georgia,
            category_font: FontChoice::CascadiaMono,
            theme: ThemeChoice::CatppuccinMocha,
            corner_radius: CornerRadius::Large,
            bindings: default_bindings(),
        };

        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);

        assert_eq!(loaded, settings);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn custom_fonts_round_trip() {
        let path = settings_path();
        let settings = Settings {
            app_name_font: FontChoice::custom("JetBrains Mono"),
            ..Settings::default()
        };

        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);

        assert_eq!(loaded.app_name_font, settings.app_name_font);
        assert_eq!(loaded.app_name_font.name(), "JetBrains Mono");
        assert_eq!(loaded.app_name_font.key(), "custom:JetBrains Mono");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn theme_metadata_table_covers_all_choices_in_order() {
        assert_eq!(ThemeChoice::THEMES.len(), ThemeChoice::ALL.len());
        for (meta, choice) in ThemeChoice::THEMES.iter().zip(ThemeChoice::ALL) {
            assert_eq!(meta.choice, *choice);
            assert_eq!(meta.key, choice.key());
            assert_eq!(meta.label, choice.label());
            assert_eq!(meta.dark, choice.dark());
        }

        let mut labels: Vec<&str> = ThemeChoice::ALL.iter().map(|t| t.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), ThemeChoice::ALL.len(), "labels are distinct");

        let light = ThemeChoice::ALL
            .iter()
            .filter(|choice| !choice.dark())
            .count();
        assert_eq!(light, 12, "the light-mode set must not drift silently");
    }

    #[test]
    fn all_theme_keys_round_trip_and_are_distinct() {
        let mut keys: Vec<&str> = ThemeChoice::ALL.iter().map(|t| t.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ThemeChoice::ALL.len());

        for choice in ThemeChoice::ALL {
            assert_eq!(ThemeChoice::from_key(choice.key()), Some(*choice));
        }
    }

    #[test]
    fn all_corner_radius_keys_round_trip_and_are_distinct() {
        let mut keys: Vec<&str> = CornerRadius::ALL.iter().map(|r| r.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), CornerRadius::ALL.len());

        let mut labels: Vec<&str> = CornerRadius::ALL.iter().map(|r| r.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), CornerRadius::ALL.len());

        for choice in CornerRadius::ALL {
            assert_eq!(CornerRadius::from_key(choice.key()), Some(*choice));
        }
        // Long names in a hand-edited file mean the same as the short keys.
        assert_eq!(CornerRadius::from_key("large"), Some(CornerRadius::Large));
        assert_eq!(
            CornerRadius::from_key(" Extra Large "),
            Some(CornerRadius::ExtraLarge)
        );
    }

    #[test]
    fn corner_radius_scales_grow_together_and_square_is_sharp() {
        assert_eq!(CornerRadius::Square.radius(), 0.);
        assert_eq!(CornerRadius::Square.radius_lg(), 0.);
        assert_eq!(CornerRadius::Square.window_radius(), 0.);

        for pair in CornerRadius::ALL.windows(2) {
            let (smaller, larger) = (pair[0], pair[1]);
            assert!(smaller.radius() < larger.radius(), "{smaller} < {larger}");
            assert!(
                smaller.radius_lg() < larger.radius_lg(),
                "{smaller} < {larger}"
            );
            assert!(
                smaller.window_radius() < larger.window_radius(),
                "{smaller} < {larger}"
            );
        }
    }

    #[test]
    fn invalid_corner_radius_falls_back_to_medium() {
        let path = settings_path();
        std::fs::write(&path, "[appearance]\ncorner-radius = \"huge\"\n").unwrap();

        let loaded = Settings::load_from(&path);

        assert_eq!(loaded.corner_radius, CornerRadius::Medium);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn labels_are_distinct_and_have_no_system_option() {
        let mut labels: Vec<&str> = ThemeChoice::ALL.iter().map(|t| t.label()).collect();
        labels.sort_unstable();
        labels.dedup();

        assert_eq!(labels.len(), ThemeChoice::ALL.len());
        assert!(
            !labels
                .iter()
                .any(|label| label.eq_ignore_ascii_case("system"))
        );
    }

    #[test]
    fn duplicate_bindings_are_rejected() {
        let mut settings = Settings::default();
        let chord = settings.binding(BindingAction::Calculator).unwrap().clone();

        assert!(!settings.set_binding(BindingAction::Settings, chord));
        assert!(settings.set_binding(BindingAction::Refresh, KeyChord::new("K").with_ctrl()));
        settings.clear_binding(BindingAction::Refresh);
        assert!(settings.binding(BindingAction::Refresh).is_none());
    }

    #[test]
    fn unavailable_fonts_are_replaced_with_an_installed_one() {
        let mut settings = Settings {
            font: FontChoice::CascadiaMono,
            app_name_font: FontChoice::CascadiaCode,
            category_font: FontChoice::Arial,
            ..Settings::default()
        };

        let changed = settings.use_available_fonts(&[FontChoice::SegoeUi, FontChoice::Arial]);

        assert!(changed);
        assert_eq!(settings.font, FontChoice::SegoeUi);
        assert_eq!(settings.app_name_font, FontChoice::SegoeUi);
        assert_eq!(settings.category_font, FontChoice::Arial);
    }

    #[test]
    fn available_fonts_are_kept() {
        let mut settings = Settings::default();
        let original = settings.clone();

        assert!(!settings.use_available_fonts(&[
            FontChoice::CascadiaMono,
            FontChoice::SegoeUi,
            FontChoice::Georgia,
        ]));
        assert_eq!(settings, original);
    }

    #[test]
    fn local_font_choices_are_kept_when_available() {
        let custom = FontChoice::custom("JetBrains Mono");
        let mut settings = Settings {
            app_name_font: custom,
            ..Settings::default()
        };

        assert!(!settings.use_available_fonts(&[
            FontChoice::CascadiaMono,
            FontChoice::SegoeUi,
            custom,
        ]));
        assert_eq!(settings.app_name_font, custom);
    }

    #[test]
    fn a_local_font_can_replace_a_builtin_with_the_same_family() {
        let local = FontChoice::custom("Cascadia Code");
        let mut settings = Settings {
            app_name_font: FontChoice::CascadiaCode,
            ..Settings::default()
        };

        let changed = settings.use_available_fonts(&[FontChoice::SegoeUi, local]);

        assert!(changed);
        assert_eq!(settings.app_name_font, local);
        assert_eq!(settings.app_name_font.name(), "Cascadia Code");
    }

    #[test]
    fn no_available_fonts_leaves_settings_alone() {
        let mut settings = Settings {
            app_name_font: FontChoice::Georgia,
            ..Settings::default()
        };
        let original = settings.clone();

        assert!(!settings.use_available_fonts(&[]));
        assert_eq!(settings, original);
    }
}
