//! Global hotkeys, single instance, tray icon, and the shared request queue.
//!
//! These pieces own one process-wide signal path: a chord or tray click posts
//! a request, and the GPUI shell drains it from its platform loop.

mod hotkey;
mod instance;
mod requests;
mod tray;

use pirsa_config::BindingAction;
use pirsa_config::keybind::KeyChord;
use pirsa_core::HotkeyStatus;

pub use hotkey::status as hotkey_status;
pub use requests::{
    Requests, request_calculator, request_clipboard, request_clipboard_changed, request_files,
    request_quit, request_settings, request_show, request_toggle, subscribe, take_requests,
    wake_waiters,
};

/// Claims the single instance and starts the tray and global hotkeys.
pub fn start(
    toggle: KeyChord,
    calculator: Option<KeyChord>,
    files: Option<KeyChord>,
    clipboard: Option<KeyChord>,
) -> HotkeyStatus {
    if !instance::claim() {
        instance::signal_existing();
        std::process::exit(0);
    }

    tray::start();

    let (show, quit) = instance::create_events();
    instance::watch(show, "show", request_show);
    instance::watch(quit, "quit", request_quit);

    let status = hotkey::start(hotkey::GlobalBindings {
        toggle: toggle.clone(),
        calculator,
        files,
        clipboard,
    });
    tray::set_tooltip(&format!("Pirsa — {}", toggle.label()));

    pirsa_config::util::log(format!("started (hotkey: {status:?}, {})", toggle.label()));

    status
}

/// Changes a system-wide binding and keeps the tray tooltip in sync.
pub async fn set_hotkey(action: BindingAction, chord: KeyChord) -> HotkeyStatus {
    let status = hotkey::set(action, chord.clone()).await;

    if status.available() && action == BindingAction::ToggleLauncher {
        tray::set_tooltip(&format!("Pirsa — {}", chord.label()));
    }

    status
}
