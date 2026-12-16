//! Keyboard handling and binding recording.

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

    pub(super) fn quick_select_number(key: &str) -> Option<usize> {
        match key {
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => key.parse().ok(),
            "0" => Some(10),
            "-" => Some(11),
            "=" => Some(12),
            _ => None,
        }
    }

    pub(super) fn chord_from_event(key: &AppKey, modifiers: Modifiers) -> Option<KeyChord> {
        let name = match key {
            AppKey::Character(character) => character.clone(),
            // A modifier key press on its own arrives before the key that
            // follows it. Recording that would yield Alt+Alt or
            // Ctrl+Control instead of the completed combination.
            AppKey::Named(name)
                if name == "Alt" || name == "Control" || name == "Shift" || name == "Super" =>
            {
                return None;
            }
            AppKey::Named(name) => match name.as_str() {
                "Space" => "Space".to_owned(),
                "Enter" => "Enter".to_owned(),
                "Escape" => "Esc".to_owned(),
                "Tab" => "Tab".to_owned(),
                "Backspace" => "Backspace".to_owned(),
                "ArrowUp" => "Up".to_owned(),
                "ArrowDown" => "Down".to_owned(),
                "ArrowLeft" => "Left".to_owned(),
                "ArrowRight" => "Right".to_owned(),
                "Home" => "Home".to_owned(),
                "End" => "End".to_owned(),
                "PageUp" => "PageUp".to_owned(),
                "PageDown" => "PageDown".to_owned(),
                "Insert" => "Insert".to_owned(),
                "Delete" => "Delete".to_owned(),
                other => other.to_owned(),
            },
            AppKey::Unidentified => return None,
        };

        Some(KeyChord::new(name).with_modifiers(
            modifiers.control(),
            modifiers.alt(),
            modifiers.shift(),
            modifiers.logo(),
        ))
    }

    pub(super) fn binding_matches(
        &self,
        action: BindingAction,
        key: &AppKey,
        modifiers: Modifiers,
    ) -> bool {
        self.settings.binding(action).is_some_and(|bound| {
            Self::chord_from_event(key, modifiers).is_some_and(|chord| chord == *bound)
        })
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

    pub(super) fn handle_key(&mut self, key: AppKey, modifiers: Modifiers, repeat: bool) -> Task {
        // Repeats only ever repeat navigation. Handling this first keeps a held
        // Ctrl+, from opening one settings window per repeat.
        if repeat {
            return match &key {
                AppKey::Named(name) if name == "ArrowUp" => {
                    self.update(Message::Ui(AppAction::Navigate(-1)))
                }
                AppKey::Named(name) if name == "ArrowDown" => {
                    self.update(Message::Ui(AppAction::Navigate(1)))
                }
                _ => Task::none(),
            };
        }

        if let Some(action) = self.settings_ui.recording {
            if modifiers.is_plain() && matches!(&key, AppKey::Named(name) if name == "Escape") {
                self.settings_ui.recording = None;
                return Task::none();
            }

            if modifiers.is_plain() && matches!(&key, AppKey::Named(name) if name == "Backspace") {
                // A cleared global binding would stay registered in Windows.
                if action.is_global() {
                    self.settings_ui.recording = None;
                    self.settings_ui.notice = Some(
                        "Global bindings cannot be cleared; record another combination.".to_owned(),
                    );
                    return Task::none();
                }

                return self.update(Message::Settings(SettingsAction::BindingCleared(action)));
            }

            let Some(chord) = Self::chord_from_event(&key, modifiers) else {
                return Task::none();
            };

            return self.apply_recorded_binding(action, chord);
        }

        if self.binding_matches(BindingAction::Calculator, &key, modifiers) {
            return self.toggle_calculator();
        }

        if self.binding_matches(BindingAction::FileSearch, &key, modifiers) {
            return self.open_files();
        }

        if self.binding_matches(BindingAction::Clipboard, &key, modifiers) {
            return self.toggle_clipboard();
        }

        if self.binding_matches(BindingAction::Settings, &key, modifiers) {
            return self.open_settings();
        }

        if self.binding_matches(BindingAction::Quit, &key, modifiers) {
            return self.quit();
        }

        if self.binding_matches(BindingAction::Refresh, &key, modifiers) {
            let scan = self.rescan();
            let index = self.rebuild_index();
            return Task::batch([scan, index]);
        }

        // Configurable filter-cycle keys (defaults: Ctrl+W / Ctrl+E).
        if self.mode == Mode::Files {
            if self.binding_matches(BindingAction::NextFileFilter, &key, modifiers) {
                return self.cycle_file_filter(false);
            }
            if self.binding_matches(BindingAction::PrevFileFilter, &key, modifiers) {
                return self.cycle_file_filter(true);
            }
        }

        if self.mode == Mode::Files
            && modifiers.control()
            && matches!(&key, AppKey::Named(name) if name == "Enter")
        {
            return self.reveal_selected();
        }

        if self.mode == Mode::Clipboard
            && modifiers.is_plain()
            && matches!(&key, AppKey::Named(name) if name == "Delete")
        {
            return self.delete_selected_clipboard();
        }

        // Ctrl+1..9, Ctrl+0, Ctrl+-, and Ctrl+= launch the visible rows.
        if modifiers.control()
            && let AppKey::Character(character) = &key
            && let Some(number) = Self::quick_select_number(character)
        {
            return self.activate_number(number);
        }

        match &key {
            AppKey::Named(name) if name == "Tab" => self.open_settings(),
            AppKey::Named(name) if name == "Escape" => self.hide(),
            AppKey::Named(name) if name == "ArrowUp" => {
                self.update(Message::Ui(AppAction::Navigate(-1)))
            }
            AppKey::Named(name) if name == "ArrowDown" => {
                self.update(Message::Ui(AppAction::Navigate(1)))
            }
            AppKey::Named(name) if name == "Enter" => self.activate_selected(),
            _ => Task::none(),
        }
    }
}
