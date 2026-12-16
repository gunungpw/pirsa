//! Launcher visibility, global requests, and window events.

use super::*;

impl Launcher {
    pub(super) fn finish_index_shutdown(&mut self) -> Task {
        if self.quit_state == QuitState::DrainingIndex {
            self.quit_state = QuitState::DrainingWrites;
        }
        self.finish_quit()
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
            && self.calculator_persist.is_idle()
        {
            self.quit_state = QuitState::Exiting;
            return Task::from(Effect::Exit);
        }

        Task::none()
    }

    pub(super) fn hide(&mut self) -> Task {
        if let Some(hwnd) = self.hwnd {
            platform::window::hide(hwnd);
        }

        self.visible = false;
        self.focused = false;
        let persist = self.remember_calc();
        self.reset_search();

        let window = self.window_id.map_or_else(Task::none, |id| {
            Task::from(Effect::SetWindowMode(id, false))
        });
        Task::batch([persist, window])
    }
}
