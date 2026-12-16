//! Hotkey binding recording and completion.

use super::*;

impl Launcher {
    pub(super) fn finish_hotkey_change(
        &mut self,
        action: BindingAction,
        chord: KeyChord,
        status: HotkeyStatus,
    ) -> Task {
        // Ignore completions that do not match the change currently in
        // flight: an out-of-order finish must not overwrite a newer
        // binding (or pop a stale "already in use" notice over it).
        if self.settings_ui.hotkey_pending != Some((action, chord.clone())) {
            return Task::none();
        }
        self.settings_ui.hotkey_pending = None;

        if status.available() {
            self.settings.set_binding(action, chord);
            if action == BindingAction::ToggleLauncher {
                self.hotkey = status;
            }
            self.settings_ui.notice = None;
            self.persist_settings()
        } else {
            self.settings_ui.notice = Some(format!(
                "{} is already in use; press another combination.",
                chord.label()
            ));
            Task::none()
        }
    }

    pub(super) fn apply_recorded_binding(
        &mut self,
        action: BindingAction,
        chord: KeyChord,
    ) -> Task {
        self.settings_ui.recording = None;

        if self.settings.binding(action) == Some(&chord)
            || self.settings.binding_conflicts(action, &chord)
        {
            self.settings_ui.notice = Some("That combination is already assigned.".to_owned());
            return Task::none();
        }

        self.settings_ui.notice = None;

        if action.is_global() {
            if self.settings_ui.hotkey_pending.is_some() {
                self.settings_ui.notice = Some(
                    "Another hotkey change is still being applied; try again in a moment."
                        .to_owned(),
                );
                return Task::none();
            }
            // Keep the old binding until Windows confirms the new one. If
            // registration fails, the platform restores the previous chord
            // and the stored setting must stay in sync with it.
            self.settings_ui.hotkey_pending = Some((action, chord.clone()));
            Task::perform(
                pirsa_activation::set_hotkey(action, chord.clone()),
                move |status| Message::HotkeyChangeFinished {
                    action,
                    chord: chord.clone(),
                    status,
                },
            )
        } else {
            self.settings.set_binding(action, chord);
            self.persist_settings()
        }
    }
}
