//! Native Win32 window positioning, focus, and visibility helpers.
//!
//! The UI shell tracks its own visibility state, while these
//! helpers handle the native side: centering the window on the active monitor,
//! reliable foreground activation, and returning focus to the previous
//! window.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, HWND, RECT, SetLastError};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU, keybd_event,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GWL_EXSTYLE, GetClientRect, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow,
    IsWindowVisible, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_HIDE, SW_SHOWNORMAL,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, SwitchToThisWindow,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::HSTRING;

use pirsa_config::util::log;

use super::window_placement::{self, WorkArea};

static PREVIOUS_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

/// A window handle validated with `IsWindow` at construction.
///
/// Public entry points in this module take a raw `isize` because that is
/// what the shell hands over; each one immediately converts through
/// this type, so the null/`IsWindow` check lives in exactly one place and
/// every internal helper below can assume a live handle.
#[derive(Debug, Clone, Copy)]
struct ValidatedHwnd(HWND);

impl ValidatedHwnd {
    fn new(raw: isize) -> Option<Self> {
        let hwnd = HWND(raw as *mut c_void);
        // SAFETY: IsWindow only inspects the handle value; no dereference.
        if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            None
        } else {
            Some(Self(hwnd))
        }
    }

    fn get(self) -> HWND {
        self.0
    }
}

/// Marks the window as a tool window so it never gets a taskbar button.
pub fn hide_from_taskbar(raw: isize) {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return;
    };

    // SAFETY: `hwnd` was validated with IsWindow above; the style value
    // is read and written back during this call only.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // A zero return also signals failure; only overwrite the style
        // when the read demonstrably succeeded.
        if style == 0 && GetLastError() != ERROR_SUCCESS {
            log("could not read window style; not hiding from taskbar");
            return;
        }
        let style = (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
    }
}

/// Makes the window corners follow the system setting instead of any
/// radius the app paints.
///
/// `DWMWCP_DEFAULT` lets Windows decide: rounded corners (with the
/// matching border and shadow) on Windows 11, square corners where the
/// system does not round. Pirsa's content fills the window square, so
/// this single system clip is the only one at the corners — there is no
/// second, app-sized arc slicing through the background/border colors.
/// Failure (e.g. pre-Windows-11, where the attribute does not exist)
/// only logs; the window simply stays square, as every window does there.
pub fn follow_system_corners(raw: isize) {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return;
    };

    // SAFETY: `hwnd` was validated above; `DWMWCP_DEFAULT` is a plain
    // value whose address/size are valid for the duration of the call.
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&DWMWCP_DEFAULT).cast::<c_void>(),
            size_of_val(&DWMWCP_DEFAULT) as u32,
        )
    };
    if let Err(error) = result {
        log(format!("could not follow system window corners: {error}"));
    }
}

/// Shows a blocking native error dialog.
///
/// The panic hook calls this to make a crash visible instead of letting the
/// launcher disappear silently.
pub fn show_fatal_error(message: &str) {
    let text = HSTRING::from(message);
    let caption = HSTRING::from("Pirsa");

    // SAFETY: `MessageBoxW` only reads the two strings for the lifetime of the
    // call, and both `HSTRING`s outlive it.
    unsafe {
        MessageBoxW(
            None,
            &text,
            &caption,
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Shows the launcher at its remembered position and foregrounds it.
pub fn show(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };

    // SAFETY: `hwnd` was validated with IsWindow above; every call here
    // passes plain handle/value arguments only.
    unsafe {
        let previous = GetForegroundWindow();
        if !previous.0.is_null() && previous != hwnd {
            PREVIOUS_FOREGROUND.store(previous.0 as isize, Ordering::Relaxed);
        }

        place(hwnd);

        // Raise above other windows without permanently becoming topmost.
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );

        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );

        let _ = BringWindowToTop(hwnd);
        activate(hwnd);

        // Report what actually happened instead of unconditional success:
        // callers mirror this into their visible state.
        IsWindowVisible(hwnd).as_bool()
    }
}

