//! Clipboard change detection.
//!
//! Change notifications come from the Win32 clipboard-format listener on the
//! tray window (`pirsa_activation`), which posts a shell request on
//! `WM_CLIPBOARDUPDATE`. The shell then reads this sequence number: it
//! increases on every clipboard change and reading it does not touch the
//! clipboard contents or ownership.
//!
//! Sensitive content (e.g. password-manager copies) can opt out of
//! monitoring by putting the `ExcludeClipboardContentFromMonitorProcessing`
//! format on the clipboard; [`excluded_from_monitoring`] reports that so
//! capture can skip such copies entirely.

use std::sync::OnceLock;

use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::core::PCWSTR;

/// Current clipboard sequence number, or 0 when it cannot be read.
#[must_use]
pub fn sequence() -> u32 {
    // SAFETY: GetClipboardSequenceNumber takes no arguments and cannot fail
    // in a way that requires cleanup; 0 is its documented error value.
    unsafe { GetClipboardSequenceNumber() }
}

/// Registered clipboard format id for
/// `ExcludeClipboardContentFromMonitorProcessing`, or 0 if registration
/// failed (callers then treat content as not excluded).
fn exclude_format_id() -> u32 {
    static FORMAT: OnceLock<u32> = OnceLock::new();
    *FORMAT.get_or_init(|| {
        let name = crate::wide("ExcludeClipboardContentFromMonitorProcessing");
        // SAFETY: `name` is a NUL-terminated UTF-16 buffer owned by this
        // closure; RegisterClipboardFormatW copies the string and returns
        // its registered id (0 on failure).
        unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
    })
}

/// Whether the current clipboard content opted out of monitoring via the
/// `ExcludeClipboardContentFromMonitorProcessing` format. Checking format
/// availability does not open the clipboard or read its contents.
#[must_use]
pub fn excluded_from_monitoring() -> bool {
    let format = exclude_format_id();
    format != 0
        && // SAFETY: `format` is a registered clipboard format id obtained
        // above; IsClipboardFormatAvailable only queries, never opens.
        // (windows 0.62 maps BOOL false to Err, hence `is_ok`.)
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::exclude_format_id;

    #[test]
    fn exclude_format_registers_a_stable_nonzero_id() {
        let first = exclude_format_id();
        assert_ne!(first, 0, "format registration must succeed");
        assert_eq!(exclude_format_id(), first, "registration is idempotent");
    }
}
