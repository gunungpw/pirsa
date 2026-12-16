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

use std::collections::VecDeque;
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

use crate::{request_calculator, request_clipboard, request_files, request_toggle};

const TOGGLE_HOTKEY_ID: i32 = 0x4C55;
const CALCULATOR_HOTKEY_ID: i32 = 0x4C56;
const FILES_HOTKEY_ID: i32 = 0x4C57;
const CLIPBOARD_HOTKEY_ID: i32 = 0x4C58;
/// Every id the hotkey thread can register; unregistration must cover all.
const HOTKEY_IDS: [i32; 4] = [
    TOGGLE_HOTKEY_ID,
    CALCULATOR_HOTKEY_ID,
    FILES_HOTKEY_ID,
    CLIPBOARD_HOTKEY_ID,
];
const CHANGE_HOTKEY_MESSAGE: u32 = WM_APP + 1;
const CHANGE_TIMEOUT: Duration = Duration::from_millis(1_500);

// Relaxed: STATUS has a single writer (the hotkey thread) and polling
// readers; a stale read is corrected by the next poll/event. THREAD_ID
// is published once at thread start and read by would-be posters.
static STATUS: AtomicU8 = AtomicU8::new(HotkeyStatus::Pending as u8);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// Change requests waiting for the hotkey thread, in arrival order. A
/// queue (not a single slot) so a second change can never overwrite and
/// silently drop the first request's reply.
static PENDING: Mutex<VecDeque<(BindingAction, KeyChord, oneshot::Sender<HotkeyStatus>)>> =
    Mutex::new(VecDeque::new());

/// System-wide chords owned by the hotkey thread.
#[derive(Debug, Clone)]
pub struct GlobalBindings {
    pub toggle: KeyChord,
    pub calculator: Option<KeyChord>,
    pub files: Option<KeyChord>,
    pub clipboard: Option<KeyChord>,
}

pub fn status() -> HotkeyStatus {
    HotkeyStatus::try_from(STATUS.load(Ordering::Relaxed)).unwrap_or(HotkeyStatus::Pending)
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
    pending().push_back((action, chord.clone(), sender));

    // SAFETY: `thread_id` is the hotkey thread's id published in
    // THREAD_ID; the message carries no pointers (chord data travels
    // via the PENDING queue).
    let posted =
        unsafe { PostThreadMessageW(thread_id, CHANGE_HOTKEY_MESSAGE, WPARAM(0), LPARAM(0)) };

    if let Err(error) = posted {
        // Cancel the queued request: leaving it behind would execute the
        // change whenever the thread next wakes, after this caller has
        // already been told it failed and may have rolled back its state.
        cancel_pending(action, &chord);
        log(format!(
            "could not ask the hotkey thread to change: {error}"
        ));
        return HotkeyStatus::Unavailable;
    }

    match tokio::time::timeout(CHANGE_TIMEOUT, receiver).await {
        Ok(Ok(status)) => status,
        Ok(Err(_)) => {
            cancel_pending(action, &chord);
            log("the hotkey thread dropped its change reply");
            HotkeyStatus::Unavailable
        }
        Err(_) => {
            cancel_pending(action, &chord);
            log("hotkey thread did not answer the change request");
            HotkeyStatus::Unavailable
        }
    }
}

/// Removes the oldest still-queued request for `(action, chord)`, if any.
/// A request the hotkey thread already popped is unaffected (it is being
/// executed and its reply simply goes nowhere).
fn cancel_pending(action: BindingAction, chord: &KeyChord) {
    let mut queue = pending();
    if let Some(position) = queue.iter().position(|(queued_action, queued_chord, _)| {
        queued_action == &action && queued_chord == chord
    }) {
        let _ = queue.remove(position);
    }
}

fn pending()
-> MutexGuard<'static, VecDeque<(BindingAction, KeyChord, oneshot::Sender<HotkeyStatus>)>> {
    pirsa_config::util::lock_recover(&PENDING)
}

