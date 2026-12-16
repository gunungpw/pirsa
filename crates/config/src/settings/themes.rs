//! Theme choices offered in the settings window.

use std::fmt;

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
pub(super) struct ThemeMeta {
    pub(super) choice: ThemeChoice,
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) dark: bool,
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
    pub(super) const THEMES: &'static [ThemeMeta] = &[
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

    pub(super) fn from_key(value: &str) -> Option<Self> {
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
