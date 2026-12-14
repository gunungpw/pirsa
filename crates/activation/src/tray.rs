//! Notification-area (system tray) icon and menu.

use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, HCURSOR, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE,
    LR_SHARED, LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TRACK_POPUP_MENU_FLAGS, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_CLIPBOARDUPDATE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    WNDCLASS_STYLES, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use pirsa_config::util::log;

use crate::{request_clipboard_changed, request_quit, request_settings, request_show};

const TRAY_ID: u32 = 1;
const CALLBACK_MESSAGE: u32 = WM_APP + 1;
const CLASS_NAME: PCWSTR = w!("PirsaTrayWindow");
const MENU_OPEN: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_QUIT: usize = 3;
const DEFAULT_TOOLTIP: &str = "Pirsa — Alt+Space";

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_TOOLTIP: Mutex<String> = Mutex::new(String::new());

/// Updates the tray tooltip, for example after the hotkey changes.
pub fn set_tooltip(tooltip: &str) {
    tooltip.clone_into(&mut tooltip_text());

    let raw = TRAY_HWND.load(Ordering::Relaxed);

    if raw == 0 {
        return;
    }

    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(raw as *mut core::ffi::c_void),
        uID: TRAY_ID,
        uFlags: NIF_TIP,
        ..Default::default()
    };

    copy_text(&mut data.szTip, tooltip);

    // SAFETY: `data` is fully initialized above and lives for the call;
    // its HWND is the tray window this process created (0 checked above).
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.as_bool() {
        log("tray could not update its tooltip");
    }
}

fn tooltip_text() -> MutexGuard<'static, String> {
    pirsa_config::util::lock_recover(&TRAY_TOOLTIP)
}

/// Starts the tray thread. Safe to call once during startup.
pub fn start() {
    let spawn = thread::Builder::new()
        .name("pirsa-tray".to_owned())
        .spawn(run);

    if let Err(error) = spawn {
        log(format!("could not start the tray thread: {error}"));
    }
}

fn run() {
    // SAFETY (whole fn): the module handle from GetModuleHandleW(null) is
    // process-global; the WNDCLASSW is initialized literals/statics; the
    // window is parentless; the message loop only dispatches messages
    // retrieved into the local MSG below.
    let instance = match unsafe { GetModuleHandleW(PCWSTR::null()) } {
        Ok(module) => HINSTANCE(module.0),
        Err(error) => {
            log(format!("tray could not get the module handle: {error}"));
            return;
        }
    };

    let window_class = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: HICON::default(),
        hCursor: HCURSOR::default(),
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: CLASS_NAME,
    };

    if unsafe { RegisterClassW(&raw const window_class) } == 0 {
        log("tray could not register its window class");
        return;
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            w!("Pirsa"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            log(format!("tray could not create its window: {error}"));
            return;
        }
    };

    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED.store(taskbar_created, Ordering::Relaxed);
    TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);

    add_icon(hwnd, instance);
    // SAFETY: `hwnd` is the live window created on this thread above; the
    // registration is removed below before the window is destroyed.
    if let Err(error) = unsafe { AddClipboardFormatListener(hwnd) } {
        log(format!(
            "could not register the clipboard listener; clipboard history will not update automatically: {error}"
        ));
    }
    log("tray window created");

    let mut message = MSG::default();

    loop {
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) };

        if result.0 <= 0 {
            break;
        }

        unsafe {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }

    // SAFETY: `hwnd` is the tray window created above; removal is idempotent.
    let _ = unsafe { RemoveClipboardFormatListener(hwnd) };
    remove_icon(hwnd);
    TRAY_HWND.store(0, Ordering::Relaxed);
    log("tray icon stopped");
}

