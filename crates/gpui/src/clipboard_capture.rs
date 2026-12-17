//! Clipboard-change capture: the shell-side half of the clipboard
//! protocol.
//!
//! The tray window in `pirsa-activation` registers a Win32 clipboard
//! format listener and posts a `clipboard_changed` request on every
//! `WM_CLIPBOARDUPDATE`. The shell answers each request through
//! [`ClipboardCapture::take_new_text`], which reads the current clipboard
//! sequence number, reads the text on the UI thread (where GPUI owns
//! clipboard access), and re-checks the sequence so a copy that lands
//! mid-read is retried on the next notification instead of recorded
//! under the wrong sequence.
//!
//! Pirsa's own writes are the mirror image: `Effect::Clipboard` records
//! the sequence its write produced (`EffectHost::clipboard_written` in
//! `lib.rs`), and the state machine ignores a capture with that exact
//! sequence in `record_clipboard`.

use gpui::*;

/// Tracks the last clipboard sequence handed to the state machine.
#[derive(Debug)]
pub(crate) struct ClipboardCapture {
    last_sequence: u32,
}

impl ClipboardCapture {
    pub(crate) fn new() -> Self {
        Self {
            last_sequence: pirsa_platform::clipboard::sequence(),
        }
    }

    /// Forgets everything seen so far, e.g. when the shell attaches and
    /// pre-existing clipboard contents should not be captured.
    pub(crate) fn reset(&mut self) {
        self.last_sequence = pirsa_platform::clipboard::sequence();
    }

    /// Returns the current clipboard text and its sequence when the
    /// clipboard changed since the last successful capture. While capture
    /// is paused the copy is advanced past without being read, so
    /// resuming never backfills content copied during the pause.
    pub(crate) fn take_new_text(&mut self, cx: &mut App, paused: bool) -> Option<(String, u32)> {
        let sequence = pirsa_platform::clipboard::sequence();

        if sequence == 0 || sequence == self.last_sequence {
            return None;
        }

        if paused {
            self.last_sequence = sequence;
            return None;
        }

        // Content that opted out of monitoring (password managers set
        // ExcludeClipboardContentFromMonitorProcessing): advance past it
        // without ever reading the text.
        if pirsa_platform::clipboard::excluded_from_monitoring() {
            self.last_sequence = sequence;
            return None;
        }

        let text = cx.read_from_clipboard()?.text()?;

        // A newer copy may have landed while reading; the text then
        // belongs to a later sequence than the one reported, so fail
        // this capture and let the next notification take the current
        // contents.
        if pirsa_platform::clipboard::sequence() != sequence {
            return None;
        }

        self.last_sequence = sequence;
        Some((text, sequence))
    }
}
