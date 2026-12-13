//! Windows integration: Start Menu apps, drives, fonts, folders, and windows.
//!
//! Global activation (hotkeys, single instance, tray, and request flags) lives
//! in pirsa-activation.

pub mod clipboard;
pub mod window;

use std::sync::atomic::{AtomicBool, Ordering};

use pirsa_config::keybind::KeyChord;
use pirsa_core::HotkeyStatus;

mod apps;
mod com;
mod console;
pub mod drives;
mod error;
mod folder_picker;
mod folders;
mod local_fonts;
mod shell;
mod window_placement;

pub use apps::launch;
pub use console::attach_console;
pub use error::PlatformError;
pub use folder_picker::pick_async as pick_folder;
pub use folders::{open_path, reveal_path};
pub use local_fonts::{LocalFonts, local_fonts};
pub use shell::scan;
pub use window::show_fatal_error;

static START_VISIBLE: AtomicBool = AtomicBool::new(false);

/// Encodes a string as a NUL-terminated UTF-16 buffer for Win32 calls.
pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Must be called once, before the GUI application is created.
///
/// If another launcher is already running, this notifies it and exits.
#[must_use]
pub fn init(
    toggle: KeyChord,
    calculator: Option<KeyChord>,
    files: Option<KeyChord>,
    clipboard: Option<KeyChord>,
) -> HotkeyStatus {
    let status = pirsa_activation::start(toggle, calculator, files, clipboard);
    shell::start();
    status
}

pub fn set_start_visible(visible: bool) {
    START_VISIBLE.store(visible, Ordering::Relaxed);
}

pub fn start_visible() -> bool {
    START_VISIBLE.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::wide;

    #[test]
    fn wide_is_utf16_with_a_null_terminator() {
        assert_eq!(wide(""), vec![0]);
        assert_eq!(wide("ab"), vec![97, 98, 0]);
        // Non-BMP input encodes as a surrogate pair before the terminator.
        assert_eq!(wide("\u{1F600}"), vec![0xD83D, 0xDE00, 0]);
    }

    #[test]
    fn wide_round_trips_through_from_utf16() {
        let text = "C:\\café\\file.txt";
        let encoded = wide(text);
        assert_eq!(encoded.last(), Some(&0));
        let decoded = String::from_utf16(&encoded[..encoded.len() - 1]).unwrap();
        assert_eq!(decoded, text);
    }
}
