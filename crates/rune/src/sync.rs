//! A text field mirrored into the state machine (search query,
//! settings drafts): edits queue as pending, poll dispatches them,
//! and external changes rewrite the field when no edit is mid-flight.

use rune::TextEdit;

/// A text field mirrored into the state machine (search query,
/// settings drafts): edits queue as `pending`, `poll` dispatches
/// them, and external changes rewrite the field when no edit is
/// mid-flight (`synced` tracks the last text both sides agreed on).
#[derive(Default)]
pub(crate) struct SyncedField {
    edit: TextEdit,
    pending: Option<String>,
    synced: String,
}

impl SyncedField {
    pub(crate) fn edit(&self) -> &TextEdit {
        &self.edit
    }

    #[cfg(test)]
    pub(crate) fn edit_mut(&mut self) -> &mut TextEdit {
        &mut self.edit
    }

    /// `on_edit` handler body: stash the pending text, hand back the edit.
    pub(crate) fn on_edit(&mut self) -> &mut TextEdit {
        self.pending = Some(self.edit.text.clone());
        &mut self.edit
    }

    /// Replaces the field text outright (scene/test setup, clear).
    pub(crate) fn set(&mut self, text: &str) {
        self.edit = TextEdit::new(text.to_owned());
        self.pending = None;
        self.synced.replace_range(.., text);
    }

    pub(crate) fn clear(&mut self) {
        self.edit = TextEdit::default();
        self.pending = None;
        self.synced.clear();
    }

    /// Takes a queued edit that differs from `current` (the state
    /// machine's text), recording it as synced for the caller to apply.
    pub(crate) fn take_pending(&mut self, current: &str) -> Option<String> {
        let text = self.pending.take()?;
        if text == current {
            return None;
        }
        self.synced.clone_from(&text);
        Some(text)
    }

    /// Mirrors an external change (`current`) into the field when no
    /// edit is mid-flight. Returns true when the field was rewritten.
    pub(crate) fn sync_from(&mut self, current: &str) -> bool {
        if self.pending.is_some() || current == self.synced {
            return false;
        }
        self.synced.replace_range(.., current);
        self.edit = TextEdit::new(self.synced.clone());
        true
    }
}
