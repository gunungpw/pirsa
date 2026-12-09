//! App search, result ranking, scanning, and activation.

use super::*;

impl Launcher {
    pub(super) fn change_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.error = None;

        if self.mode == Mode::Calculator {
            return self.evaluate_calculator();
        }

        self.calc = None;
        self.calc_error = None;

        if self.mode == Mode::Files {
            self.cancel_file_search();
            self.selected = 0;
            let term = self.query.trim().to_owned();

            return if term.is_empty() {
                Task::none()
            } else {
                self.search_files(term)
            };
        }

        // Typing the configured trigger in app search switches to Files mode.
        if let Some(term) =
            folders::folder_term(&self.query, &self.scope.trigger).map(str::to_owned)
        {
            self.enter_files();
            self.query.clone_from(&term);

            return if term.trim().is_empty() {
                Task::none()
            } else {
                self.search_files(term)
            };
        }

        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
        Task::none()
    }

    pub(super) fn clear_query(&mut self) -> Task<Message> {
        self.query.clear();
        self.error = None;

        if self.mode == Mode::Calculator {
            self.calc = None;
            self.calc_error = None;
            self.selected = 0;
            return Task::none();
        }

        self.calc = None;
        self.calc_error = None;

        if self.mode == Mode::Files {
            self.cancel_file_search();
            self.selected = 0;
            return Task::none();
        }

        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
        Task::none()
    }

    /// Launches the app identified by its stable search key.
    ///
    /// The key survives rescans, so a click that races a scan can never launch
    /// whichever app happened to move into the same row.
    pub(super) fn activate(&mut self, key: &str) -> Task<Message> {
        let Some(app) = self.apps.iter().find(|app| app.search_key() == key) else {
            return Task::none();
        };

        // Launch off the UI thread. ShellExecuteW runs a nested Windows message
        // loop; calling it inside a GPUI event handler lets GPUI's own tasks
        // (such as the input cursor blink) re-borrow the App and panic.
        let app = app.clone();
        let key = key.to_owned();
        let name = app.name().to_owned();

        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || platform::launch(&app))
                    .await
                    .unwrap_or_else(|_| {
                        Err(platform::PlatformError::Shell {
                            operation: "start",
                            code: -1,
                            message: "the launch task failed unexpectedly".to_owned(),
                        })
                    })
            },
            move |result| Message::LaunchComplete { key, name, result },
        )
    }

    pub(super) fn activate_selected(&mut self) -> Task<Message> {
        if self.mode == Mode::Calculator {
            return self.copy_calc();
        }

        self.activate_row(self.selected)
    }

    /// Launches whatever row sits at `position`: an app, file, or folder.
    pub(super) fn activate_row(&mut self, position: usize) -> Task<Message> {
        match self.rows.get(position) {
            Some(ResultRow::App(index)) => {
                let Some(app) = self.apps.get(*index) else {
                    return Task::none();
                };

                let key = app.search_key().to_owned();
                self.activate(&key)
            }
            Some(ResultRow::File(index)) => {
                let Some(file) = self.files.get(*index) else {
                    return Task::none();
                };

                let path = file.path().to_path_buf();
                self.open_file_path(&path)
            }
            None => Task::none(),
        }
    }

    /// Ctrl+1..9, Ctrl+0, Ctrl+-, and Ctrl+= launch rows 1..12.
    pub(super) fn activate_number(&mut self, number: usize) -> Task<Message> {
        self.activate_row(number.saturating_sub(1))
    }

    /// Starts an asynchronous scan and tags it with a new generation.
    pub(super) fn begin_scan(&mut self) -> Task<Message> {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;
        self.indexing = true;
        self.rescan_queued = false;

        Task::perform(platform::scan(), move |scan| Message::ScanComplete {
            generation,
            scan,
        })
    }

    pub(super) fn rescan(&mut self) -> Task<Message> {
        // The scan worker serializes scans, so a request that arrives mid-scan
        // is queued and starts as soon as the current one lands.
        if self.indexing {
            self.rescan_queued = true;
            return Task::none();
        }

        self.begin_scan()
    }

    /// Replaces the indexed apps and refreshes the visible results. Shared by
    /// the startup scan and F5 so both follow the same rules.
    pub(super) fn apply_scan(&mut self, generation: u64, scan: ScanResult) -> Task<Message> {
        if generation != self.scan_generation {
            if !cfg!(test) {
                util::log(format!(
                    "ignoring stale scan {generation} (current {})",
                    self.scan_generation
                ));
            }

            return Task::none();
        }

        let count = scan.apps.len();

        self.apps = scan.apps;
        self.warning = scan.warning;
        self.indexing = false;
        self.error = if count == 0 {
            Some("No Start Menu applications were found.".to_owned())
        } else {
            None
        };
        if self.mode == Mode::Search {
            self.recompute();
            self.selected = 0;
        }

        util::log(format!("indexed {count} apps"));

        if self.rescan_queued {
            self.rescan_queued = false;
            return self.begin_scan();
        }

        Task::none()
    }

    /// Clears the query and any error, then rebuilds the result list.
    pub(super) fn reset_search(&mut self) {
        self.mode = Mode::Search;
        self.file_filter = FileFilter::All;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.error = None;
        self.recompute();
        self.selected = 0;
    }

    pub(super) fn recompute(&mut self) {
        if self.mode != Mode::Search
            || folders::folder_term(&self.query, &self.scope.trigger).is_some()
        {
            // Calculator and file modes have their own rows.
            return;
        }

        let usage = util::read_recover(&self.usage);
        let hits = search::rank_apps(
            &self.apps,
            &self.query,
            &usage,
            &self.frecency,
            self.scan_generation,
            self.result_limit(),
        );
        drop(usage);

        self.rows = hits
            .into_iter()
            .map(|hit| ResultRow::App(hit.index))
            .collect();

        let selectable = self.selectable_count();

        if self.selected >= selectable {
            self.selected = selectable.saturating_sub(1);
        }
    }

    /// Number of rows that fit on screen.
    #[allow(clippy::unused_self)]
    #[must_use]
    pub fn result_limit(&self) -> usize {
        MAX_RESULTS
    }

    /// Number of visible app or file rows.
    pub(super) fn selectable_count(&self) -> usize {
        self.rows.len().min(self.result_limit())
    }
}