fn hotkey_thread(initial: GlobalBindings, sender: mpsc::Sender<HotkeyStatus>) {
    let mut queue_message = MSG::default();
    // SAFETY: PeekMessageW with PM_NOREMOVE primes this thread's queue
    // so PostThreadMessageW can reach it; buffer is a local MSG.
    unsafe {
        let _ = PeekMessageW(&raw mut queue_message, None, 0, 0, PM_NOREMOVE);
    }
    // SAFETY: GetCurrentThreadId takes no arguments and cannot fail.
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);

    let mut bindings = initial.clone();
    let mut registrar = WinHotkeyRegistrar;
    let (toggle_ok, calculator_ok, files_ok, clipboard_ok) =
        register_all(&mut registrar, &bindings);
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
    if !clipboard_ok {
        log("the clipboard hotkey could not be registered");
    }

    STATUS.store(status as u8, Ordering::Relaxed);
    let _ = sender.send(status);
    log(format!(
        "hotkey status: {status:?} ({})",
        bindings.toggle.label()
    ));

    let mut message = MSG::default();

    loop {
        // SAFETY: `message` is a local MSG that outlives dispatch below.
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
                    CLIPBOARD_HOTKEY_ID => request_clipboard(),
                    _ => {}
                }
            } else if message.message == CHANGE_HOTKEY_MESSAGE {
                let request = pending().pop_front();

                if let Some((action, chord, reply)) = request {
                    let status = change(&mut bindings, action, chord, &mut registrar);
                    STATUS.store(status as u8, Ordering::Relaxed);
                    let _ = reply.send(status);
                }
            }

            // SAFETY: `message` is the local MSG from GetMessageW above,
            // still alive for this dispatch.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }));

        if handled.is_err() {
            log("hotkey thread handler panicked; continuing");
        }
    }

    registrar.unregister_all();
    THREAD_ID.store(0, Ordering::Relaxed);
}

fn register_all(
    registrar: &mut dyn HotkeyRegistrar,
    bindings: &GlobalBindings,
) -> (bool, bool, bool, bool) {
    let toggle = registrar.register(&bindings.toggle, TOGGLE_HOTKEY_ID);
    let calculator = bindings
        .calculator
        .as_ref()
        .is_some_and(|chord| registrar.register(chord, CALCULATOR_HOTKEY_ID));
    let files = bindings
        .files
        .as_ref()
        .is_some_and(|chord| registrar.register(chord, FILES_HOTKEY_ID));
    let clipboard = bindings
        .clipboard
        .as_ref()
        .is_some_and(|chord| registrar.register(chord, CLIPBOARD_HOTKEY_ID));

    (toggle, calculator, files, clipboard)
}

fn change(
    bindings: &mut GlobalBindings,
    action: BindingAction,
    next: KeyChord,
    registrar: &mut dyn HotkeyRegistrar,
) -> HotkeyStatus {
    let target = match action {
        BindingAction::ToggleLauncher => Some(&bindings.toggle),
        BindingAction::Calculator => bindings.calculator.as_ref(),
        BindingAction::FileSearch => bindings.files.as_ref(),
        BindingAction::Clipboard => bindings.clipboard.as_ref(),
        _ => None,
    };

    if target == Some(&next) {
        return HotkeyStatus::Ready;
    }

    let previous = bindings.clone();
    registrar.unregister_all();

    match action {
        BindingAction::ToggleLauncher => bindings.toggle = next.clone(),
        BindingAction::Calculator => bindings.calculator = Some(next.clone()),
        BindingAction::FileSearch => bindings.files = Some(next.clone()),
        BindingAction::Clipboard => bindings.clipboard = Some(next.clone()),
        _ => {
            let _ = register_all(registrar, bindings);
            return HotkeyStatus::Unavailable;
        }
    }

    let (toggle_ok, calculator_ok, files_ok, clipboard_ok) = register_all(registrar, bindings);
    // Every chord that should be registered must have succeeded, not just
    // the one being changed: re-registering all of them can disturb an
    // unrelated binding (another app grabbing it meanwhile), and keeping
    // the new settings in that state would silently kill that chord.
    let ready = toggle_ok
        && (bindings.calculator.is_none() || calculator_ok)
        && (bindings.files.is_none() || files_ok)
        && (bindings.clipboard.is_none() || clipboard_ok);

    if ready {
        log(format!("hotkey changed to {}", next.label()));
        return HotkeyStatus::Ready;
    }

    log(format!(
        "{} could not be registered: {}",
        next.label(),
        std::io::Error::last_os_error()
    ));

    registrar.unregister_all();
    *bindings = previous;
    let _ = register_all(registrar, bindings);
    HotkeyStatus::Unavailable
}

/// Registration backend for the hotkey thread. Faked in tests so the
/// change/rollback decision logic in `change` runs without Win32.
trait HotkeyRegistrar {
    fn register(&mut self, chord: &KeyChord, id: i32) -> bool;
    fn unregister_all(&mut self);
}

struct WinHotkeyRegistrar;

impl HotkeyRegistrar for WinHotkeyRegistrar {
    fn register(&mut self, chord: &KeyChord, id: i32) -> bool {
        let Some((modifiers, key)) = binding(chord) else {
            log(format!(
                "{} has no Windows virtual-key mapping",
                chord.label()
            ));
            return false;
        };

        // SAFETY: RegisterHotKey with HWND_NONE registers the chord on
        // the current thread, which pumps the message loop receiving
        // WM_HOTKEY. No pointers escape.
        unsafe { RegisterHotKey(None, id, modifiers | MOD_NOREPEAT, key).is_ok() }
    }

    fn unregister_all(&mut self) {
        // SAFETY: plain UnregisterHotKey calls for ids this thread owns;
        // a not-registered id fails harmlessly and is ignored.
        unsafe {
            for id in HOTKEY_IDS {
                let _ = UnregisterHotKey(None, id);
            }
        }
    }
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