/// Centers the window on the monitor the user is currently working on,
/// without changing its visibility or focus.
#[must_use]
pub fn center(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };

    place(hwnd);
    true
}

/// Reasserts foreground focus for an already visible launcher.
#[must_use]
pub fn focus(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };

    activate(hwnd)
}

fn activate(hwnd: HWND) -> bool {
    // SAFETY: handles from GetForegroundWindow/GetWindowThreadProcessId
    // are system-owned values compared and passed back to Win32, never
    // dereferenced; AttachThreadInput pairs are balanced below.
    unsafe {
        let first_try = SetForegroundWindow(hwnd).as_bool();

        if !first_try || GetForegroundWindow() != hwnd {
            force_foreground(hwnd);
        }

        if GetForegroundWindow() != hwnd {
            // SwitchToThisWindow is the most forceful user32 activation
            // fallback; it works when AttachThreadInput is denied by an
            // AppContainer/UWP window owning the foreground.
            SwitchToThisWindow(hwnd, true);
            log("focused via SwitchToThisWindow");
        }

        if GetForegroundWindow() != hwnd {
            alt_focus(hwnd);
        }

        let focused = GetForegroundWindow() == hwnd;

        log(format!(
            "activate: SetForegroundWindow={first_try}, final focus={focused}"
        ));

        focused
    }
}

/// Hides the launcher without destroying it.
pub fn hide(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };

    // SAFETY: `hwnd` was validated with IsWindow above.
    unsafe {
        let before = IsWindowVisible(hwnd).as_bool();
        let was_foreground = GetForegroundWindow() == hwnd;

        // SetWindowPos is significantly more reliable than ShowWindow here:
        // winit owns the window and ShowWindow can be ignored while the
        // runtime is processing window state.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW,
        );

        if IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }

        let after = IsWindowVisible(hwnd).as_bool();
        log(format!("hide: visible {before} -> {after}"));

        // Only return focus if we still owned it. If the user clicked another
        // application (the usual auto-hide path), that application must keep
        // focus.
        let previous = PREVIOUS_FOREGROUND.swap(0, Ordering::Relaxed);
        // SAFETY: the whole block is unsafe; `previous` is additionally
        // validated with IsWindow by ValidatedHwnd before use.
        if was_foreground
            && previous != 0
            && let Some(previous) = ValidatedHwnd::new(previous).map(ValidatedHwnd::get)
            && IsWindowVisible(previous).as_bool()
        {
            let _ = SetForegroundWindow(previous);
        }

        !after
    }
}

#[must_use]
pub fn is_visible(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };
    // SAFETY: IsWindowVisible only reads state for a handle value.
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

#[must_use]
pub fn is_foreground(raw: isize) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };
    // SAFETY: GetForegroundWindow returns a handle value; comparing it
    // to `hwnd` does not dereference either.
    unsafe { GetForegroundWindow() == hwnd }
}

/// Centers the window on the monitor the user is currently working on.
fn place(hwnd: HWND) {
    let Some(rect) = window_rect(hwnd) else {
        return;
    };

    let size = (rect.right - rect.left, rect.bottom - rect.top);

    if size.0 <= 0 || size.1 <= 0 {
        return;
    }

    // Prefer the monitor under the foreground window, which is where the
    // hotkey was pressed, then the monitor the window sits on.
    let area = foreground_area().or_else(|| window_area(hwnd));

    if let Some(area) = area {
        let (x, y) = window_placement::centered(&area, size);
        move_to(hwnd, x, y);
    }
}

