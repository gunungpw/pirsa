//! Settings actions, scope persistence, usage lists, and the settings window.

use super::*;

impl Launcher {
    /// Rebuilds the current file index from scratch.
    pub(super) fn rebuild_index(&mut self) -> Task<Message> {
        self.cancel_file_search();

        if self.scope_dirty() {
            self.settings_notice = Some(SCOPE_RESTART_NOTICE.to_owned());
            return Task::none();
        }

        if let Some(index) = &self.file_index {
            index.rebuild();
        }

        self.index_status = self
            .file_index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        self.start_index_tick()
    }

    /// Refreshes the Settings → Maintenance usage list.
    pub(super) fn refresh_usage(&mut self) -> Task<Message> {
        self.usage_generation = self.usage_generation.wrapping_add(1);
        let generation = self.usage_generation;
        self.apply_usage_rows(&HashMap::new());

        let Some(index) = self.file_index.clone() else {
            return Task::none();
        };
        let ids = self.top_usage_ids();

        if ids.is_empty() {
            return Task::none();
        }

        Task::perform(
            async move { index.resolve_labels(ids).await },
            move |labels| Message::UsageResolved { generation, labels },
        )
    }

    /// Clears launch history for apps and files.
    pub(super) fn reset_usage(&mut self) -> Task<Message> {
        if let Some(index) = &self.file_index {
            index.reset_usage();
        } else {
            self.usage
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        }

        self.confirm_reset_usage = false;
        self.usage_generation = self.usage_generation.wrapping_add(1);
        self.apply_usage_rows(&HashMap::new());
        Task::none()
    }

    /// Builds the most-used rows, using resolved paths for files when available.
    pub(super) fn apply_usage_rows(&mut self, labels: &HashMap<String, String>) {
        let now = now_secs();
        let mut rows: Vec<(f64, String, u32)> = {
            let usage = self
                .usage
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            usage
                .iter()
                .map(|(item_id, stats)| {
                    (
                        frecency::raw(stats, now, &self.frecency),
                        item_id.clone(),
                        stats.launch_count,
                    )
                })
                .collect()
        };

        rows.sort_by(|left, right| right.0.total_cmp(&left.0));
        rows.truncate(SETTINGS_USAGE_LIMIT);

        self.usage_rows = rows
            .into_iter()
            .map(|(_, item_id, launches)| UsageRow {
                label: usage_label(&item_id, labels, &self.apps),
                launches,
            })
            .collect();
    }

    pub(super) fn top_usage_ids(&self) -> Vec<String> {
        let now = now_secs();
        let usage = self
            .usage
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut rows: Vec<(f64, &String)> = usage
            .iter()
            .map(|(item_id, stats)| (frecency::raw(stats, now, &self.frecency), item_id))
            .collect();

        rows.sort_by(|left, right| right.0.total_cmp(&left.0));
        rows.into_iter()
            .take(SETTINGS_USAGE_LIMIT)
            .map(|(_, item_id)| item_id.clone())
            .collect()
    }

    /// Whether the saved scope differs from the running index's scope.
    pub(super) fn scope_dirty(&self) -> bool {
        self.scope.fingerprint() != self.index_fingerprint
    }

    /// Persists a scope edit. The running index keeps its old scope until the
    /// next start, so say so instead of pretending the change is live.
    pub(super) fn scope_changed(&mut self) -> Task<Message> {
        self.persist_scope();
        self.frecency = FrecencyConfig::from_scope(&self.scope);
        self.cancel_file_search();
        self.recompute();
        self.settings_notice = self.scope_dirty().then(|| SCOPE_RESTART_NOTICE.to_owned());
        self.index_status = self
            .file_index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        self.start_index_tick()
    }

    /// Applies a trigger edit, dropping results that belonged to the old mode.
    pub(super) fn apply_trigger_change(&mut self) -> Task<Message> {
        self.cancel_file_search();
        self.selected = 0;

        let term = folders::folder_term(&self.query, &self.scope.trigger)
            .filter(|term| !term.is_empty())
            .map(str::to_owned);

        if term.is_none() {
            self.recompute();
        }

        term.map_or_else(Task::none, |term| self.search_files(term))
    }

