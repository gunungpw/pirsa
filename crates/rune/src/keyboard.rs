//! Canonical key naming and chord matching shared by the launcher
//! root and the Settings window's binding recorder.

use std::borrow::Cow;

use pirsa_config::keybind::KeyChord;
use rune::{Key, KeyEvent};

/// Canonical lowercase key name for chord comparison. Borrowed whenever
/// the text is already lowercase (the common keystroke case), so a key
/// event allocates nothing unless its text actually needs lowercasing.
pub(crate) fn event_key_name(e: &KeyEvent) -> Option<Cow<'_, str>> {
    let name = match &e.key {
        Key::Text(text) if text == " " => Cow::Borrowed("space"),
        Key::Text(text) if text.chars().any(char::is_uppercase) => Cow::Owned(text.to_lowercase()),
        Key::Text(text) => Cow::Borrowed(text.as_str()),
        Key::Command(' ') => Cow::Borrowed("space"),
        Key::Command(ch) => Cow::Owned(ch.to_string()),
        Key::Enter => Cow::Borrowed("enter"),
        Key::Escape => Cow::Borrowed("escape"),
        Key::Delete => Cow::Borrowed("delete"),
        Key::Backspace => Cow::Borrowed("backspace"),
        Key::Tab => Cow::Borrowed("tab"),
        Key::PageUp => Cow::Borrowed("pageup"),
        Key::PageDown => Cow::Borrowed("pagedown"),
        Key::Home => Cow::Borrowed("home"),
        Key::End => Cow::Borrowed("end"),
        Key::Function(n) => Cow::Owned(format!("f{n}")),
        _ => return None,
    };
    Some(name)
}

/// Compares a chord's key against the canonical event name. The chord key
/// is lowercased on the fly instead of allocating a second string per
/// binding checked.
pub(crate) fn matches_chord(e: &KeyEvent, chord: &KeyChord, key_name: &str) -> bool {
    // On Windows Rune reports Ctrl both as `mods.ctrl`/`mods.cmd`
    // and as `Key::Command(ch)` for shortcut letters.
    let ctrl = e.mods.ctrl || e.mods.cmd || matches!(e.key, Key::Command(_));
    chord
        .key
        .chars()
        .flat_map(char::to_lowercase)
        .eq(key_name.chars())
        && chord.ctrl == ctrl
        && chord.alt == e.mods.alt
        && (!chord.shift || e.mods.shift)
        && chord.logo == e.mods.logo
}
