//! Process-wide requests from hotkeys, the tray, and a second launcher instance.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::Notify;

// SeqCst throughout: these flags cross thread/process boundaries at
// human rates, so contention is irrelevant and subtle ordering choices
// would buy nothing.
static TOGGLE_REQUESTED: AtomicBool = AtomicBool::new(false);
static CALC_REQUESTED: AtomicBool = AtomicBool::new(false);
static FILES_REQUESTED: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_REQUESTED: AtomicBool = AtomicBool::new(false);
static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
static SETTINGS_REQUESTED: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_CHANGED_REQUESTED: AtomicBool = AtomicBool::new(false);
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static SIGNAL: OnceLock<Notify> = OnceLock::new();

/// Requests collected from the hotkey thread, the clipboard listener, a second
/// launcher process, or the installer. Reading them clears each flag, so a
/// request is handled once. The flags are the request vocabulary itself, so
/// the excessive-bools allow is deliberate.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Requests {
    pub show: bool,
    pub toggle: bool,
    pub calculator: bool,
    pub files: bool,
    pub clipboard: bool,
    pub clipboard_changed: bool,
    pub settings: bool,
    pub quit: bool,
}

pub fn request_show() {
    SHOW_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_toggle() {
    TOGGLE_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_calculator() {
    CALC_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_files() {
    FILES_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_clipboard() {
    CLIPBOARD_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_settings() {
    SETTINGS_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

/// Posted by the Win32 clipboard-format listener when the system clipboard
/// changes; the shell then reads the new text on the UI thread.
pub fn request_clipboard_changed() {
    CLIPBOARD_CHANGED_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

pub fn request_quit() {
    QUIT_REQUESTED.store(true, Ordering::SeqCst);
    signal();
}

/// Returns the notifier that wakes up the platform bridge.
#[must_use]
pub fn subscribe() -> &'static Notify {
    signal_notifier()
}

/// Wakes anyone waiting on [`subscribe`] without setting a request flag.
/// Used by the UI shell to signal locally queued window commands.
pub fn wake_waiters() {
    signal();
}

/// Returns every pending request and clears the flags.
pub fn take_requests() -> Requests {
    Requests {
        show: SHOW_REQUESTED.swap(false, Ordering::SeqCst),
        toggle: TOGGLE_REQUESTED.swap(false, Ordering::SeqCst),
        calculator: CALC_REQUESTED.swap(false, Ordering::SeqCst),
        files: FILES_REQUESTED.swap(false, Ordering::SeqCst),
        clipboard: CLIPBOARD_REQUESTED.swap(false, Ordering::SeqCst),
        clipboard_changed: CLIPBOARD_CHANGED_REQUESTED.swap(false, Ordering::SeqCst),
        settings: SETTINGS_REQUESTED.swap(false, Ordering::SeqCst),
        quit: QUIT_REQUESTED.swap(false, Ordering::SeqCst),
    }
}

fn signal_notifier() -> &'static Notify {
    SIGNAL.get_or_init(Notify::new)
}

fn signal() {
    signal_notifier().notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_taken_exactly_once() {
        // Drain any residual state from other tests in this binary, then
        // exercise every producer in sequence (the flags are process-wide
        // statics, so this must stay a single test).
        let _ = take_requests();

        request_show();
        request_toggle();
        request_calculator();
        request_files();
        request_clipboard();
        request_clipboard_changed();
        request_settings();
        request_quit();

        assert_eq!(
            take_requests(),
            Requests {
                show: true,
                toggle: true,
                calculator: true,
                files: true,
                clipboard: true,
                clipboard_changed: true,
                settings: true,
                quit: true,
            }
        );
        assert_eq!(take_requests(), Requests::default(), "flags clear on take");

        wake_waiters();
        assert_eq!(
            take_requests(),
            Requests::default(),
            "waking waiters must not fabricate a request"
        );
        assert!(
            std::ptr::eq(subscribe(), subscribe()),
            "subscribers share the one notifier"
        );
    }
}