    /// Drive letters currently selected, defaulting to the attached drives.
    pub(super) fn selected_letters(&self) -> Vec<char> {
        match &self.scope.drives {
            DriveMode::Selected(letters) => letters.clone(),
            _ => self.drives.iter().map(|drive| drive.info.letter).collect(),
        }
    }

    /// Persists settings only in the real app. The root test binary links
    /// pirsa-core without cfg(test), so calling Settings::save directly from a
    /// test would overwrite the installed launcher's settings.
    #[allow(clippy::unused_self)]
    pub(super) fn persist_settings(&mut self) {
        #[cfg(not(test))]
        if let Err(error) = self.settings.save() {
            self.settings_notice = Some(format!("Could not save settings: {error}"));
        }
    }

    /// Same isolation rule for settings.toml.
    #[allow(clippy::unused_self)]
    pub(super) fn persist_scope(&mut self) {
        #[cfg(not(test))]
        if let Err(error) = self.scope.save() {
            self.settings_notice = Some(format!("Could not save settings: {error}"));
        }
    }

    pub(super) fn update_settings(&mut self, message: SettingsAction) -> Task<Message> {
        match message {
            SettingsAction::FontChanged(font) => {
                self.settings.font = font;
                self.persist_settings();
                Task::from(Effect::LoadFont(font))
            }
            SettingsAction::AppNameFontChanged(font) => {
                self.settings.app_name_font = font;
                self.persist_settings();
                Task::from(Effect::LoadFont(font))
            }
            SettingsAction::CategoryFontChanged(font) => {
                self.settings.category_font = font;
                self.persist_settings();
                Task::from(Effect::LoadFont(font))
            }
            SettingsAction::ThemeChanged(theme) => {
                self.settings.theme = theme;
                self.theme = theme;
                self.persist_settings();
                Task::none()
            }
            SettingsAction::BindingRecordRequested(action) => {
                self.recording = Some(action);
                self.settings_notice = None;
                Task::none()
            }
            SettingsAction::BindingRecorded(chord) => {
                let Some(action) = self.recording else {
                    return Task::none();
                };
                self.apply_recorded_binding(action, chord)
            }
            SettingsAction::BindingRecordCancelled => {
                self.recording = None;
                Task::none()
            }
            SettingsAction::BindingCleared(action) => {
                self.recording = None;

                if action.is_global() {
                    self.settings_notice = Some(
                        "Global bindings cannot be cleared; record another combination.".to_owned(),
                    );
                    return Task::none();
                }

                self.settings.clear_binding(action);
                self.persist_settings();
                self.settings_notice = None;
                Task::none()
            }
            SettingsAction::Close => self.close_settings(),
            SettingsAction::ScopePresetChanged(preset) => {
                self.scope.drives = match preset {
                    ScopePreset::Profile => DriveMode::Profile,
                    ScopePreset::Fixed => DriveMode::Fixed,
                    ScopePreset::All => DriveMode::All,
                    ScopePreset::Selected => {
                        let letters = self.selected_letters();

                        if letters.is_empty() {
                            DriveMode::Profile
                        } else {
                            DriveMode::Selected(letters)
                        }
                    }
                };

                self.scope_changed()
            }
            SettingsAction::DriveToggled(letter, checked) => {
                let mut letters = self.selected_letters();

                if checked {
                    if !letters.contains(&letter) {
                        letters.push(letter);
                    }
                } else {
                    letters.retain(|existing| *existing != letter);
                }

                letters.sort_unstable();

                self.scope.drives = if letters.is_empty() {
                    DriveMode::Profile
                } else {
                    DriveMode::Selected(letters)
                };

                self.scope_changed()
            }
            SettingsAction::AddFolderRequested => {
                Task::perform(platform::pick_folder(), Message::FolderPicked)
            }
            SettingsAction::IncludeRemoved(path) => {
                self.scope.remove_include(&path);
                self.scope_changed()
            }
            SettingsAction::ExcludeDraftChanged(draft) => {
                self.exclude_draft = draft;
                Task::none()
            }
            SettingsAction::ExcludeAdded => {
                if self.scope.add_exclude(&self.exclude_draft) {
                    self.exclude_draft.clear();
                    return self.scope_changed();
                }

                self.exclude_draft.clear();
                Task::none()
            }
            SettingsAction::ExcludeRemoved(rule) => {
                self.scope.remove_exclude(&rule);
                self.scope_changed()
            }
            SettingsAction::DepthChanged(depth) => {
                // Only stores the new depth; the rebuild waits for release so a
                // drag does not restart the indexer on every step.
                self.scope.set_depth(depth as usize);
                self.persist_scope();
                Task::none()
            }
            SettingsAction::ScopeCommitted => self.scope_changed(),
            SettingsAction::HiddenToggled(hidden) => {
                self.scope.include_hidden = hidden;
                self.scope_changed()
            }
            SettingsAction::TriggerDraftChanged(draft) => {
                self.trigger_draft = draft;
                Task::none()
            }
            SettingsAction::TriggerCommitted => {
                if self.scope.set_trigger(&self.trigger_draft) {
                    self.trigger_draft = self.scope.trigger.clone();
                    self.persist_scope();
                    self.settings_notice = None;
                    self.apply_trigger_change()
                } else {
                    self.settings_notice = Some(
                        "The file-search trigger must be 1–8 characters without spaces or “=”."
                            .to_owned(),
                    );
                    Task::none()
                }
            }
            SettingsAction::ResetUsageRequested => {
                self.confirm_reset_usage = true;
                Task::none()
            }
            SettingsAction::ResetUsageConfirmed => self.reset_usage(),
            SettingsAction::ResetUsageCancelled => {
                self.confirm_reset_usage = false;
                Task::none()
            }
            SettingsAction::RefreshUsage => self.refresh_usage(),
            SettingsAction::RebuildIndex => self.rebuild_index(),
            SettingsAction::CategorySelected(category) => {
                self.settings_category = category;
                Task::none()
            }
        }
    }