// SAFETY: Windows calls this with the tray window's valid HWND and
// message parameters for this thread's window; it only forwards them to
// DefWindowProcW / show_menu with that same HWND.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message != 0 && message == TASKBAR_CREATED.load(Ordering::Relaxed) {
        if let Ok(module) = unsafe { GetModuleHandleW(PCWSTR::null()) } {
            add_icon(hwnd, HINSTANCE(module.0));
            log("tray icon restored after Explorer restart");
        }

        return LRESULT(0);
    }

    match message {
        CALLBACK_MESSAGE => {
            match (lparam.0 as u32) & 0xffff {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => request_show(),
                WM_RBUTTONUP => unsafe { show_menu(hwnd) },
                _ => {}
            }

            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            request_clipboard_changed();
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// SAFETY: the caller (window_proc) passes the tray window HWND created
// in `run`; the menu handle created here is destroyed on every path.
unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };

    let _ = unsafe { AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open Pirsa")) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Settings…")) };
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit Pirsa")) };

    let mut point = POINT::default();

    if unsafe { GetCursorPos(&raw mut point) }.is_err() {
        let _ = unsafe { DestroyMenu(menu) };
        return;
    }

    let _ = unsafe { SetForegroundWindow(hwnd) };
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TRACK_POPUP_MENU_FLAGS(TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0),
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
    };
    let _ = unsafe { DestroyMenu(menu) };
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };

    match command.0 as usize {
        MENU_OPEN => request_show(),
        MENU_SETTINGS => request_settings(),
        MENU_QUIT => request_quit(),
        _ => {}
    }
}

fn add_icon(hwnd: HWND, instance: HINSTANCE) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK_MESSAGE,
        hIcon: load_icon(instance),
        ..Default::default()
    };

    let tooltip = tooltip_text().clone();
    let tooltip = if tooltip.is_empty() {
        DEFAULT_TOOLTIP
    } else {
        tooltip.as_str()
    };

    copy_text(&mut data.szTip, tooltip);

    // SAFETY: `data` is fully initialized above and lives for the call;
    // `hwnd` is the tray window created in `run`.
    if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) }.as_bool() {
        log("tray icon added");
    } else {
        log("tray could not add its notification icon");
    }
}

fn remove_icon(hwnd: HWND) {
    let data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    };

    // SAFETY: `data` is initialized above and lives for the call.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
}

fn load_icon(instance: HINSTANCE) -> HICON {
    // SAFETY: `instance` is this process's module handle; resource id 1
    // with LR_SHARED is borrowed, so the HICON is not owned/freed here.
    match unsafe {
        LoadImageW(
            Some(instance),
            PCWSTR(1 as _),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
    } {
        Ok(handle) => HICON(handle.0),
        Err(error) => {
            log(format!(
                "tray could not load the app icon: {error}; using the default icon"
            ));
            unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default()
        }
    }
}

fn copy_text(destination: &mut [u16], text: &str) {
    let mut encoded: Vec<u16> = text
        .encode_utf16()
        .take(destination.len().saturating_sub(1))
        .collect();

    // Never split a surrogate pair at the truncation boundary: a lone
    // trailing high surrogate renders as a replacement character.
    if matches!(encoded.last(), Some(unit) if (0xD800..=0xDBFF).contains(unit)) {
        encoded.pop();
    }

    destination[..encoded.len()].copy_from_slice(&encoded);

    if let Some(last) = destination.get_mut(encoded.len()) {
        *last = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_tooltip_is_null_terminated() {
        let mut buffer = [1_u16; 8];

        copy_text(&mut buffer, "Pirsa");

        assert_eq!(buffer[0], 'P' as u16);
        assert_eq!(buffer[5], 0);
    }

    #[test]
    fn tray_tooltip_is_truncated_without_overflow() {
        let mut buffer = [1_u16; 4];

        copy_text(&mut buffer, "Pirsa");

        assert_eq!(&buffer[..3], &[0x50, 0x69, 0x72]);
        assert_eq!(buffer[3], 0);
    }

    #[test]
    fn tray_tooltip_truncation_never_splits_a_surrogate_pair() {
        let mut buffer = [1_u16; 4];

        // "ab" + emoji encodes to 4 units; capacity is 3, so the pair
        // must be dropped whole rather than leaving a lone surrogate.
        copy_text(&mut buffer, "ab\u{1F600}");

        assert_eq!(&buffer[..2], &[b'a' as u16, b'b' as u16]);
        assert_eq!(buffer[2], 0);
    }
}