/// Resizes the window so its content area becomes `desired` logical pixels,
/// keeping the window centered on its current position.
///
/// The current geometry is read from the native window instead of trusted
/// caller state, so repeated mode switches cannot accumulate rounding drift.
///
/// Returns false when the window has no native handle.
#[must_use]
pub fn resize_content_centered(raw: isize, desired: (f32, f32), scale_factor: f32) -> bool {
    let Some(hwnd) = ValidatedHwnd::new(raw).map(ValidatedHwnd::get) else {
        return false;
    };

    let Some(rect) = window_rect(hwnd) else {
        return false;
    };
    let mut client = RECT::default();

    // SAFETY: `client` is a local RECT; `hwnd` was null-checked by caller
    // contract (resize_content_centered returns false on null first).
    if unsafe { GetClientRect(hwnd, &raw mut client) }.is_err() {
        return false;
    }

    let outer_width = rect.right - rect.left;
    let outer_height = rect.bottom - rect.top;
    let client_width = client.right - client.left;
    let client_height = client.bottom - client.top;
    let desired_width = (desired.0 * scale_factor).round() as i32;
    let desired_height = (desired.1 * scale_factor).round() as i32;

    let width = (outer_width - client_width + desired_width).max(1);
    let height = (outer_height - client_height + desired_height).max(1);
    let x = rect.left - (width - outer_width) / 2;
    let y = rect.top - (height - outer_height) / 2;

    // On small displays or with large text scaling, the desired size can
    // exceed the monitor's work area; clamp back inside it.
    let (x, y, width, height) = match window_area(hwnd) {
        Some(area) => {
            let ((x, y), (width, height)) =
                window_placement::clamp_inside(&area, (x, y), (width, height));
            (x, y, width, height)
        }
        None => (x, y, width, height),
    };

    // SAFETY: plain handle/value arguments to SetWindowPos.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .is_ok()
    }
}

fn move_to(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: plain handle/value arguments to SetWindowPos.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a local out-parameter initialized to zero.
    unsafe { GetWindowRect(hwnd, &raw mut rect).ok()? };
    Some(rect)
}

fn window_area(hwnd: HWND) -> Option<WorkArea> {
    // SAFETY: handle-value queries only; results are passed back to
    // Win32 or checked for null, never dereferenced.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    monitor_area(monitor)
}

fn foreground_area() -> Option<WorkArea> {
    // SAFETY: handle-value queries only; null-checked before use below.
    let foreground = unsafe { GetForegroundWindow() };

    if foreground.0.is_null() {
        return None;
    }

    let monitor = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST) };
    monitor_area(monitor)
}

/// Reads a monitor's device name and work area.
fn monitor_area(monitor: HMONITOR) -> Option<WorkArea> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    // SAFETY: `info.monitorInfo` is a local zeroed struct with cbSize set
    // before the call, as GetMonitorInfoW requires.
    let ok = unsafe { GetMonitorInfoW(monitor, &raw mut info.monitorInfo) };

    if !ok.as_bool() {
        return None;
    }

    Some(WorkArea {
        left: info.monitorInfo.rcWork.left,
        top: info.monitorInfo.rcWork.top,
        right: info.monitorInfo.rcWork.right,
        bottom: info.monitorInfo.rcWork.bottom,
    })
}

fn force_foreground(hwnd: HWND) {
    // SAFETY: thread ids come from Win32 queries on live windows;
    // AttachThreadInput is detached again on every path that attaches.
    unsafe {
        let foreground = GetForegroundWindow();

        if foreground.0.is_null() {
            return;
        }

        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let current_thread = GetCurrentThreadId();

        if foreground_thread == 0 || foreground_thread == current_thread {
            return;
        }

        if AttachThreadInput(current_thread, foreground_thread, true).as_bool() {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(current_thread, foreground_thread, false);
            log("focused via AttachThreadInput");
        } else {
            log("could not attach to the foreground thread for focus");
        }
    }
}

/// Windows' foreground lock can reject activation from a background process.
/// A synthetic Alt press is the standard way to satisfy the foreground lock
/// without affecting the focused application.
///
/// This used to be followed by a synthetic click inside the window, which moved
/// the user's cursor and could click whatever ended up under that point. The
/// Alt press is enough to satisfy the lock; if even that fails the window stays
/// visible and the periodic re-focus retry takes over.
fn alt_focus(hwnd: HWND) {
    // SAFETY: keybd_event takes plain scan/virtual-key values; the
    // foreground call uses our own window handle.
    unsafe {
        keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        let _ = SetForegroundWindow(hwnd);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        log("focused via synthetic Alt key");
    }
}
