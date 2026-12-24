//! Settings actions, scope persistence, usage lists, and the settings window.

use pirsa_rank::matching::top_k;

use super::*;

/// Top usage rows by frecency raw score, borrowed from the usage map
/// (no id clones until the survivors are known). Shared by the
/// Settings → Maintenance list and the `--top-usage` CLI so the ranking
/// cannot drift between them. Returns `(score, item, launches,
/// last_used)` best-first, at most `limit` rows.
#[must_use]
pub(crate) fn top_usage_rows<'a>(
    usage: &'a HashMap<ItemId, UsageStats>,
    config: &FrecencyConfig,
    limit: usize,
) -> Vec<(f64, &'a ItemId, u32, i64)> {
    let now = util::now_secs();
    let rows: Vec<(f64, &ItemId, u32, i64)> = usage
        .iter()
        .map(|(item_id, stats)| {
            (
                frecency::raw(stats, now, config),
                item_id,
                stats.launch_count,
                stats.last_used,
            )
        })
        .collect();
    top_k(rows, limit, |left, right| right.0.total_cmp(&left.0))
}

impl Launcher {
    pub(super) fn finish_settings_persist(
        &mut self,
        generation: u64,
        result: Result<(), String>,
    ) -> Task {
        if let Err(error) = &result {
            self.settings_ui.notice = Some(format!("Could not save settings: {error}"));
        }
        let next = match self.settings_persist.complete(generation) {
            Some(next) => self.start_settings_write(next),
            None => Task::none(),
        };
        Task::batch([next, self.finish_quit()])
    }

    pub(super) fn finish_usage_resolved(
        &mut self,
        generation: u64,
        labels: HashMap<ItemId, String>,
    ) -> Task {
        if generation == self.settings_ui.usage_generation {
            self.apply_usage_rows(&labels);
        }

        Task::none()
    }

    pub(super) fn folder_picked(&mut self, picked: Option<PathBuf>) -> Task {
        match picked {
            Some(path) => {
                self.scope.add_include(path);
                self.scope_changed()
            }
            None => Task::none(),
        }
    }

    /// Rebuilds the current file index from scratch.
    pub(super) fn rebuild_index(&mut self) -> Task {
        self.cancel_file_search();
        let refresh = self.refresh_active_rows();

        // A pending scope edit applies live (the worker rescans under the
        // new scope, which subsumes the rebuild); only without a live
        // worker does the restart notice remain.
        let was_dirty = self.scope_dirty();
        let applied = was_dirty && self.apply_scope_to_index();
        if was_dirty && !applied {
            self.settings_ui.notice = Some(SCOPE_RESTART_NOTICE.to_owned());
            return refresh;
        }

        if !applied && let Some(index) = &self.file_search.index {
            index.rebuild();
        }

        self.file_search.status = self
            .file_search
            .index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        self.file_search.heartbeat_age = 0;
        Task::batch([refresh, self.start_index_tick()])
    }

