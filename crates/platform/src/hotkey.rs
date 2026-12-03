//! Global hotkey handling.
//!
//! The chosen chord is registered system-wide on a dedicated thread with its
//! own message loop. This is the same mechanism Windows exposes through
//! RegisterHotKey, so it is reliable and needs no keyboard hook.
//!
//! The settings window can change the chord at runtime. The thread that owns
//! the registration receives a posted message, unregisters the old binding,
//! and registers the new one. If the new chord is already taken, the old one
//! is restored so the launcher stays reachable.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_APP, WM_HOTKEY,
};

use tokio::sync::oneshot;

use pirsa_core::HotkeyStatus;
use pirsa_core::keybind::KeyChord;
use pirsa_core::util::log;

use crate::request_toggle;

const HOTKEY_ID: i32 = 0x4C55;
const CHANGE_HOTKEY_MESSAGE: u32 = WM_APP + 1;
const CHANGE_TIMEOUT: Duration = Duration::from_millis(1_500);

static STATUS: AtomicU8 = AtomicU8::new(HotkeyStatus::Pending as u8);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PENDING: Mutex<Option<(KeyChord, oneshot::Sender<HotkeyStatus>)>> = Mutex::new(None);

pub fn status() -> HotkeyStatus {
    match STATUS.load(Ordering::Relaxed) {
        1 => HotkeyStatus::Ready,
        2 => HotkeyStatus::Unavailable,
        _ => HotkeyStatus::Pending,
    }
}

/// Starts the hotkey thread with `initial` and waits briefly for readiness.
pub fn start(initial: KeyChord) -> HotkeyStatus {
    let (sender, receiver) = mpsc::channel();

    let spawn = thread::Builder::new()
        .name("pirsa-hotkeys".to_owned())
        .spawn(move || hotkey_thread(initial, sender));

    if let Err(error) = spawn {
        log(format!("Could not start the hotkey thread: {error}"));
        STATUS.store(HotkeyStatus::Unavailable as u8, Ordering::Relaxed);
        return HotkeyStatus::Unavailable;
    }

    if let Ok(status) = receiver.recv_timeout(CHANGE_TIMEOUT) {
        status
    } else {
        STATUS.store(HotkeyStatus::Unavailable as u8, Ordering::Relaxed);
        HotkeyStatus::Unavailable
    }
}

/// Changes the global chord while the launcher is running.
pub async fn set(chord: KeyChord) -> HotkeyStatus {
    let thread_id = THREAD_ID.load(Ordering::Relaxed);

    if thread_id == 0 {
        log("hotkey thread is not running; cannot change the hotkey");
        return HotkeyStatus::Unavailable;
    }

    let (sender, receiver) = oneshot::channel();
    *pending() = Some((chord, sender));

    let posted =
        unsafe { PostThreadMessageW(thread_id, CHANGE_HOTKEY_MESSAGE, WPARAM(0), LPARAM(0)) };

    if let Err(error) = posted {
        let _ = pending().take();
        log(format!(
            "could not ask the hotkey thread to change: {error}"
        ));
        return HotkeyStatus::Unavailable;
    }

    match tokio::time::timeout(CHANGE_TIMEOUT, receiver).await {
        Ok(Ok(status)) => status,
        Ok(Err(_)) => {
            log("the hotkey thread dropped its change reply");
            HotkeyStatus::Unavailable
        }
        Err(_) => {
            log("hotkey thread did not answer the change request");
            HotkeyStatus::Unavailable
        }
    }
}

fn pending() -> MutexGuard<'static, Option<(KeyChord, oneshot::Sender<HotkeyStatus>)>> {
    PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn hotkey_thread(initial: KeyChord, sender: mpsc::Sender<HotkeyStatus>) {
    let mut queue_message = MSG::default();
    unsafe {
        let _ = PeekMessageW(&raw mut queue_message, None, 0, 0, PM_NOREMOVE);
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);

    let mut current = initial.clone();
    let mut registered = register(&initial);
    let status = if registered {
        HotkeyStatus::Ready
    } else {
        log(format!(
            "{} could not be registered: {}",
            initial.label(),
            std::io::Error::last_os_error()
        ));
        HotkeyStatus::Unavailable
    };

    STATUS.store(status as u8, Ordering::Relaxed);
    let _ = sender.send(status);
    log(format!("hotkey status: {status:?} ({})", current.label()));

    let mut message = MSG::default();

    loop {
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) };

        if result.0 <= 0 {
            break;
        }

        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if message.message == WM_HOTKEY && message.wParam.0 as i32 == HOTKEY_ID {
                request_toggle();
            } else if message.message == CHANGE_HOTKEY_MESSAGE {
                let request = pending().take();

                if let Some((chord, reply)) = request {
                    let status = change(&mut current, &mut registered, chord);
                    STATUS.store(status as u8, Ordering::Relaxed);
                    let _ = reply.send(status);
                }
            }

            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }));

        if handled.is_err() {
            log("hotkey thread handler panicked; continuing");
        }
    }

    if registered {
        unsafe {
            let _ = UnregisterHotKey(None, HOTKEY_ID);
        }
    }

    THREAD_ID.store(0, Ordering::Relaxed);
}

