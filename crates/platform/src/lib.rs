//! Windows integration: Start Menu apps, drives, fonts, folders, and windows.
//!
//! Global activation (hotkeys, single instance, tray, and request flags) lives
//! in pirsa-activation.

pub mod window;

use std::sync::atomic::{AtomicBool, Ordering};

use pirsa_config::keybind::KeyChord;
use pirsa_core::HotkeyStatus;

mod apps;
mod com;
mod console;
pub mod drives;
mod folder_picker;
mod folders;
mod local_fonts;
mod shell;
mod window_memory;

pub use apps::launch;
pub use console::attach_console;
pub use folder_picker::pick_async as pick_folder;
pub use folders::{open_path, reveal_path};
pub use local_fonts::{LocalFonts, local_fonts};
pub use shell::scan;
pub use window::show_fatal_error;

static START_VISIBLE: AtomicBool = AtomicBool::new(false);

/// Must be called once, before the GUI application is created.
///
/// If another launcher is already running, this notifies it and exits.
#[must_use]
pub fn init(
    toggle: KeyChord,
    calculator: Option<KeyChord>,
    files: Option<KeyChord>,
) -> HotkeyStatus {
    let status = pirsa_activation::start(toggle, calculator, files);
    shell::start();
    status
}

pub fn set_start_visible(visible: bool) {
    START_VISIBLE.store(visible, Ordering::Relaxed);
}

pub fn start_visible() -> bool {
    START_VISIBLE.load(Ordering::Relaxed)
}