    /// Refreshes the Settings → Maintenance usage list.
    pub(super) fn refresh_usage(&mut self) -> Task {
        self.settings_ui.usage_generation = self.settings_ui.usage_generation.wrapping_add(1);
        let generation = self.settings_ui.usage_generation;
        self.apply_usage_rows(&HashMap::new());

        let Some(index) = self.file_search.index.clone() else {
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
    pub(super) fn reset_usage(&mut self) -> Task {
        if let Some(index) = &self.file_search.index {
            index.reset_usage();
        } else {
            util::write_recover(&self.usage).clear();
        }

        self.settings_ui.confirm_reset = false;
        self.settings_ui.usage_generation = self.settings_ui.usage_generation.wrapping_add(1);
        self.apply_usage_rows(&HashMap::new());
        Task::none()
    }

    /// Builds the most-used rows, using resolved paths for files when available.
    pub(super) fn apply_usage_rows(&mut self, labels: &HashMap<ItemId, String>) {
        let usage = util::read_recover(&self.usage);

        self.settings_ui.usage_rows = top_usage_rows(&usage, &self.frecency, SETTINGS_USAGE_LIMIT)
            .into_iter()
            .map(|(_, item_id, launches, _)| UsageRow {
                label: usage_label(item_id, labels, &self.apps),
                launches,
            })
            .collect();
    }

    pub(super) fn top_usage_ids(&self) -> Vec<ItemId> {
        let usage = util::read_recover(&self.usage);
        top_usage_rows(&usage, &self.frecency, SETTINGS_USAGE_LIMIT)
            .into_iter()
            .map(|(_, item_id, _, _)| item_id.clone())
            .collect()
    }

    /// Whether the saved scope differs from the running index's scope.
    pub(super) fn scope_dirty(&self) -> bool {
        self.scope.fingerprint() != self.file_search.fingerprint
    }

    /// Hands the current scope to the live index worker, which stops its
    /// watcher, rescans under the new roots/compilation, and respawns the
    /// watcher. On success the tracked fingerprint follows and no notice
    /// is shown; without a live worker the restart notice remains.
    fn apply_scope_to_index(&mut self) -> bool {
        let Some(index) = self.file_search.index.clone() else {
            return false;
        };
        if !index.update_scope(&self.scope) {
            return false;
        }
        self.file_search.fingerprint = self.scope.fingerprint();
        self.settings_ui.notice = None;
        true
    }

    /// Persists a scope edit and applies it to the running index live.
    pub(super) fn scope_changed(&mut self) -> Task {
        let persist = self.persist_scope();
        self.frecency = FrecencyConfig::from_scope(&self.scope);
        self.cancel_file_search();
        let refresh = self.refresh_active_rows();
        if !self.apply_scope_to_index() {
            self.settings_ui.notice = self.scope_dirty().then(|| SCOPE_RESTART_NOTICE.to_owned());
        }
        self.file_search.status = self
            .file_search
            .index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        self.file_search.heartbeat_age = 0;
        Task::batch([persist, refresh, self.start_index_tick()])
    }

    /// Persists settings off the UI thread. Test/preview launchers carry
    /// an explicit temp `config_path` (see `empty_with_scope`), so
    /// `save_to` is used there and the installed app's `settings.toml`
    /// is never touched; production launchers persist to the shared
    /// file. Writes are serialized + coalesced by [`PersistState`]:
    /// rapid changes during a write become one follow-up write with the
    /// latest snapshot instead of competing writes racing on the lock.
    pub(super) fn persist_settings(&mut self) -> Task {
        self.request_settings_persist()
    }

    /// Same writer (and same file) for the `[file-search]` section.
    pub(super) fn persist_scope(&mut self) -> Task {
        self.request_settings_persist()
    }

    fn request_settings_persist(&mut self) -> Task {
        match self.settings_persist.request() {
            Some(generation) => self.start_settings_write(generation),
            None => Task::none(),
        }
    }

    pub(super) fn start_settings_write(&mut self, generation: u64) -> Task {
        let settings = self.settings.clone();
        let scope = self.scope.clone();
        let config_path = self.persist_paths.config.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    if let Some(path) = &config_path {
                        settings.save_to(path).map_err(|error| error.to_string())?;
                        scope.save_to(path).map_err(|error| error.to_string())
                    } else {
                        settings.save().map_err(|error| error.to_string())?;
                        scope.save().map_err(|error| error.to_string())
                    }
                })
                .await
                .unwrap_or_else(|_| Err("settings save task failed".to_owned()))
            },
            move |result| Message::SettingsPersistComplete { generation, result },
        )
    }

    // One arm per settings action; the linear dispatch is the point.
    #[allow(clippy::too_many_lines)]
    pub(super) fn update_settings(&mut self, message: SettingsAction) -> Task {
        match message {
            SettingsAction::FontChanged(font) => {
                self.settings.font = font;
                self.persist_settings()
            }
            SettingsAction::AppNameFontChanged(font) => {
                self.settings.app_name_font = font;
                self.persist_settings()
            }
            SettingsAction::CategoryFontChanged(font) => {
                self.settings.category_font = font;
                self.persist_settings()
            }
            SettingsAction::FileResultFontSizeChanged(size) => {
                self.settings.set_file_result_font_size(size);
                self.persist_settings()
            }
            SettingsAction::ThemeChanged(theme) => {
                self.settings.theme = theme;
                self.persist_settings()
            }
            SettingsAction::CornerRadiusChanged(radius) => {
                self.settings.corner_radius = radius;
                self.persist_settings()
            }
            SettingsAction::AnimationsChanged(enabled) => {
                self.settings.animations = enabled;
                self.persist_settings()
            }
            SettingsAction::BindingRecordRequested(action) => {
                self.settings_ui.recording = Some(action);
                self.settings_ui.notice = None;
                Task::none()
            }
            SettingsAction::BindingRecorded(chord) => {
                let Some(action) = self.settings_ui.recording else {
                    return Task::none();
                };
                self.apply_recorded_binding(action, chord)
            }
            SettingsAction::BindingRecordCancelled => {
                self.settings_ui.recording = None;
                Task::none()
            }
            SettingsAction::BindingReset(action) => {
                self.settings_ui.recording = None;
                let Some(chord) = action.default_chord() else {
                    return Task::none();
                };

                if self.settings.binding(action) == Some(&chord) {
                    self.settings_ui.notice = None;
                    return Task::none();
                }

                // Same path as recording a chord: global actions wait for
                // Windows to confirm, local ones persist immediately.
                self.apply_recorded_binding(action, chord)
            }
            SettingsAction::BindingCleared(action) => {
                self.settings_ui.recording = None;

                if action.is_global() {
                    self.settings_ui.notice = Some(
                        "Global bindings cannot be cleared; record another combination.".to_owned(),
                    );
                    return Task::none();
                }

                self.settings.clear_binding(action);
                self.settings_ui.notice = None;
                self.persist_settings()
            }
            SettingsAction::Close => self.close_settings(),
            SettingsAction::DotFilesToggled(enabled) => {
                self.scope.set_skip_dotfiles(enabled);
                self.scope_changed()
            }
            SettingsAction::DotNameAdded => {
                if self.scope.add_dot_name(&self.settings_ui.dot_name_draft) {
                    self.settings_ui.dot_name_draft.clear();
                    return self.scope_changed();
                }

                self.settings_ui.dot_name_draft.clear();
                Task::none()
            }
            SettingsAction::DotNameRemoved(name) => {
                self.scope.remove_dot_name(&name);
                self.scope_changed()
            }
            SettingsAction::DotNameDraftChanged(draft) => {
                self.settings_ui.dot_name_draft = draft;
                Task::none()
            }
            SettingsAction::AddFolderRequested => {
                Task::perform(platform::pick_folder(), Message::FolderPicked)
            }
            SettingsAction::IncludeRemoved(path) => {
                self.scope.remove_include(&path);
                self.scope_changed()
            }
            SettingsAction::ExcludeDraftChanged(draft) => {
                self.settings_ui.exclude_draft = draft;
                Task::none()
            }
            SettingsAction::ExcludeAdded => {
                if self.scope.add_exclude(&self.settings_ui.exclude_draft) {
                    self.settings_ui.exclude_draft.clear();
                    return self.scope_changed();
                }

                self.settings_ui.exclude_draft.clear();
                Task::none()
            }
            SettingsAction::ExcludeRemoved(rule) => {
                self.scope.remove_exclude(&rule);
                self.scope_changed()
            }
            SettingsAction::DepthChanged(depth) => {
                // The depth control is discrete +/- steppers (no drag),
                // so commit immediately like every other scope edit.
                self.scope.set_depth(depth);
                self.scope_changed()
            }

            SettingsAction::ResetUsageRequested => {
                self.settings_ui.confirm_reset = true;
                Task::none()
            }
            SettingsAction::ResetUsageConfirmed => self.reset_usage(),
            SettingsAction::ResetUsageCancelled => {
                self.settings_ui.confirm_reset = false;
                Task::none()
            }
            SettingsAction::ClearCalculatorHistory => self.clear_calculator_history(),
            SettingsAction::ClearClipboardHistory => self.clear_clipboard_history(),
            SettingsAction::ClipboardCapturePausedChanged(paused) => {
                self.settings.clipboard_paused = paused;
                self.persist_settings()
            }
            SettingsAction::RefreshUsage => self.refresh_usage(),
            SettingsAction::RebuildIndex => self.rebuild_index(),
            SettingsAction::CategorySelected(category) => {
                self.settings_ui.category = category;
                Task::none()
            }
        }
    }

    pub(super) fn close_settings(&mut self) -> Task {
        self.settings_ui.recording = None;
        self.settings_ui.opening = false;
        self.settings_ui
            .window
            .take()
            .map_or_else(Task::none, |id| Task::from(Effect::CloseWindow(id)))
    }

    pub(super) fn open_settings(&mut self) -> Task {
        // A saved font may no longer be installed. Normalize before the
        // pickers are built so they only show working choices.
        let mut persist = Task::none();
        if self.settings.use_available_fonts(available_fonts()) {
            persist = self.persist_settings();
            util::log("configured fonts are not installed; using available fonts");
        }

        self.settings_ui.confirm_reset = false;

        let task = if let Some(id) = self.settings_ui.window {
            // Already open: re-emitting the open effect lets the shell
            // show and focus the existing settings window.
            Task::from(Effect::OpenSettingsWindow { id })
        } else {
            // Remember the pending open before the new window takes focus
            // and emits an Unfocused event (the shell hides the launcher
            // window behind Settings meanwhile; see RFC 0005 §5).
            self.settings_ui.opening = true;
            // The adapter records the native id when the open lands, so a
            // failed open never leaves a dead id behind.
            let id = WindowId::next();
            self.settings_ui.notice = self.scope_dirty().then(|| SCOPE_RESTART_NOTICE.to_owned());
            util::log("opening settings window");
            Task::from(Effect::OpenSettingsWindow { id })
        };

        let usage = self.refresh_usage();

        // The open task runs first, so the settings window appears right away;
        // usage labels resolve in the background.
        Task::batch([task, usage, persist])
    }
}

/// Installed system fonts plus families loaded from `~/.local/share/fonts`.
///
/// Cached because the settings view asks for the list on every frame.
#[must_use]
pub fn available_fonts() -> &'static [FontChoice] {
    static FONTS: OnceLock<Vec<FontChoice>> = OnceLock::new();

    FONTS.get_or_init(|| {
        let mut fonts = FontChoice::ALL.to_vec();

        for choice in &platform::local_fonts().choices {
            if !fonts
                .iter()
                .any(|font| font.name().eq_ignore_ascii_case(choice.name()))
            {
                fonts.push(*choice);
            }
        }

        fonts
    })
}

fn usage_label(item_id: &ItemId, labels: &HashMap<ItemId, String>, apps: &[AppEntry]) -> String {
    if let Some(key) = item_id.strip_prefix("app:") {
        apps.iter()
            .find(|app| app.search_key() == key)
            .map_or_else(|| key.to_owned(), |app| app.name().to_owned())
    } else if let Some(path) = item_id.strip_prefix("file:") {
        labels
            .get(item_id)
            .cloned()
            .unwrap_or_else(|| path.to_owned())
    } else {
        item_id.as_str().to_owned()
    }
}