fn change(current: &mut KeyChord, registered: &mut bool, next: KeyChord) -> HotkeyStatus {
    if *registered && next == *current {
        return HotkeyStatus::Ready;
    }

    if *registered {
        unsafe {
            let _ = UnregisterHotKey(None, HOTKEY_ID);
        }
        *registered = false;
    }

    if register(&next) {
        *current = next;
        *registered = true;
        log(format!("hotkey changed to {}", current.label()));
        HotkeyStatus::Ready
    } else {
        log(format!(
            "{} could not be registered: {}",
            next.label(),
            std::io::Error::last_os_error()
        ));

        *registered = register(current);

        if *registered {
            log(format!("kept {}", current.label()));
        } else {
            log("no global hotkey is active");
        }

        HotkeyStatus::Unavailable
    }
}

fn register(chord: &KeyChord) -> bool {
    let Some((modifiers, key)) = binding(chord) else {
        log(format!(
            "{} has no Windows virtual-key mapping",
            chord.label()
        ));
        return false;
    };

    unsafe { RegisterHotKey(None, HOTKEY_ID, modifiers | MOD_NOREPEAT, key).is_ok() }
}

fn binding(chord: &KeyChord) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut modifiers = HOT_KEY_MODIFIERS::default();

    if chord.ctrl {
        modifiers |= MOD_CONTROL;
    }
    if chord.alt {
        modifiers |= MOD_ALT;
    }
    if chord.shift {
        modifiers |= MOD_SHIFT;
    }
    if chord.logo {
        modifiers |= MOD_WIN;
    }

    Some((modifiers, virtual_key(&chord.key)?))
}

fn virtual_key(key: &str) -> Option<u32> {
    match key.trim().to_ascii_lowercase().as_str() {
        "backspace" => Some(0x08),
        "tab" => Some(0x09),
        "enter" => Some(0x0D),
        "esc" | "escape" => Some(0x1B),
        "space" => Some(0x20),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "left" | "arrowleft" => Some(0x25),
        "up" | "arrowup" => Some(0x26),
        "right" | "arrowright" => Some(0x27),
        "down" | "arrowdown" => Some(0x28),
        "insert" => Some(0x2D),
        "delete" => Some(0x2E),
        "`" | "backtick" => Some(0xC0),
        "," | "comma" => Some(0xBC),
        "." | "period" => Some(0xBE),
        "/" | "slash" => Some(0xBF),
        ";" | "semicolon" => Some(0xBA),
        "[" | "bracketleft" => Some(0xDB),
        "]" | "bracketright" => Some(0xDD),
        "\\" | "backslash" => Some(0xDC),
        "'" | "quote" => Some(0xDE),
        "-" | "minus" => Some(0xBD),
        "=" | "equal" => Some(0xBB),
        value if value.len() == 1 && value.as_bytes()[0].is_ascii_digit() => {
            Some(0x30 + u32::from(value.as_bytes()[0] - b'0'))
        }
        value if value.len() == 1 && value.as_bytes()[0].is_ascii_lowercase() => {
            Some(0x41 + u32::from(value.as_bytes()[0] - b'a'))
        }
        value
            if value.starts_with('f')
                && value[1..].chars().all(|c| c.is_ascii_digit())
                && value[1..]
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            Some(0x70 + value[1..].parse::<u32>().unwrap() - 1)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_space_maps_to_windows_binding() {
        let chord: KeyChord = "alt+space".parse().unwrap();
        let (modifiers, key) = binding(&chord).unwrap();
        assert_eq!(modifiers, MOD_ALT);
        assert_eq!(key, 0x20);
    }

    #[test]
    fn arbitrary_keys_have_virtual_key_mappings() {
        for (text, expected) in [("ctrl+alt+c", 0x43), ("f5", 0x74), ("ctrl+comma", 0xBC)] {
            let chord: KeyChord = text.parse().unwrap();
            assert_eq!(binding(&chord).unwrap().1, expected);
        }
    }
}
