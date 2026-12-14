//! File-search mode: index queries, filtering, opening, and revealing.

use pirsa_config::search_scope::IndexPhase;

use super::*;

impl Launcher {
    /// Drops file/folder rows and invalidates any in-flight index search.
    pub(super) fn cancel_file_search(&mut self) {
        self.file_search.cancel.store(true, Ordering::Relaxed);
        self.file_search.entries.clear();
        self.rows.clear();
        self.file_search.generation = self.file_search.generation.wrapping_add(1);
    }

    pub(super) fn search_files(&mut self, term: String) -> Task {
        let Some(index) = self.file_search.index.clone() else {
            return Task::none();
        };
        // Every new search supersedes the previous one: bump the generation
        // so a late reply for an older term cannot overwrite fresher rows,
        // and cancel the outgoing request.
        let generation = self.file_search.generation.wrapping_add(1);
        self.file_search.generation = generation;
        self.file_search.cancel.store(true, Ordering::Relaxed);

        // The token is registered with the launcher immediately, so a
        // newer keystroke cancels this search during its debounce sleep
        // instead of after it (which never coalesced anything).
        let cancel = Arc::new(AtomicBool::new(false));
        self.file_search.cancel = Arc::clone(&cancel);

        // Ask for every hit (the index clamps to its own 5,000-hit cap):
        // the type filter is applied client-side in `refilter_files`, so
        // a small top-N would hide matches ranked below it, and the list
        // scrolls instead of showing only the first screenful.
        let limit = usize::MAX;

        Task::perform(
            async move {
                // Short debounce; the in-memory snapshot answers without disk I/O.
                tokio::time::sleep(Duration::from_millis(40)).await;
                if cancel.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                index.search_with_token(term, limit, cancel).await
            },
            move |files| Message::FileSearchComplete { generation, files },
        )
    }

    pub(super) fn start_index_tick(&mut self) -> Task {
        if !self.file_search.status.is_building() || self.file_search.tick_pending {
            return Task::none();
        }

        self.file_search.tick_generation = self.file_search.tick_generation.wrapping_add(1);
        let generation = self.file_search.tick_generation;
        self.file_search.tick_pending = true;

        Task::future(async move {
            tokio::time::sleep(INDEX_TICK_INTERVAL).await;
            Message::IndexTick { generation }
        })
    }

    /// Handles one index-status poll. Only the currently armed tick is
    /// accepted (single-flight); it either re-arms exactly one successor or
    /// stops. A dead or non-progressing worker is marked `Failed` so the UI
    /// never polls a stuck build forever.
    pub(super) fn handle_index_tick(&mut self, generation: u64) -> Task {
        if !self.file_search.tick_pending || generation != self.file_search.tick_generation {
            return Task::none();
        }
        self.file_search.tick_pending = false;

        let previous = self.file_search.status;

        if let Some(index) = &self.file_search.index {
            if self.file_search.status.is_building() && !index.is_worker_alive() {
                util::log("file index worker stopped during a build; marking the index failed");
                self.file_search.status.phase = IndexPhase::Failed;
            } else {
                self.file_search.status = index.status();
            }
        }

        if self.file_search.status.is_building() {
            if self.file_search.status == previous {
                self.file_search.tick_stalled = self.file_search.tick_stalled.saturating_add(1);
            } else {
                self.file_search.tick_stalled = 0;
            }

            if self.file_search.tick_stalled >= INDEX_TICK_STALL_LIMIT {
                util::log(format!(
                    "file index build made no progress for {} ticks; marking the index failed",
                    self.file_search.tick_stalled
                ));
                self.file_search.status.phase = IndexPhase::Failed;
                self.file_search.tick_stalled = 0;
            }
        } else {
            self.file_search.tick_stalled = 0;
        }

        // Only re-run the search when the build finished (or the entry
        // count changed while idle); re-searching on every 400 ms tick
        // while the index grows is wasted work.
        let building = self.file_search.status.is_building();
        let entries_changed = previous.entries != self.file_search.status.entries;
        let should_refresh = (entries_changed || previous.is_building()) && !building;

        let refresh = if !should_refresh {
            Task::none()
        } else if self.mode == Mode::Files {
            let term = self.query.trim().to_owned();

            if term.is_empty() {
                Task::none()
            } else {
                self.search_files(term)
            }
        } else {
            Task::none()
        };

        Task::batch([refresh, self.start_index_tick()])
    }

