//! Single-instance handling and "open the existing instance" signalling.

use std::ffi::c_void;
use std::thread;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, SetLastError,
    WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

use pirsa_config::util::log;

/// Returns `true` when this process owns the single-instance mutex.
pub fn claim() -> bool {
    claim_named(w!("Local\\Pirsa.SingleInstance.v1"))
}

/// `claim` with an explicit mutex name (tests use a pid-unique name so
/// they never contend with a running Pirsa).
fn claim_named(name: PCWSTR) -> bool {
    // Clear the thread's last error so ERROR_ALREADY_EXISTS can only come from
    // this call.
    // SAFETY: none of these calls take pointers that must outlive the call
    // (the mutex name outlives the call at every call site).
    unsafe { SetLastError(ERROR_SUCCESS) };
    let mutex = unsafe { CreateMutexW(None, false, name) };
    let last_error = unsafe { GetLastError() };

    match mutex {
        Ok(_handle) => {
            // The mutex handle is intentionally never closed: Windows releases
            // it when the process exits, which is exactly what we want.
            last_error != ERROR_ALREADY_EXISTS
        }
        Err(error) => {
            // Fail closed: proceeding without the mutex can run a second
            // instance concurrently (the store/config locks only degrade
            // it). Returning false makes the caller signal any existing
            // instance and exit, same as the already-exists path.
            log(format!(
                "could not create the single-instance mutex: {error}; refusing to start"
            ));
            false
        }
    }
}

/// Creates the events a second process (or the installer) uses to ask this
/// instance to show its window or quit.
pub fn create_events() -> (Option<isize>, Option<isize>) {
    (
        create_event(w!("Local\\Pirsa.Show.v1"), "show event"),
        create_event(w!("Local\\Pirsa.Quit.v1"), "quit event"),
    )
}

/// Asks an already-running launcher to show itself. Used by a second process.
pub fn signal_existing() {
    signal_event(w!("Local\\Pirsa.Show.v1"), "show event");
}

/// Watches one of the created events for the lifetime of the process.
pub fn watch(raw: Option<isize>, label: &'static str, on_signal: fn()) {
    let Some(raw) = raw.filter(|raw| *raw != 0) else {
        return;
    };

    let spawn = thread::Builder::new()
        .name(format!("pirsa-{label}"))
        .spawn(move || {
            let event = HANDLE(raw as *mut c_void);

            // SAFETY: `event` is the handle created by `create_event` in
            // this process, moved to this thread as a raw isize; it is
            // never closed while this loop waits on it.
            loop {
                let wait = unsafe { WaitForSingleObject(event, INFINITE) };

                if wait != WAIT_OBJECT_0 {
                    log(format!("{label} wait ended unexpectedly: {wait:?}"));
                    break;
                }

                on_signal();
            }
        });

    if let Err(error) = spawn {
        log(format!("could not start the {label} watcher: {error}"));
    }
}

fn create_event(name: PCWSTR, label: &str) -> Option<isize> {
    // SAFETY: `name` is a static wide literal at every call site; the
    // returned handle is passed to `watch`, which owns it for the
    // process lifetime.
    match unsafe { CreateEventW(None, false, false, name) } {
        Ok(handle) => {
            log(format!("created single-instance {label}"));
            Some(handle.0 as isize)
        }
        Err(error) => {
            log(format!("could not create the {label}: {error}"));
            None
        }
    }
}

fn signal_event(name: PCWSTR, label: &str) {
    // SAFETY: the handle from OpenEventW is ours to signal and close;
    // `name` outlives the call at every call site.
    match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, name) } {
        Ok(handle) => {
            let _ = unsafe { SetEvent(handle) };
            // SAFETY: closes the handle opened just above, exactly once.
            let _ = unsafe { CloseHandle(handle) };
            log(format!("signalled the running launcher's {label}"));
        }
        Err(error) => {
            log(format!(
                "could not open the running launcher's {label}: {error}"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::core::PCWSTR;

    use super::{claim_named, create_event, signal_event};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A pid+counter-unique `Local\` name in a NUL-terminated buffer the
    /// caller keeps alive for the call.
    fn unique_name(tag: &str) -> Vec<u16> {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("Local\\Pirsa.Test.{tag}.{}.{}", std::process::id(), unique)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    #[test]
    fn second_claim_of_the_same_mutex_fails() {
        let name = unique_name("mutex");
        let name_ptr = PCWSTR(name.as_ptr());

        assert!(claim_named(name_ptr), "first claim owns the mutex");
        assert!(
            !claim_named(name_ptr),
            "second claim sees ERROR_ALREADY_EXISTS"
        );
    }

    #[test]
    fn signalling_a_created_event_sets_it() {
        let name = unique_name("event");
        let name_ptr = PCWSTR(name.as_ptr());

        let raw = create_event(name_ptr, "test event").expect("event creation succeeds");
        signal_event(name_ptr, "test event");

        // SAFETY: `raw` is the handle create_event just returned; waiting
        // with a timeout only queries its state.
        let waited = unsafe { WaitForSingleObject(HANDLE(raw as *mut c_void), 1_000) };
        assert_eq!(waited, WAIT_OBJECT_0, "signalled event must be set");
        // SAFETY: closes the handle create_event opened, exactly once.
        unsafe {
            let _ = CloseHandle(HANDLE(raw as *mut c_void));
        }
    }
}
