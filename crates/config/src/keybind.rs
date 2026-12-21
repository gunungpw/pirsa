//! Recordable key chords and the commands they can trigger.

use std::fmt;
use std::str::FromStr;

/// A key combination, such as Alt+Space or Ctrl+Alt+K.
///
/// Four modifier bools are the storage representation itself, so the
/// struct-level allow is deliberate (a Modifiers newtype would churn
/// every construction/parsing site for no invariant gain).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
    pub key: String,
}

impl KeyChord {
    /// A chord with no modifiers; add them with the `with_*` builders.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            logo: false,
            key: canonical_key(&key.into()),
        }
    }

    #[must_use]
    pub fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    #[must_use]
    pub fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    #[must_use]
    pub fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    #[must_use]
    pub fn with_logo(mut self) -> Self {
        self.logo = true;
        self
    }

    /// Applies whichever modifiers are set, in builder order — the one
    /// place conversions from platform key events funnel through, so
    /// chord construction cannot drift between the recorder paths.
    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // one param per modifier field
    pub fn with_modifiers(self, ctrl: bool, alt: bool, shift: bool, logo: bool) -> Self {
        let mut chord = self;
        if ctrl {
            chord = chord.with_ctrl();
        }
        if alt {
            chord = chord.with_alt();
        }
        if shift {
            chord = chord.with_shift();
        }
        if logo {
            chord = chord.with_logo();
        }
        chord
    }

    #[must_use]
    pub fn storage(&self) -> String {
        let mut parts = Vec::new();

        if self.ctrl {
            parts.push("ctrl".to_owned());
        }
        if self.alt {
            parts.push("alt".to_owned());
        }
        if self.shift {
            parts.push("shift".to_owned());
        }
        if self.logo {
            parts.push("logo".to_owned());
        }

        parts.push(normalize_key(&self.key));
        parts.join("+")
    }

    #[must_use]
    pub fn label(&self) -> String {
        let mut parts = Vec::new();

        if self.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        if self.logo {
            parts.push("Win".to_owned());
        }

        parts.push(self.key.clone());
        parts.join("+")
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label())
    }
}

impl FromStr for KeyChord {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut logo = false;
        let mut key = None;

        for part in value
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "logo" | "win" | "super" | "cmd" | "command" | "meta" => logo = true,
                other => key = Some(canonical_key(other)),
            }
        }

        match key {
            Some(key) if !key.is_empty() => Ok(Self {
                ctrl,
                alt,
                shift,
                logo,
                key,
            }),
            _ => Err(()),
        }
    }
}

fn canonical_key(value: &str) -> String {
    let lower = value.trim().to_ascii_lowercase();

    match lower.as_str() {
        " " | "space" | "spacebar" => "Space".to_owned(),
        "esc" | "escape" => "Esc".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "`" | "backtick" | "oem_3" => "`".to_owned(),
        "," | "comma" | "oem_comma" => ",".to_owned(),
        "." | "period" | "oem_period" => ".".to_owned(),
        "/" | "slash" | "oem_2" => "/".to_owned(),
        ";" | "semicolon" | "oem_1" => ";".to_owned(),
        "[" | "bracketleft" | "oem_4" => "[".to_owned(),
        "]" | "bracketright" | "oem_6" => "]".to_owned(),
        "\\" | "backslash" | "oem_5" => "\\".to_owned(),
        "'" | "quote" | "oem_7" => "'".to_owned(),
        "-" | "minus" | "oem_minus" => "-".to_owned(),
        "=" | "equal" | "oem_plus" => "=".to_owned(),
        "backspace" | "delete" | "tab" | "home" | "end" | "pageup" | "pagedown" | "insert" => {
            title_case(&lower)
        }
        "up" | "arrowup" => "Up".to_owned(),
        "down" | "arrowdown" => "Down".to_owned(),
        "left" | "arrowleft" => "Left".to_owned(),
        "right" | "arrowright" => "Right".to_owned(),
        _ if lower.starts_with('f') && lower[1..].chars().all(|c| c.is_ascii_digit()) => {
            format!("F{}", &lower[1..])
        }
        _ if lower.len() == 1 => lower.to_uppercase(),
        _ => title_case(&lower),
    }
}