    pub(super) fn close_settings(&mut self) -> Task<Message> {
        self.recording = None;
        self.settings_opening = false;
        self.settings_window
            .take()
            .map_or_else(Task::none, |id| Task::from(Effect::CloseWindow(id)))
    }

    pub(super) fn open_settings(&mut self) -> Task<Message> {
        // A saved font may no longer be installed. Normalize before the
        // pickers are built so they only show working choices.
        if self.settings.use_available_fonts(available_fonts()) {
            self.persist_settings();
            util::log("configured fonts are not installed; using available fonts");
        }

        // Drive details arrive from the background refresh started at boot;
        // keep the last known list until then.
        self.confirm_reset_usage = false;

        let task = if let Some(id) = self.settings_window {
            Task::from(Effect::FocusWindow(id))
        } else {
            // The launcher stays visible, so remember the pending open before
            // the new window takes focus and emits an Unfocused event.
            self.settings_opening = true;
            // The adapter records the native id when the open lands, so a
            // failed open never leaves a dead id behind.
            let id = WindowId::next();
            self.trigger_draft = self.scope.trigger.clone();
            self.settings_notice = self.scope_dirty().then(|| SCOPE_RESTART_NOTICE.to_owned());
            util::log("opening settings window");
            Task::from(Effect::OpenSettingsWindow { id })
        };

        let usage = self.refresh_usage();

        // The open task runs first, so the settings window appears right away;
        // usage labels resolve in the background. The launcher is not hidden.
        Task::batch([task, usage])
    }

    /// Loads drive labels and free space without blocking the UI thread.
    pub(super) fn refresh_drives() -> Task<Message> {
        Task::perform(async { platform::drives::list() }, Message::DrivesLoaded)
    }
}
