//! Clipboard change detection.
//!
//! GPUI offers no clipboard-change notification, so callers poll the
//! clipboard sequence number: it increases on every clipboard change and
//! reading it does not touch the clipboard contents or ownership.

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

/// The current clipboard sequence number, or 0 when it cannot be read.
#[must_use]
pub fn sequence() -> u32 {
    // SAFETY: GetClipboardSequenceNumber takes no arguments and cannot fail
    // in a way that requires cleanup; 0 is its documented error value.
    unsafe { GetClipboardSequenceNumber() }
}
