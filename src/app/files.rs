//! File-search mode: index queries, filtering, sorting, opening, and revealing.

use std::cmp::Ordering as CmpOrdering;

use pirsa_config::search_scope::IndexPhase;

use super::*;

impl Launcher {
    pub(super) fn set_file_filter(&mut self, filter: FileFilter) -> Task {
        self.file_search.filter = filter;
        self.refilter_files();
        self.selected = 0;
        Task::none()
    }

    pub(super) fn apply_file_search_complete(
        &mut self,
        generation: u64,
        files: Vec<Arc<EntryMeta>>,
    ) -> Task {
        if generation != self.file_search.generation {
            return Task::none();
        }

        self.apply_file_hits(files);
        Task::none()
    }

    pub(super) fn finish_open_path(
        &mut self,
        path: PathBuf,
        result: Result<(), platform::PlatformError>,
    ) -> Task {
        match result {
            Ok(()) => {
                // Record the launch only after a successful open, like
                // app launches in `finish_launch`.
                if let Some(file) = self
                    .file_search
                    .entries
                    .iter()
                    .find(|file| file.path() == path)
                    && let Some(index) = &self.file_search.index
                {
                    index.record_launch(file.item_id.clone());
                }
                self.hide()
            }
            Err(error) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );

                self.error = Some(format!("Could not open {name}: {error}"));
                util::log(format!("open failed for {}: {error}", path.display()));

                Task::none()
            }
        }
    }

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
        // Poll while building, and also while a build is marked stalled
        // but its worker is still alive: the heartbeat may resume, and
        // the next tick then clears the failure by itself.
        let worker_alive = self
            .file_search
            .index
            .as_ref()
            .is_some_and(IndexHandle::is_worker_alive);
        let stalled_but_alive =
            self.file_search.heartbeat_age >= INDEX_TICK_STALL_LIMIT && worker_alive;
        if (!self.file_search.status.is_building() && !stalled_but_alive)
            || self.file_search.tick_pending
        {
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
    /// stops. Stall ages on the worker heartbeat, not on entry-count
    /// changes: a dead worker fails the build and stops polling, while a
    /// live-but-stalled worker is marked `Failed` yet keeps being polled
    /// so a resumed heartbeat clears the failure.
    pub(super) fn handle_index_tick(&mut self, generation: u64) -> Task {
        if !self.file_search.tick_pending || generation != self.file_search.tick_generation {
            return Task::none();
        }
        self.file_search.tick_pending = false;

        let previous = self.file_search.status;
        let worker_alive = self
            .file_search
            .index
            .as_ref()
            .is_some_and(IndexHandle::is_worker_alive);
        let fresh = self
            .file_search
            .index
            .as_ref()
            .map_or(previous, IndexHandle::status);

        if fresh.heartbeat != self.file_search.last_heartbeat {
            self.file_search.last_heartbeat = fresh.heartbeat;
            self.file_search.heartbeat_age = 0;
        } else if fresh.is_building() {
            self.file_search.heartbeat_age = self.file_search.heartbeat_age.saturating_add(1);
        } else {
            self.file_search.heartbeat_age = 0;
        }

        if fresh.is_building() && self.file_search.index.is_some() && !worker_alive {
            util::log("file index worker stopped during a build; marking the index failed");
            self.file_search.status = IndexStatus {
                phase: IndexPhase::Failed,
                ..fresh
            };
        } else if fresh.is_building() && self.file_search.heartbeat_age >= INDEX_TICK_STALL_LIMIT {
            // Log once per stall episode: after the first marking tick the
            // local status is already `Failed`, suppressing repeats until
            // a heartbeat advance re-adopts the worker's `Building`.
            if previous.phase != IndexPhase::Failed {
                util::log(format!(
                    "file index build heartbeat stalled for {} ticks; marking the index failed",
                    self.file_search.heartbeat_age
                ));
            }
            self.file_search.status = IndexStatus {
                phase: IndexPhase::Failed,
                ..fresh
            };
        } else {
            self.file_search.status = fresh;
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
    pub(super) fn apply_file_hits(&mut self, hits: Vec<Arc<EntryMeta>>) {
        self.file_search.entries = hits;
        self.refilter_files();
    }

    /// Rebuilds the visible rows from `files` using the active filter
    /// and sort order.
    pub(super) fn refilter_files(&mut self) {
        self.rows.clear();

        let mut visible: Vec<usize> = self
            .file_search
            .entries
            .iter()
            .enumerate()
            .filter(|(_, file)| self.file_search.filter.matches(file))
            .map(|(index, _)| index)
            .collect();
        let key = self.file_search.sort_key;
        let descending = self.file_search.sort_descending;
        visible.sort_by(|&left, &right| {
            let ordering = compare_files(
                &self.file_search.entries[left],
                &self.file_search.entries[right],
                key,
            );
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        });

        self.rows = visible.into_iter().map(ResultRow::File).collect();
        self.clamp_selected();
    }

    /// Selects a sort column from the Files toolbar. Clicking the active
    /// column flips its direction; a new column starts in its default
    /// direction (descending for Modified/Size, ascending for Name).
    pub(super) fn set_file_sort(&mut self, key: FileSortKey) -> Task {
        if self.file_search.sort_key == key {
            self.file_search.sort_descending = !self.file_search.sort_descending;
        } else {
            self.file_search.sort_key = key;
            self.file_search.sort_descending = key.default_descending();
        }
        self.refilter_files();
        self.selected = 0;
        Task::none()
    }

    /// Ctrl+S cycles the sort column; Ctrl+Shift+S flips its direction.
    pub(super) fn cycle_file_sort(&mut self, flip: bool) -> Task {
        if self.mode != Mode::Files {
            return Task::none();
        }
        if flip {
            self.file_search.sort_descending = !self.file_search.sort_descending;
        } else {
            let next = self.file_search.sort_key.next();
            self.file_search.sort_key = next;
            self.file_search.sort_descending = next.default_descending();
        }
        self.refilter_files();
        self.selected = 0;
        Task::none()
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
        let persist = self.remember_calc();
        self.switch_mode(Mode::Files);
        self.file_search.filter = FileFilter::All;
        self.file_search.sort_key = FileSortKey::Modified;
        self.file_search.sort_descending = true;
        Task::batch([persist, Task::from(Effect::FocusInput)])
    }

    /// File-search chord: show the launcher in Files mode. Enter-only —
    /// pressing it while already in Files mode is a no-op, not a toggle
    /// back to app search. (Hiding and reopening resets to app search.)
    pub(super) fn open_files(&mut self) -> Task {
        if self.visible {
            if self.mode == Mode::Files {
                Task::from(Effect::FocusInput)
            } else {
                self.enter_files()
            }
        } else {
            let show = self.show();
            let enter = self.enter_files();
            Task::batch([show, enter])
        }
    }

    /// Opens Explorer with the selected file or folder selected.
    pub(super) fn reveal_selected(&mut self) -> Task {
        let Some(ResultRow::File(index)) = self.rows.get(self.selected) else {
            return Task::none();
        };
        let Some(file) = self.file_search.entries.get(*index) else {
            return Task::none();
        };

        let name = file.name.clone();
        let path = file.path().to_path_buf();

        if let Err(error) = platform::reveal_path(&path) {
            self.error = Some(format!("Could not reveal {name}: {error}"));
            return Task::none();
        }

        self.hide()
    }
}

/// Ordering for two file entries under `key` (never reversed here;
/// the caller applies the ascending/descending direction).
fn compare_files(left: &EntryMeta, right: &EntryMeta, key: FileSortKey) -> CmpOrdering {
    match key {
        FileSortKey::Modified => left.mtime.cmp(&right.mtime),
        FileSortKey::Size => {
            let size_key = |file: &EntryMeta| {
                if file.is_dir {
                    -1
                } else {
                    i64::try_from(file.size).unwrap_or(i64::MAX)
                }
            };
            size_key(left).cmp(&size_key(right))
        }
        FileSortKey::Name => cmp_names_ignore_case(&left.name, &right.name),
    }
}

/// Case-insensitive name ordering without per-comparison allocation.
fn cmp_names_ignore_case(left: &str, right: &str) -> CmpOrdering {
    let mut left = left.chars().flat_map(char::to_lowercase);
    let mut right = right.chars().flat_map(char::to_lowercase);
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) => {
                if a != b {
                    return a.cmp(&b);
                }
            }
            (None, None) => return CmpOrdering::Equal,
            (None, Some(_)) => return CmpOrdering::Less,
            (Some(_), None) => return CmpOrdering::Greater,
        }
    }
}