    struct FakeRegistrar {
        calls: Vec<String>,
        fail_once: std::collections::HashSet<i32>,
    }

    impl HotkeyRegistrar for FakeRegistrar {
        fn register(&mut self, chord: &KeyChord, id: i32) -> bool {
            self.calls.push(format!("register:{id}:{}", chord.label()));
            !self.fail_once.remove(&id)
        }

        fn unregister_all(&mut self) {
            self.calls.push("unregister_all".to_owned());
        }
    }

    fn test_bindings() -> GlobalBindings {
        GlobalBindings {
            toggle: KeyChord::new("Space").with_alt(),
            calculator: None,
            files: None,
            clipboard: None,
        }
    }

    #[test]
    fn change_to_same_chord_is_ready_without_touching_registration() {
        let mut bindings = test_bindings();
        let mut registrar = FakeRegistrar {
            calls: Vec::new(),
            fail_once: std::collections::HashSet::new(),
        };

        let status = change(
            &mut bindings,
            BindingAction::ToggleLauncher,
            KeyChord::new("Space").with_alt(),
            &mut registrar,
        );

        assert_eq!(status, HotkeyStatus::Ready);
        assert!(registrar.calls.is_empty());
    }

    #[test]
    fn successful_change_registers_the_new_chord() {
        let mut bindings = test_bindings();
        let mut registrar = FakeRegistrar {
            calls: Vec::new(),
            fail_once: std::collections::HashSet::new(),
        };
        let next = KeyChord::new("K").with_ctrl();

        let status = change(
            &mut bindings,
            BindingAction::ToggleLauncher,
            next.clone(),
            &mut registrar,
        );

        assert_eq!(status, HotkeyStatus::Ready);
        assert_eq!(bindings.toggle, next);
        assert_eq!(
            registrar.calls,
            vec![
                "unregister_all".to_owned(),
                format!("register:{TOGGLE_HOTKEY_ID}:Ctrl+K"),
            ]
        );
    }

    #[test]
    fn failed_change_rolls_back_to_the_previous_chord() {
        let mut bindings = test_bindings();
        let previous = bindings.toggle.clone();
        let mut registrar = FakeRegistrar {
            calls: Vec::new(),
            fail_once: std::collections::HashSet::from([TOGGLE_HOTKEY_ID]),
        };

        let status = change(
            &mut bindings,
            BindingAction::ToggleLauncher,
            KeyChord::new("K").with_ctrl(),
            &mut registrar,
        );

        assert_eq!(status, HotkeyStatus::Unavailable);
        assert_eq!(bindings.toggle, previous);
        assert_eq!(
            registrar.calls,
            vec![
                "unregister_all".to_owned(),
                format!("register:{TOGGLE_HOTKEY_ID}:Ctrl+K"),
                "unregister_all".to_owned(),
                format!("register:{TOGGLE_HOTKEY_ID}:Alt+Space"),
            ]
        );
    }

    #[test]
    fn failed_reregistration_of_another_chord_also_rolls_back() {
        let mut bindings = test_bindings();
        bindings.calculator = Some(KeyChord::new("K").with_alt());
        let mut registrar = FakeRegistrar {
            calls: Vec::new(),
            // The toggle chord is grabbed by another app between the
            // unregister and re-register steps of a calculator change.
            fail_once: std::collections::HashSet::from([TOGGLE_HOTKEY_ID]),
        };

        let status = change(
            &mut bindings,
            BindingAction::Calculator,
            KeyChord::new("K").with_ctrl(),
            &mut registrar,
        );

        assert_eq!(status, HotkeyStatus::Unavailable);
        assert_eq!(
            bindings.calculator,
            Some(KeyChord::new("K").with_alt()),
            "the calculator change must not stick when another chord failed"
        );
    }

    #[test]
    fn cancel_pending_removes_only_the_matching_request() {
        pending().clear();
        for (action, key) in [
            (BindingAction::ToggleLauncher, "K"),
            (BindingAction::Calculator, "C"),
            (BindingAction::FileSearch, "F"),
        ] {
            let (sender, _receiver) = oneshot::channel();
            pending().push_back((action, KeyChord::new(key).with_ctrl(), sender));
        }

        cancel_pending(BindingAction::Calculator, &KeyChord::new("C").with_ctrl());

        let actions: Vec<BindingAction> = pending().iter().map(|(action, _, _)| *action).collect();
        assert_eq!(
            actions,
            [BindingAction::ToggleLauncher, BindingAction::FileSearch]
        );

        // Cancelling an absent request is a no-op.
        cancel_pending(BindingAction::Calculator, &KeyChord::new("C").with_ctrl());
        assert_eq!(pending().len(), 2);

        pending().clear();
    }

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
