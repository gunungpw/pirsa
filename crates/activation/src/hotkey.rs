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

use pirsa_config::BindingAction;
use pirsa_config::keybind::KeyChord;
use pirsa_config::util::log;
use pirsa_core::HotkeyStatus;

use crate::{request_calculator, request_files, request_toggle};

const TOGGLE_HOTKEY_ID: i32 = 0x4C55;
const CALCULATOR_HOTKEY_ID: i32 = 0x4C56;
const FILES_HOTKEY_ID: i32 = 0x4C57;
const CHANGE_HOTKEY_MESSAGE: u32 = WM_APP + 1;
const CHANGE_TIMEOUT: Duration = Duration::from_millis(1_500);

static STATUS: AtomicU8 = AtomicU8::new(HotkeyStatus::Pending as u8);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PENDING: Mutex<Option<(BindingAction, KeyChord, oneshot::Sender<HotkeyStatus>)>> =
    Mutex::new(None);

/// System-wide chords owned by the hotkey thread.
#[derive(Debug, Clone)]
pub struct GlobalBindings {
    pub toggle: KeyChord,
    pub calculator: Option<KeyChord>,
    pub files: Option<KeyChord>,
}

pub fn status() -> HotkeyStatus {
    match STATUS.load(Ordering::Relaxed) {
        1 => HotkeyStatus::Ready,
        2 => HotkeyStatus::Unavailable,
        _ => HotkeyStatus::Pending,
    }
}

/// Starts the hotkey thread with `initial` and waits briefly for readiness.
pub fn start(initial: GlobalBindings) -> HotkeyStatus {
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
pub async fn set(action: BindingAction, chord: KeyChord) -> HotkeyStatus {
    let thread_id = THREAD_ID.load(Ordering::Relaxed);

    if thread_id == 0 {
        log("hotkey thread is not running; cannot change the hotkey");
        return HotkeyStatus::Unavailable;
    }

    let (sender, receiver) = oneshot::channel();
    *pending() = Some((action, chord, sender));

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

fn pending() -> MutexGuard<'static, Option<(BindingAction, KeyChord, oneshot::Sender<HotkeyStatus>)>>
{
    PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn hotkey_thread(initial: GlobalBindings, sender: mpsc::Sender<HotkeyStatus>) {
    let mut queue_message = MSG::default();
    unsafe {
        let _ = PeekMessageW(&raw mut queue_message, None, 0, 0, PM_NOREMOVE);
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);

    let mut bindings = initial.clone();
    let (toggle_ok, calculator_ok, files_ok) = register_all(&bindings);
    let status = if toggle_ok {
        HotkeyStatus::Ready
    } else {
        log(format!(
            "{} could not be registered: {}",
            bindings.toggle.label(),
            std::io::Error::last_os_error()
        ));
        HotkeyStatus::Unavailable
    };
    if !calculator_ok {
        log("the calculator hotkey could not be registered");
    }
    if !files_ok {
        log("the file-search hotkey could not be registered");
    }

    STATUS.store(status as u8, Ordering::Relaxed);
    let _ = sender.send(status);
    log(format!(
        "hotkey status: {status:?} ({})",
        bindings.toggle.label()
    ));

    let mut message = MSG::default();

    loop {
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) };

        if result.0 <= 0 {
            break;
        }

        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if message.message == WM_HOTKEY {
                match message.wParam.0 as i32 {
                    TOGGLE_HOTKEY_ID => request_toggle(),
                    CALCULATOR_HOTKEY_ID => request_calculator(),
                    FILES_HOTKEY_ID => request_files(),
                    _ => {}
                }
            } else if message.message == CHANGE_HOTKEY_MESSAGE {
                let request = pending().take();

                if let Some((action, chord, reply)) = request {
                    let status = change(&mut bindings, action, chord);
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

    unregister_all();
    THREAD_ID.store(0, Ordering::Relaxed);
}

fn register_all(bindings: &GlobalBindings) -> (bool, bool, bool) {
    let toggle = register(&bindings.toggle, TOGGLE_HOTKEY_ID);
    let calculator = bindings
        .calculator
        .as_ref()
        .is_some_and(|chord| register(chord, CALCULATOR_HOTKEY_ID));
    let files = bindings
        .files
        .as_ref()
        .is_some_and(|chord| register(chord, FILES_HOTKEY_ID));

    (toggle, calculator, files)
}

fn unregister_all() {
    unsafe {
        let _ = UnregisterHotKey(None, TOGGLE_HOTKEY_ID);
        let _ = UnregisterHotKey(None, CALCULATOR_HOTKEY_ID);
        let _ = UnregisterHotKey(None, FILES_HOTKEY_ID);
    }
}

fn change(bindings: &mut GlobalBindings, action: BindingAction, next: KeyChord) -> HotkeyStatus {
    let target = match action {
        BindingAction::ToggleLauncher => Some(&bindings.toggle),
        BindingAction::Calculator => bindings.calculator.as_ref(),
        BindingAction::FileSearch => bindings.files.as_ref(),
        _ => None,
    };

    if target == Some(&next) {
        return HotkeyStatus::Ready;
    }

    let previous = bindings.clone();
    unregister_all();

    match action {
        BindingAction::ToggleLauncher => bindings.toggle = next.clone(),
        BindingAction::Calculator => bindings.calculator = Some(next.clone()),
        BindingAction::FileSearch => bindings.files = Some(next.clone()),
        _ => {
            let _ = register_all(bindings);
            return HotkeyStatus::Unavailable;
        }
    }

    let (toggle_ok, calculator_ok, files_ok) = register_all(bindings);
    let ready = match action {
        BindingAction::ToggleLauncher => toggle_ok,
        BindingAction::Calculator => calculator_ok,
        BindingAction::FileSearch => files_ok,
        _ => false,
    };

    if ready {
        log(format!("hotkey changed to {}", next.label()));
        return HotkeyStatus::Ready;
    }

    log(format!(
        "{} could not be registered: {}",
        next.label(),
        std::io::Error::last_os_error()
    ));

    unregister_all();
    *bindings = previous;
    let _ = register_all(bindings);
    HotkeyStatus::Unavailable
}

fn register(chord: &KeyChord, id: i32) -> bool {
    let Some((modifiers, key)) = binding(chord) else {
        log(format!(
            "{} has no Windows virtual-key mapping",
            chord.label()
        ));
        return false;
    };

    unsafe { RegisterHotKey(None, id, modifiers | MOD_NOREPEAT, key).is_ok() }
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
        value if value.starts_with('f') => value[1..]
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=24).contains(n))
            .map(|n| 0x70 + n - 1),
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