fn normalize_key(value: &str) -> String {
    canonical_key(value).to_ascii_lowercase()
}

fn title_case(value: &str) -> String {
    let mut characters = value.chars();

    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}

/// A command that can be assigned a key chord in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingAction {
    ToggleLauncher,
    Calculator,
    FileSearch,
    Clipboard,
    Unicode,
    NextFileFilter,
    PrevFileFilter,
    Settings,
    Quit,
    Refresh,
}

impl BindingAction {
    pub const ALL: &'static [Self] = &[
        Self::ToggleLauncher,
        Self::Calculator,
        Self::FileSearch,
        Self::Clipboard,
        Self::Unicode,
        Self::NextFileFilter,
        Self::PrevFileFilter,
        Self::Settings,
        Self::Quit,
        Self::Refresh,
    ];

    /// The built-in chord this action starts with, restored by Reset in
    /// Settings. Every action currently has one.
    #[must_use]
    pub fn default_chord(self) -> Option<KeyChord> {
        match self {
            Self::ToggleLauncher => Some(KeyChord::new("Space").with_alt()),
            Self::Calculator => Some(KeyChord::new("K").with_alt()),
            Self::FileSearch => Some(KeyChord::new("L").with_alt()),
            Self::Clipboard => Some(KeyChord::new("J").with_alt()),
            Self::Unicode => Some(KeyChord::new("U").with_alt()),
            Self::NextFileFilter => Some(KeyChord::new("W").with_ctrl()),
            Self::PrevFileFilter => Some(KeyChord::new("E").with_ctrl()),
            Self::Settings => Some(KeyChord::new(",").with_alt()),
            Self::Quit => Some(KeyChord::new("Q").with_ctrl()),
            Self::Refresh => Some(KeyChord::new("F5")),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ToggleLauncher => "Toggle launcher",
            Self::Calculator => "Calculator",
            Self::FileSearch => "File search",
            Self::Clipboard => "Clipboard",
            Self::Unicode => "Unicode symbols",
            Self::NextFileFilter => "Next file filter",
            Self::PrevFileFilter => "Previous file filter",
            Self::Settings => "Settings",
            Self::Quit => "Quit",
            Self::Refresh => "Refresh index",
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::ToggleLauncher => "toggle-launcher",
            Self::Calculator => "calculator",
            Self::FileSearch => "file-search",
            Self::Clipboard => "clipboard",
            Self::Unicode => "unicode",
            Self::NextFileFilter => "next-file-filter",
            Self::PrevFileFilter => "prev-file-filter",
            Self::Settings => "settings",
            Self::Quit => "quit",
            Self::Refresh => "refresh",
        }
    }

    #[must_use]
    pub const fn is_global(self) -> bool {
        matches!(
            self,
            Self::ToggleLauncher
                | Self::Calculator
                | Self::FileSearch
                | Self::Clipboard
                | Self::Unicode
        )
    }
}

impl fmt::Display for BindingAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_round_trip_through_storage() {
        for text in ["alt+space", "ctrl+alt+c", "shift+f5", "ctrl+,", "logo+q"] {
            let chord: KeyChord = text.parse().unwrap();
            assert_eq!(chord.storage(), text);
        }
    }

    #[test]
    fn labels_use_readable_names() {
        let chord: KeyChord = "alt+escape".parse().unwrap();
        assert_eq!(chord.label(), "Alt+Esc");
    }

    #[test]
    fn launcher_and_calculator_are_global_actions() {
        assert!(BindingAction::ToggleLauncher.is_global());
        assert!(BindingAction::Calculator.is_global());
        assert!(BindingAction::FileSearch.is_global());
        assert!(BindingAction::Clipboard.is_global());
        assert!(BindingAction::Unicode.is_global());
        assert_eq!(
            BindingAction::Unicode.default_chord(),
            Some(KeyChord::new("U").with_alt())
        );
        assert!(!BindingAction::Settings.is_global());
        assert!(!BindingAction::Quit.is_global());
        assert!(!BindingAction::Refresh.is_global());
    }

    #[test]
    fn every_action_has_a_unique_key() {
        let mut keys = Vec::new();

        for action in BindingAction::ALL {
            keys.push(action.key());
        }

        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), BindingAction::ALL.len());
    }
}
