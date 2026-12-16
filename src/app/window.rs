//! Launcher visibility, global requests, and window events.

use super::*;

impl Launcher {
    pub(super) fn finish_index_shutdown(&mut self) -> Task {
        if self.quit_state == QuitState::DrainingIndex {
            self.quit_state = QuitState::DrainingWrites;
        }
        self.finish_quit()
    }

    pub(super) fn window_ready(&mut self, id: WindowId, hwnd: isize) -> Task {
        self.window_id = Some(id);
        self.hwnd = Some(hwnd);
        util::log(format!("window ready (hwnd={hwnd:#x})"));

        if self.visible {
            if !platform::window::is_visible(hwnd) {
                platform::window::show(hwnd);
            }

            Task::batch([
                Task::from(Effect::SetWindowMode(id, true)),
                Task::from(Effect::FocusWindow(id)),
                Task::from(Effect::FocusInput),
                Task::from(Effect::EnsureFocusLater),
            ])
        } else {
            Task::none()
        }
    }

    /// Handles every request collected since the last tick.
    ///
    /// The GPUI shell drains requests itself; this state-machine path is kept
    /// for request-handling tests.
    #[cfg(test)]
    pub(super) fn apply_requests(&mut self, requests: pirsa_activation::Requests) -> Task {
        if requests.quit {
            return self.quit();
        }

        let mut tasks = Vec::new();

        if requests.settings {
            tasks.push(self.open_settings());
        }

        if requests.toggle {
            tasks.push(self.toggle());
        } else if requests.show {
            tasks.push(self.show());
        }

        if requests.calculator {
            tasks.push(self.open_calculator());
        }

        if requests.files {
            tasks.push(self.open_files());
        }

        Task::batch(tasks)
    }

    /// Shows the launcher, or hides it when it is already visible and has
    /// focus. Requests from the hotkey and second instances go through this
    /// so visibility is decided in one place.
    pub(super) fn toggle(&mut self) -> Task {
        let actually_visible = self.hwnd.map_or(self.visible, platform::window::is_visible);

        let foreground = self.hwnd.is_some_and(platform::window::is_foreground);

        util::log(format!(
            "toggle requested (visible={actually_visible}, foreground={foreground})"
        ));

        if actually_visible && foreground {
            self.hide()
        } else {
            self.show()
        }
    }

    pub(super) fn show(&mut self) -> Task {
        if let Some(hwnd) = self.hwnd {
            platform::window::show(hwnd);
        }

        // A show request while visible (for example a second instance) only
        // refocuses; it must not wipe the query the user is typing.
        if !self.visible {
            self.reset_search();
        }

        self.visible = true;
        self.focused = false;

        let mut tasks = Vec::with_capacity(3);

        if let Some(id) = self.window_id {
            tasks.push(Task::from(Effect::SetWindowMode(id, true)));
            tasks.push(Task::from(Effect::FocusWindow(id)));
        }

        tasks.push(Task::from(Effect::FocusInput));
        tasks.push(Task::from(Effect::EnsureFocusLater));
        Task::batch(tasks)
    }

    /// Starts a graceful quit: asks the index worker to flush pending usage
    /// and stop, waits for in-flight settings/clipboard writes to drain, then
    /// emits `Effect::Exit` once. Repeated quit requests are no-ops.
    pub(super) fn quit(&mut self) -> Task {
        if self.quit_state != QuitState::Running {
            return Task::none();
        }

        // Cancel any armed index-status tick so it cannot re-arm while exit drains.
        self.file_search.tick_pending = false;
        self.file_search.tick_generation = self.file_search.tick_generation.wrapping_add(1);

        let stop_index = if let Some(index) = self.file_search.index.clone() {
            self.quit_state = QuitState::DrainingIndex;
            Task::perform(
                async move {
                    if !index.shutdown_and_wait(SHUTDOWN_TIMEOUT).await {
                        util::log(
                            "index worker did not stop before the shutdown timeout; exiting anyway",
                        );
                    }
                },
                |()| Message::IndexShutdownComplete,
            )
        } else {
            self.quit_state = QuitState::DrainingWrites;
            Task::none()
        };

        Task::batch([stop_index, self.finish_quit()])
    }

    /// Emits `Effect::Exit` once the index worker and pending writes have
    /// drained.
    pub(super) fn finish_quit(&mut self) -> Task {
        if self.quit_state == QuitState::DrainingWrites
            && self.settings_persist.is_idle()
            && self.clipboard_persist.is_idle()
        {
            self.quit_state = QuitState::Exiting;
            return Task::from(Effect::Exit);
        }

        Task::none()
    }

    pub(super) fn ensure_focus(&mut self) -> Task {
        // A delayed focus check from `show()` must not steal focus back from
        // a settings window opened right after the launcher.
        if !self.visible || self.settings_ui.window.is_some() || self.settings_ui.opening {
            return Task::none();
        }

        if let Some(hwnd) = self.hwnd {
            let _ = platform::window::focus(hwnd);
        }

        Task::from(Effect::FocusInput)
    }

    pub(super) fn hide(&mut self) -> Task {
        if let Some(hwnd) = self.hwnd {
            platform::window::hide(hwnd);
        }

        self.visible = false;
        self.focused = false;
        self.remember_calc();
        self.reset_search();

        self.window_id.map_or_else(Task::none, |id| {
            Task::from(Effect::SetWindowMode(id, false))
        })
    }

    pub(super) fn handle_event(&mut self, window_id: WindowId, event: AppEvent) -> Task {
        if self.settings_ui.window == Some(window_id) {
            return match event {
                AppEvent::Window(WindowEvent::Closed) => {
                    self.settings_ui.window = None;
                    self.settings_ui.opening = false;
                    self.settings_ui.recording = None;
                    util::log("settings window closed");
                    Task::none()
                }
                // Recording captures keys in whatever window has focus, so
                // Settings key presses must reach the same handler as those
                // from the launcher. Otherwise the combination never registers.
                AppEvent::Keyboard {
                    key,
                    modifiers,
                    repeat,
                } if self.settings_ui.recording.is_some() => {
                    self.handle_key(key, modifiers, repeat)
                }
                AppEvent::Keyboard {
                    key: AppKey::Named(name),
                    ..
                } if name == "Escape" => self.close_settings(),
                AppEvent::Window(_) | AppEvent::Keyboard { .. } => Task::none(),
            };
        }

        match event {
            AppEvent::Keyboard {
                key,
                modifiers,
                repeat,
            } => self.handle_key(key, modifiers, repeat),
            AppEvent::Window(WindowEvent::Focused) => {
                self.focused = true;

                if self.visible {
                    Task::from(Effect::FocusInput)
                } else {
                    Task::none()
                }
            }
            AppEvent::Window(WindowEvent::Unfocused) => {
                // Settings shares focus with the launcher. Losing focus to it
                // (or while it is opening) must not close the launcher;
                // clicking away with no settings open still hides it.
                if self.visible
                    && self.focused
                    && self.settings_ui.window.is_none()
                    && !self.settings_ui.opening
                {
                    self.hide()
                } else {
                    self.focused = false;
                    Task::none()
                }
            }
            AppEvent::Window(WindowEvent::CloseRequested) => self.hide(),
            AppEvent::Window(_) => Task::none(),
        }
    }
}
