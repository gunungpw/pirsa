//! COM apartment management.
//!
//! Shell APIs behave most reliably on an STA (single-threaded apartment). The
//! folder picker initializes one apartment for its blocking call; direct
//! callers (mostly tests) get a balanced guard of their own.

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

/// Keeps COM initialized for as long as the guard lives.
#[derive(Debug)]
#[must_use = "COM is uninitialized when the guard is dropped"]
pub(crate) struct ComApartment {
    status: i32,
}

impl ComApartment {
    pub(crate) fn new() -> Self {
        // SAFETY: CoInitializeEx must run on the calling thread (the
        // documented contract); None outer + STA are valid arguments.
        // Balanced by CoUninitialize in Drop when status >= 0.
        let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.0;
        Self { status }
    }

    /// Whether this call initialized (or joined) a COM apartment successfully.
    #[must_use]
    pub(crate) fn is_initialized(&self) -> bool {
        self.status >= 0
    }
}

impl Default for ComApartment {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.is_initialized() {
            // SAFETY: this thread initialized (or joined) COM in `new`,
            // so the balancing uninitialize is required and valid here.
            unsafe { CoUninitialize() };
        }
    }
}