    pub(super) fn open_file_path(&mut self, path: &std::path::Path) -> Task {
        if let Some(file) = self
            .file_search
            .entries
            .iter()
            .find(|file| file.path() == path)
            && let Some(index) = &self.file_search.index
        {
            index.record_launch(file.usage_key().to_owned());
        }

        Self::open_path(path)
    }

    pub(super) fn open_path(path: &std::path::Path) -> Task {
        // ShellExecuteW runs a nested Windows message loop, so run it off the
        // UI thread just like app launches.
        let path = path.to_path_buf();
        let open = path.clone();

        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || platform::open_path(&open))
                    .await
                    .unwrap_or_else(|_| {
                        Err(platform::PlatformError::Shell {
                            operation: "open",
                            code: -1,
                            message: "the open task failed unexpectedly".to_owned(),
                        })
                    })
            },
            move |result| Message::OpenPathComplete { path, result },
        )
    }

    /// Builds file and folder rows from the index snapshot, preserving its
    /// ranking. Both kinds share one list so a folder launch records usage just
    /// like a file launch.
    pub(super) fn apply_file_hits(&mut self, hits: Vec<FileEntry>) {
        self.file_search.entries = hits;
        self.refilter_files();
    }

    /// Rebuilds the visible rows from `files` using the active filter.
    pub(super) fn refilter_files(&mut self) {
        self.rows.clear();

        for (index, file) in self.file_search.entries.iter().enumerate() {
            if self.file_search.filter.matches(file) {
                self.rows.push(ResultRow::File(index));
            }
        }

        let selectable = self.selectable_count();

        if self.selected >= selectable {
            self.selected = selectable.saturating_sub(1);
        }
    }

    /// Cycles the file filter in Files mode. The Next/Previous file filter
    /// bindings (Ctrl+W / Ctrl+E by default) move through the chips in
    /// either direction; both wrap around.
    pub(super) fn cycle_file_filter(&mut self, reverse: bool) -> Task {
        if self.mode != Mode::Files {
            return Task::none();
        }

        let current = self.file_search.filter;
        let next = if reverse {
            current.previous()
        } else {
            current.next()
        };

        self.file_search.filter = next;
        self.refilter_files();
        self.selected = 0;
        Task::none()
    }

    pub(super) fn enter_files(&mut self) -> Task {
        self.remember_calc();
        self.switch_mode(Mode::Files);
        self.file_search.filter = FileFilter::All;
        Task::from(Effect::FocusInput)
    }

    pub(super) fn leave_files(&mut self) -> Task {
        self.switch_mode(Mode::Search);
        self.file_search.filter = FileFilter::All;
        self.recompute();
        Task::from(Effect::FocusInput)
    }

    pub(super) fn toggle_files(&mut self) -> Task {
        if self.mode == Mode::Files {
            self.leave_files()
        } else {
            self.enter_files()
        }
    }

    /// Global file-search chord: show the launcher in Files mode. When it is
    /// already visible, Alt+L toggles back out of Files instead.
    pub(super) fn open_files(&mut self) -> Task {
        if self.visible {
            return self.toggle_files();
        }

        let show = self.show();
        self.enter_files();
        Task::batch([show, Task::from(Effect::FocusInput)])
    }

    /// Opens Explorer with the selected file or folder selected.
    pub(super) fn reveal_selected(&mut self) -> Task {
        let Some(ResultRow::File(index)) = self.rows.get(self.selected) else {
            return Task::none();
        };
        let Some(file) = self.file_search.entries.get(*index) else {
            return Task::none();
        };

        let name = file.name().to_owned();
        let path = file.path().to_path_buf();

        if let Err(error) = platform::reveal_path(&path) {
            self.error = Some(format!("Could not reveal {name}: {error}"));
            return Task::none();
        }

        self.hide()
    }
}
