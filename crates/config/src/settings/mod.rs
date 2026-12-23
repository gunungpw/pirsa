//! Persistent appearance settings.

use std::collections::HashMap;
use std::path::Path;

use crate::config::ConfigError;
use crate::keybind::{BindingAction, KeyChord};
use toml::{Table, Value};

mod corner;
mod fonts;
mod themes;

pub use corner::CornerRadius;
pub use fonts::FontChoice;
pub use themes::ThemeChoice;

/// Smallest `file_result_font_size` accepted from settings.
pub const FILE_RESULT_FONT_SIZE_MIN: u8 = 10;
/// Largest `file_result_font_size` accepted from settings.
pub const FILE_RESULT_FONT_SIZE_MAX: u8 = 24;
/// Default file-search result font size (logical pixels).
pub const FILE_RESULT_FONT_SIZE_DEFAULT: u8 = 14;

pub type Bindings = HashMap<BindingAction, KeyChord>;

fn default_bindings() -> Bindings {
    BindingAction::ALL
        .iter()
        .filter_map(|action| action.default_chord().map(|chord| (*action, chord)))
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
    /// Corner radius preset for cards and controls; the window corners
    /// themselves always follow the system setting.
    pub corner_radius: CornerRadius,
    /// Font size (logical pixels) used for file-search result rows.
    pub file_result_font_size: u8,
    /// Whether UI motion (transitions, fades, scroll glides) is enabled.
    /// When false, Rune's reduced-motion path lands changes instantly.
    pub animations: bool,
    /// Recordable key chords for launcher commands.
    pub bindings: Bindings,
    /// When true, clipboard changes are skipped (advanced past without
    /// being read or stored) until capture resumes.
    pub clipboard_paused: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: FontChoice::CascadiaMono,
            app_name_font: FontChoice::CascadiaMono,
            category_font: FontChoice::CascadiaMono,
            theme: ThemeChoice::Dark,
            corner_radius: CornerRadius::Medium,
            file_result_font_size: FILE_RESULT_FONT_SIZE_DEFAULT,
            animations: true,
            bindings: default_bindings(),
            clipboard_paused: false,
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

            match appearance.get("file-result-font-size") {
                Some(Value::Integer(value)) => {
                    let size = u8::try_from(*value).ok().filter(|size| {
                        (FILE_RESULT_FONT_SIZE_MIN..=FILE_RESULT_FONT_SIZE_MAX).contains(size)
                    });
                    match size {
                        Some(size) => settings.file_result_font_size = size,
                        None => {
                            crate::util::log(format!(
                                "ignoring out-of-range file-result-font-size {value} in settings"
                            ));
                        }
                    }
                }
                Some(_) => {
                    crate::util::log("ignoring non-integer file-result-font-size in settings");
                }
                None => {}
            }

            match appearance.get("animations") {
                Some(Value::Boolean(enabled)) => settings.animations = *enabled,
                Some(_) => {
                    crate::util::log("ignoring invalid animations in settings");
                }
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

        if let Some(Value::Table(clipboard)) = table.get("clipboard") {
            match clipboard.get("paused") {
                Some(Value::Boolean(paused)) => settings.clipboard_paused = *paused,
                Some(_) => {
                    crate::util::log("ignoring invalid clipboard.paused in settings");
                }
                None => {}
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
        let _ = appearance.insert(
            "file-result-font-size".to_owned(),
            Value::Integer(i64::from(self.file_result_font_size)),
        );
        let _ = appearance.insert("animations".to_owned(), Value::Boolean(self.animations));

        let mut bindings_table = Table::new();
        for action in BindingAction::ALL {
            if let Some(chord) = self.bindings.get(action) {
                let _ =
                    bindings_table.insert(action.key().to_owned(), Value::String(chord.storage()));
            }
        }
        let _ = table.insert("bindings".to_owned(), Value::Table(bindings_table));

        let mut clipboard_table = Table::new();
        let _ = clipboard_table.insert("paused".to_owned(), Value::Boolean(self.clipboard_paused));
        let _ = table.insert("clipboard".to_owned(), Value::Table(clipboard_table));

        let _ = table.insert("appearance".to_owned(), Value::Table(appearance));
    }

    /// Sets the file-search result font size, clamped to the accepted
    /// range.
    pub fn set_file_result_font_size(&mut self, size: u8) {
        self.file_result_font_size =
            size.clamp(FILE_RESULT_FONT_SIZE_MIN, FILE_RESULT_FONT_SIZE_MAX);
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
            settings.file_result_font_size,
            FILE_RESULT_FONT_SIZE_DEFAULT
        );
        assert!(settings.animations);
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
            file_result_font_size: 18,
            animations: false,
            bindings: default_bindings(),
            clipboard_paused: true,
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
        // The removed XL preset migrates to Large rather than Medium.
        assert_eq!(
            CornerRadius::from_key(" Extra Large "),
            Some(CornerRadius::Large)
        );
        assert_eq!(CornerRadius::from_key("xl"), Some(CornerRadius::Large));
    }

    #[test]
    fn corner_radius_scales_grow_together_and_square_is_sharp() {
        assert_eq!(CornerRadius::Square.radius(), 0.);
        assert_eq!(CornerRadius::Square.radius_lg(), 0.);

        for pair in CornerRadius::ALL.windows(2) {
            let (smaller, larger) = (pair[0], pair[1]);
            assert!(smaller.radius() < larger.radius(), "{smaller} < {larger}");
            assert!(
                smaller.radius_lg() < larger.radius_lg(),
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
    fn invalid_file_result_font_size_falls_back_to_default() {
        for raw in [
            "[appearance]\nfile-result-font-size = 99\n",
            "[appearance]\nfile-result-font-size = \"big\"\n",
        ] {
            let path = settings_path();
            std::fs::write(&path, raw).unwrap();

            let loaded = Settings::load_from(&path);

            assert_eq!(
                loaded.file_result_font_size, FILE_RESULT_FONT_SIZE_DEFAULT,
                "{raw:?}"
            );
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn invalid_animations_falls_back_to_enabled() {
        let path = settings_path();
        std::fs::write(&path, "[appearance]\nanimations = \"off\"\n").unwrap();

        let loaded = Settings::load_from(&path);

        assert!(loaded.animations);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn file_result_font_size_is_clamped_to_its_range() {
        let mut settings = Settings::default();

        settings.set_file_result_font_size(1);
        assert_eq!(settings.file_result_font_size, FILE_RESULT_FONT_SIZE_MIN);

        settings.set_file_result_font_size(100);
        assert_eq!(settings.file_result_font_size, FILE_RESULT_FONT_SIZE_MAX);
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
