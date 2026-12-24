//! App search, result ranking, scanning, and activation.

use super::*;

const NO_APPS_ERROR: &str = "No Start Menu applications were found.";

impl Launcher {
    pub(super) fn finish_launch(
        &mut self,
        key: String,
        name: String,
        result: Result<(), platform::PlatformError>,
    ) -> Task {
        match result {
            Ok(()) => {
                // Remember the launch before hiding so the next visit
                // already shows this app near the top of the list.
                if let Some(index) = &self.file_search.index {
                    index.record_launch(pirsa_rank::ids::app_item_id(&key));
                }
                self.hide()
            }
            Err(error) => {
                self.error = Some(format!("Could not launch {name}: {error}"));
                util::log(format!("launch failed for {name}: {error}"));
                Task::none()
            }
        }
    }

    /// Shared reset for every mode switch: set the mode, drop the query
    /// and any calculator result, cancel in-flight file search, and
    /// reset the selection. Mode-specific entry work (filter reset,
    /// refilter, recompute) stays with the individual enter/leave fns.
    pub(super) fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.query.clear();
        self.calculator.result = None;
        self.calculator.error = None;
        self.calculator.history_selected = None;
        self.cancel_file_search();
        self.selected = 0;
    }

    pub(super) fn change_query(&mut self, query: String) -> Task {
        self.query = query;
        self.error = None;

        if self.mode == Mode::Calculator {
            return self.evaluate_calculator();
        }

        self.calculator.result = None;
        self.calculator.error = None;

        if self.mode == Mode::Clipboard {
            self.selected = 0;
            self.refilter_clipboard();
            return Task::none();
        }

        if self.mode == Mode::Unicode {
            self.cancel_file_search();
            self.selected = 0;
            self.refilter_unicode();
            return Task::none();
        }

        if self.mode == Mode::Files {
            self.selected = 0;
            let term = self.query.trim().to_owned();

            if term.is_empty() {
                self.cancel_file_search();
                return Task::none();
            }

            // Keep the previous rows visible while the debounced search
            // runs so fast typing does not flash an empty list;
            // `search_files` bumps the generation and cancels the stale
            // request itself.
            return self.search_files(term);
        }

        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
        Task::none()
    }

    pub(super) fn clear_query(&mut self) -> Task {
        self.change_query(String::new())
    }

    /// Rebuilds the rows for the active mode after a file-search
    /// cancellation (scope edit or index rebuild): app search
    /// recomputes, clipboard refilters, file search re-runs for the
    /// typed query. Without this, non-Search modes keep the blank rows
    /// `cancel_file_search` left behind.
    pub(super) fn refresh_active_rows(&mut self) -> Task {
        match self.mode {
            Mode::Search => {
                self.recompute();
                Task::none()
            }
            Mode::Clipboard => {
                self.refilter_clipboard();
                Task::none()
            }
            Mode::Unicode => {
                self.refilter_unicode();
                Task::none()
            }
            Mode::Files => {
                let term = self.query.trim().to_owned();
                if term.is_empty() {
                    Task::none()
                } else {
                    self.search_files(term)
                }
            }
            Mode::Calculator => Task::none(),
        }
    }

    /// Launches the app identified by its stable search key.
    ///
    /// The key survives rescans, so a click that races a scan can never launch
    /// whichever app happened to move into the same row.
    pub(super) fn activate(&mut self, key: &str) -> Task {
        let Some(index) = self.apps.iter().position(|app| app.search_key() == key) else {
            return Task::none();
        };

        self.activate_app_at(index)
    }

    fn activate_app_at(&mut self, index: usize) -> Task {
        let Some(app) = self.apps.get(index) else {
            return Task::none();
        };

        // Launch off the UI thread. ShellExecuteW runs a nested Windows message
        // loop; calling it inside a UI event handler lets the shell's own
        // tasks re-enter rendering and panic.
        let app = app.clone();
        let key = app.search_key().to_owned();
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

    pub(super) fn activate_selected(&mut self) -> Task {
        if self.mode == Mode::Calculator {
            return self.copy_calc();
        }

        self.activate_row(self.selected)
    }

    /// Launches whatever row sits at `position`: an app, file, or folder.
    pub(super) fn activate_row(&mut self, position: usize) -> Task {
        match self.rows.get(position) {
            Some(ResultRow::App(index)) => self.activate_app_at(*index),
            Some(ResultRow::File(index)) => {
                let Some(file) = self.file_search.entries.get(*index) else {
                    return Task::none();
                };

                let path = file.path().to_path_buf();
                Self::open_path(&path)
            }
            Some(ResultRow::Clipboard(index)) => self.copy_clipboard_entry(*index),
            Some(ResultRow::Unicode(index)) => self.copy_unicode(*index),
            None => Task::none(),
        }
    }

    /// Ctrl+1..9, Ctrl+0, Ctrl+-, and Ctrl+= launch rows 1..12.
    pub(super) fn activate_number(&mut self, number: usize) -> Task {
        self.activate_row(number.saturating_sub(1))
    }

    /// Starts an asynchronous scan and tags it with a new generation.
    pub(super) fn begin_scan(&mut self) -> Task {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;
        self.indexing = true;
        self.file_search.rescan_queued = false;

        Task::perform(platform::scan(), move |scan| Message::ScanComplete {
            generation,
            scan,
        })
    }

    pub(super) fn rescan(&mut self) -> Task {
        // The scan worker serializes scans, so a request that arrives mid-scan
        // is queued and starts as soon as the current one lands.
        if self.indexing {
            self.file_search.rescan_queued = true;
            return Task::none();
        }

        self.begin_scan()
    }

    /// Replaces the indexed apps and refreshes the visible results. Shared by
    /// the startup scan and F5 so both follow the same rules.
    pub(super) fn apply_scan(&mut self, generation: u64, scan: ScanResult) -> Task {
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
        self.app_index = search::AppIndex::new(&self.apps);
        self.warning = scan.warning;
        self.indexing = false;
        // Only manage the scan's own empty-result error; a launch/open
        // failure that surfaced while the scan ran must survive it.
        if count == 0 {
            self.error = Some(NO_APPS_ERROR.to_owned());
        } else if self.error.as_deref() == Some(NO_APPS_ERROR) {
            self.error = None;
        }
        if self.mode == Mode::Search {
            self.recompute();
            self.selected = 0;
        }

        util::log(format!("indexed {count} apps"));

        if self.file_search.rescan_queued {
            self.file_search.rescan_queued = false;
            return self.begin_scan();
        }

        Task::none()
    }

    /// Clears the query and any error, then rebuilds the result list.
    pub(super) fn reset_search(&mut self) {
        self.file_search.filter = FileFilter::All;
        self.switch_mode(Mode::Search);
        self.error = None;
        self.recompute();
    }

    pub(super) fn recompute(&mut self) {
        if self.mode != Mode::Search {
            // Other modes have their own row builders.
            return;
        }

        let usage = util::read_recover(&self.usage);
        // No result cap: every match is listed and the view scrolls.
        // (An empty query is still limited inside `rank_apps` by the
        // frecency config's top-N, as configured.)
        let hits = search::rank_apps(
            &self.apps,
            &self.app_index,
            &self.query,
            &usage,
            &self.frecency,
            usize::MAX,
        );
        drop(usage);

        self.rows = hits
            .into_iter()
            .map(|hit| ResultRow::App(hit.index))
            .collect();

        self.clamp_selected();
    }

    /// Pulls the selection back into range after the row list shrank.
    pub(super) fn clamp_selected(&mut self) {
        let selectable = self.selectable_count();

        if self.selected >= selectable {
            self.selected = selectable.saturating_sub(1);
        }
    }

    /// Number of selectable rows: every row in the list. The list
    /// scrolls, so selection is not capped at the rows on screen.
    pub(super) fn selectable_count(&self) -> usize {
        self.rows.len()
    }
}
