//! Launcher state and iced update logic.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use iced::futures::{StreamExt, stream};
use iced::keyboard::key::Named;
use iced::keyboard::{Event as KeyboardEvent, Key, Modifiers};
use iced::widget::image::Handle;
use iced::widget::operation;
use iced::{Event, Subscription, Task, Theme, window};

use pirsa_calc::{CalcOutcome, CalcResult, Calculator};
use pirsa_config::search_scope::{DriveDetails, DriveInfo, DriveMode, IndexStatus, SearchScope};
use pirsa_config::settings::{FontChoice, Settings, ThemeChoice};
use pirsa_config::util;
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::folders;
use pirsa_core::results::ResultRow;
use pirsa_core::search;
use pirsa_core::{AppEntry, FileEntry, HotkeyStatus, Icon, ScanResult};
use pirsa_index::IndexHandle;
use pirsa_platform as platform;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_ui as ui;

const SCOPE_RESTART_NOTICE: &str = "Restart Pirsa to apply file-index scope changes.";
/// Number of rows in the Settings → Maintenance most-used list.
const SETTINGS_USAGE_LIMIT: usize = 10;

/// The application's complete state.
pub struct Launcher {
    pub(crate) apps: Vec<AppEntry>,
    /// Rows for the active query: apps, or files and folders from the index.
    pub(crate) rows: Vec<ResultRow>,
    /// Which mode the launcher is showing.
    pub(crate) mode: ui::Mode,
    /// Optional calculator result in calculator mode.
    pub(crate) calc: Option<CalcResult>,
    /// Error from the calculator engine.
    pub(crate) calc_error: Option<String>,
    /// Numbat calculator, created lazily on the first calculator entry.
    pub(crate) calculator: Option<Calculator>,
    /// Store a calculator startup failure instead of retrying every keystroke.
    pub(crate) calculator_failed: Option<String>,
    /// Shared launch history for apps and files. The index persists it in redb.
    pub(crate) usage: Arc<RwLock<HashMap<String, UsageStats>>>,
    /// Frecency tunables for app and file ranking.
    pub(crate) frecency: FrecencyConfig,
    /// Real application icons, keyed by display name.
    pub(crate) icons: HashMap<String, Handle>,
    /// File and folder entries from the index, indexed by [`ResultRow::File`].
    pub(crate) files: Vec<FileEntry>,
    /// Durable redb file index, if it started.
    pub(crate) file_index: Option<IndexHandle>,
    /// Scope fingerprint the running index was built with.
    pub(crate) index_fingerprint: u64,
    /// File-search trigger, roots, exclusions, and index settings.
    pub(crate) scope: SearchScope,
    pub(crate) drives: Vec<DriveDetails>,
    pub(crate) trigger_draft: String,
    pub(crate) exclude_draft: String,
    pub(crate) index_status: IndexStatus,
    pub(crate) settings: Settings,
    pub(crate) theme: Theme,
    pub(crate) query: String,
    pub(crate) selected: usize,
    pub(crate) visible: bool,
    pub(crate) focused: bool,
    pub(crate) window_id: Option<window::Id>,
    pub(crate) settings_window: Option<window::Id>,
    /// Set as soon as an open is requested, before the window id arrives.
    /// Keeps the launcher visible while the settings window takes focus.
    pub(crate) settings_opening: bool,
    pub(crate) hwnd: Option<isize>,
    pub(crate) hotkey: HotkeyStatus,
    pub(crate) hotkey_label: String,
    pub(crate) calc_label: String,
    /// Hotkey change currently round-tripping through the platform thread.
    pub(crate) hotkey_pending: Option<KeyChord>,
    /// Command currently capturing a recorded key sequence.
    pub(crate) recording: Option<BindingAction>,
    /// Feedback shown inside the settings window, such as a rejected hotkey.
    pub(crate) settings_notice: Option<String>,
    /// Category shown in the settings window's right column.
    pub(crate) settings_category: ui::SettingsCategory,
    /// Most-used apps and files shown in Settings → Maintenance.
    pub(crate) usage_rows: Vec<ui::UsageRow>,
    /// Whether the maintenance pane is asking for reset confirmation.
    pub(crate) confirm_reset_usage: bool,
    /// Generation for asynchronous usage-label resolution.
    pub(crate) usage_generation: u64,
    pub(crate) error: Option<String>,
    pub(crate) warning: Option<String>,
    pub(crate) indexing: bool,
    /// Set when F5 arrives while a scan is running; runs once the scan lands.
    pub(crate) rescan_queued: bool,
    /// Monotonic token for the newest file-index search; older results are discarded.
    pub(crate) file_generation: u64,
    /// Monotonic token for the newest scan; older results are discarded.
    pub(crate) scan_generation: u64,
    /// Monotonic token for the newest icon batch; older results are discarded.
    pub(crate) icon_generation: u64,
}

#[derive(Debug, Clone)]
pub enum Message {
    Ui(ui::Message),
    Settings(ui::SettingsMessage),
    SettingsOpened(window::Id),
    Platform,
    EnsureFocus,
    WindowReady(window::Id, isize),
    ScanComplete {
        generation: u64,
        scan: ScanResult,
    },
    IconsLoaded {
        generation: u64,
        icons: Vec<(String, Icon)>,
    },
    /// Result of a hotkey change that ran off the UI thread.
    HotkeyChangeFinished {
        action: BindingAction,
        chord: KeyChord,
        status: HotkeyStatus,
    },
    /// Result of a redb file-index search for the current query.
    FileSearchComplete {
        generation: u64,
        files: Vec<FileEntry>,
    },
    /// Result of the native folder picker.
    FolderPicked(Option<PathBuf>),
    /// Periodic refresh while the file index is building.
    IndexTick,
    /// Indexed display paths for the usage list.
    UsageResolved {
        generation: u64,
        labels: HashMap<String, String>,
    },
    Event(window::Id, Event),
}

impl Launcher {
    pub fn boot(settings: Settings) -> (Self, Task<Message>) {
        let theme = theme_from_choice(settings.theme);
        let scope = SearchScope::load();
        let trigger_draft = scope.trigger.clone();
        let drives = platform::drives::list();
        let profile =
            std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from);
        let drive_infos: Vec<DriveInfo> = drives.iter().map(|drive| drive.info.clone()).collect();
        let index_config = pirsa_index::IndexConfig::from_scope(&scope, &profile, &drive_infos);
        let index_fingerprint = index_config.fingerprint;
        // Keep the index out of the install directory at all costs: without
        // LOCALAPPDATA there is no durable per-user location to write to.
        let file_index = util::data_directory()
            .map(|directory| pirsa_index::start(directory.join("index.redb"), index_config));
        let usage = file_index.as_ref().map_or_else(
            || Arc::new(RwLock::new(HashMap::new())),
            IndexHandle::usage_map,
        );
        let frecency = FrecencyConfig::from_scope(&scope);
        let index_status = file_index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        let mut launcher = Self {
            apps: Vec::new(),
            rows: Vec::new(),
            mode: ui::Mode::Search,
            calc: None,
            calc_error: None,
            calculator: None,
            calculator_failed: None,
            usage,
            frecency,
            icons: HashMap::new(),
            files: Vec::new(),
            file_index,
            index_fingerprint,
            scope,
            drives,
            trigger_draft,
            exclude_draft: String::new(),
            index_status,
            settings,
            theme,
            query: String::new(),
            selected: 0,
            visible: platform::start_visible(),
            focused: false,
            window_id: None,
            settings_window: None,
            settings_opening: false,
            hwnd: None,
            hotkey: pirsa_activation::hotkey_status(),
            hotkey_label: "Alt+Space".to_owned(),
            calc_label: "Alt+C".to_owned(),
            hotkey_pending: None,
            recording: None,
            settings_notice: None,
            settings_category: ui::SettingsCategory::default(),
            usage_rows: Vec::new(),
            confirm_reset_usage: false,
            usage_generation: 0,
            error: None,
            warning: None,
            indexing: true,
            rescan_queued: false,
            file_generation: 0,
            scan_generation: 0,
            icon_generation: 0,
        };

        let (window_id, open) = window::open(launcher_window_settings(launcher.visible));
        launcher.window_id = Some(window_id);

        let ready = open.then(move |id| {
            window::raw_id::<Message>(id).map(move |raw| Message::WindowReady(id, raw as isize))
        });

        // Do not block window creation on the Start Menu scan. The window
        // appears immediately while the shell worker indexes in the background.
        let scan = launcher.begin_scan();
        let ticks = launcher.start_index_tick();
        let task = Task::batch([ready, scan, ticks]);

        (launcher, task)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ui(message) => self.update_ui(message),
            Message::Settings(message) => self.update_settings(message),
            Message::SettingsOpened(id) => {
                self.settings_window = Some(id);
                self.settings_opening = false;
                Task::none()
            }
            Message::Platform => self.tick(),
            Message::EnsureFocus => self.ensure_focus(),
            Message::ScanComplete { generation, scan } => self.apply_scan(generation, scan),
            Message::IconsLoaded { generation, icons } => {
                if generation != self.icon_generation {
                    return Task::none();
                }

                for (key, icon) in icons {
                    self.icons
                        .insert(key, Handle::from_rgba(icon.width, icon.height, icon.rgba));
                }

                Task::none()
            }
            Message::HotkeyChangeFinished {
                action,
                chord,
                status,
            } => {
                self.hotkey_pending = None;

                if status.available() {
                    self.settings.set_binding(action, chord);
                    if action == BindingAction::ToggleLauncher {
                        self.hotkey = status;
                    }
                    self.settings_notice = None;
                    self.persist_settings();
                } else {
                    self.settings_notice = Some(format!(
                        "{} is already in use; press another combination.",
                        chord.label()
                    ));
                }

                Task::none()
            }
            Message::FileSearchComplete { generation, files } => {
                if generation != self.file_generation {
                    return Task::none();
                }

                self.apply_file_hits(files);
                Task::none()
            }
            Message::UsageResolved { generation, labels } => {
                if generation == self.usage_generation {
                    self.apply_usage_rows(&labels);
                }

                Task::none()
            }
            Message::FolderPicked(picked) => match picked {
                Some(path) => {
                    self.scope.add_include(path);
                    self.scope_changed()
                }
                None => Task::none(),
            },
            Message::IndexTick => {
                self.index_status = self
                    .file_index
                    .as_ref()
                    .map_or_else(IndexStatus::default, IndexHandle::status);

                let refresh = if self.index_status.building {
                    folders::folder_term(&self.query, &self.scope.trigger)
                        .map(str::to_owned)
                        .map_or_else(Task::none, |term| self.search_files(term))
                } else {
                    Task::none()
                };

                Task::batch([refresh, self.start_index_tick()])
            }
            Message::WindowReady(id, hwnd) => {
                self.window_id = Some(id);
                self.hwnd = Some(hwnd);
                util::log(format!("window ready (hwnd={hwnd:#x})"));

                if self.visible {
                    if !platform::window::is_visible(hwnd) {
                        platform::window::show(hwnd);
                    }

                    Task::batch([
                        window::set_mode::<Message>(id, window::Mode::Windowed),
                        window::gain_focus::<Message>(id),
                        focus_input(),
                        ensure_focus_later(),
                    ])
                } else {
                    Task::none()
                }
            }
            Message::Event(window, event) => self.handle_event(window, event),
        }
    }

    fn update_ui(&mut self, message: ui::Message) -> Task<Message> {
        match message {
            ui::Message::QueryChanged(query) => self.change_query(query),
            ui::Message::ClearQuery => self.clear_query(),
            ui::Message::Navigate(delta) => {
                let total = self.selectable_count();

                if total > 0 {
                    let last = total - 1;
                    self.selected = if delta < 0 {
                        self.selected.saturating_sub(delta.unsigned_abs() as usize)
                    } else {
                        self.selected.saturating_add(delta as usize).min(last)
                    };
                }

                Task::none()
            }
            ui::Message::Activate(key) => self.activate(&key),
            ui::Message::ActivateFile(path) => self.open_file_path(&path),
            ui::Message::CopyCalc => self.copy_calc(),
            ui::Message::OpenSettings => self.open_settings(),
            ui::Message::Quit => iced::exit(),
            ui::Message::DragWindow => self
                .window_id
                .map_or_else(Task::none, window::drag::<Message>),
        }
    }

    fn change_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.error = None;

        if self.mode == ui::Mode::Calculator {
            return self.evaluate_calculator();
        }

        self.calc = None;
        self.calc_error = None;

        let term = folders::folder_term(&self.query, &self.scope.trigger).map(str::to_owned);

        if let Some(term) = term {
            self.cancel_file_search();
            self.selected = 0;
            self.search_files(term)
        } else {
            self.cancel_file_search();
            self.recompute();
            self.selected = 0;
            Task::none()
        }
    }

    fn clear_query(&mut self) -> Task<Message> {
        self.query.clear();
        self.error = None;

        if self.mode == ui::Mode::Calculator {
            self.calc = None;
            self.calc_error = self.calculator_failed.clone();
            self.selected = 0;
            return Task::none();
        }

        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
        Task::none()
    }

    /// Creates the Numbat engine on first use. The prelude takes about 100 ms
    /// in release, so leaving calculator mode untouched keeps launcher startup
    /// cheap.
    fn ensure_calculator(&mut self) -> bool {
        if self.calculator.is_some() {
            return true;
        }

        if let Some(error) = &self.calculator_failed {
            self.calc_error = Some(error.clone());
            return false;
        }

        match Calculator::new() {
            Ok(calculator) => {
                self.calculator = Some(calculator);
                true
            }
            Err(error) => {
                util::log(format!("could not start the calculator: {error}"));
                self.calculator_failed = Some(error);
                self.calc_error = self.calculator_failed.clone();
                false
            }
        }
    }

    fn evaluate_calculator(&mut self) -> Task<Message> {
        self.calc = None;
        self.calc_error = self.calculator_failed.clone();
        self.selected = 0;

        if self.query.trim().is_empty() {
            return Task::none();
        }

        if !self.ensure_calculator() {
            return Task::none();
        }

        if let Some(calculator) = self.calculator.as_mut() {
            match calculator.evaluate(&self.query) {
                CalcOutcome::Empty => {}
                CalcOutcome::Result(result) => self.calc = Some(result),
                CalcOutcome::Error(error) => self.calc_error = Some(error),
            }
        }

        Task::none()
    }

    /// Drops file/folder rows and invalidates any in-flight index search.
    fn cancel_file_search(&mut self) {
        self.files.clear();
        self.rows.clear();
        self.file_generation = self.file_generation.wrapping_add(1);
    }

    fn search_files(&mut self, term: String) -> Task<Message> {
        let Some(index) = self.file_index.clone() else {
            return Task::none();
        };
        let generation = self.file_generation;

        Task::perform(
            async move {
                // Short debounce; the in-memory snapshot answers without disk I/O.
                tokio::time::sleep(Duration::from_millis(40)).await;
                index.search(term, 200).await
            },
            move |files| Message::FileSearchComplete { generation, files },
        )
    }

    fn start_index_tick(&self) -> Task<Message> {
        if !self.index_status.building {
            return Task::none();
        }

        Task::future(async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Message::IndexTick
        })
    }

    /// Rebuilds the current file index from scratch.
    fn rebuild_index(&mut self) -> Task<Message> {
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
    fn refresh_usage(&mut self) -> Task<Message> {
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
    fn reset_usage(&mut self) -> Task<Message> {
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
    fn apply_usage_rows(&mut self, labels: &HashMap<String, String>) {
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
            .map(|(_, item_id, launches)| ui::UsageRow {
                label: usage_label(&item_id, labels, &self.apps),
                launches,
            })
            .collect();
    }

    fn top_usage_ids(&self) -> Vec<String> {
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
    fn scope_dirty(&self) -> bool {
        self.scope.fingerprint() != self.index_fingerprint
    }

    /// Persists a scope edit. The running index keeps its old scope until the
    /// next start, so say so instead of pretending the change is live.
    fn scope_changed(&mut self) -> Task<Message> {
        self.persist_scope();
        self.drives = platform::drives::list();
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
    fn apply_trigger_change(&mut self) -> Task<Message> {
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
    fn selected_letters(&self) -> Vec<char> {
        match &self.scope.drives {
            DriveMode::Selected(letters) => letters.clone(),
            _ => self.drives.iter().map(|drive| drive.info.letter).collect(),
        }
    }

    /// Persists settings only in the real app. The root test binary links
    /// pirsa-core without cfg(test), so calling Settings::save directly from a
    /// test would overwrite the installed launcher's settings.
    #[allow(clippy::unused_self)]
    fn persist_settings(&mut self) {
        self.hotkey_label = self
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map_or_else(|| "Unassigned".to_owned(), KeyChord::label);
        self.calc_label = self
            .settings
            .binding(BindingAction::Calculator)
            .map_or_else(|| "Off".to_owned(), KeyChord::label);

        #[cfg(not(test))]
        if let Err(error) = self.settings.save() {
            self.settings_notice = Some(format!("Could not save settings: {error}"));
        }
    }

    /// Same isolation rule for settings.toml.
    #[allow(clippy::unused_self)]
    fn persist_scope(&mut self) {
        #[cfg(not(test))]
        if let Err(error) = self.scope.save() {
            self.settings_notice = Some(format!("Could not save settings: {error}"));
        }
    }

    fn update_settings(&mut self, message: ui::SettingsMessage) -> Task<Message> {
        match message {
            ui::SettingsMessage::FontChanged(font) => {
                self.settings.font = font;
                load_custom_font(font);
                self.persist_settings();
                Task::none()
            }
            ui::SettingsMessage::AppNameFontChanged(font) => {
                self.settings.app_name_font = font;
                load_custom_font(font);
                self.persist_settings();
                Task::none()
            }
            ui::SettingsMessage::CategoryFontChanged(font) => {
                self.settings.category_font = font;
                load_custom_font(font);
                self.persist_settings();
                Task::none()
            }
            ui::SettingsMessage::ThemeChanged(theme) => {
                self.settings.theme = theme;
                self.theme = theme_from_choice(theme);
                self.persist_settings();
                Task::none()
            }
            ui::SettingsMessage::BindingRecordRequested(action) => {
                self.recording = Some(action);
                self.settings_notice = None;
                Task::none()
            }
            ui::SettingsMessage::BindingRecordCancelled => {
                self.recording = None;
                Task::none()
            }
            ui::SettingsMessage::BindingCleared(action) => {
                self.recording = None;
                self.settings.clear_binding(action);
                self.persist_settings();
                self.settings_notice = None;
                Task::none()
            }
            ui::SettingsMessage::Close => self.close_settings(),
            ui::SettingsMessage::ScopePresetChanged(preset) => {
                self.scope.drives = match preset {
                    ui::ScopePreset::Profile => DriveMode::Profile,
                    ui::ScopePreset::Fixed => DriveMode::Fixed,
                    ui::ScopePreset::All => DriveMode::All,
                    ui::ScopePreset::Selected => {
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
            ui::SettingsMessage::DriveToggled(letter, checked) => {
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
            ui::SettingsMessage::AddFolderRequested => {
                Task::perform(platform::pick_folder(), Message::FolderPicked)
            }
            ui::SettingsMessage::IncludeRemoved(path) => {
                self.scope.remove_include(&path);
                self.scope_changed()
            }
            ui::SettingsMessage::ExcludeDraftChanged(draft) => {
                self.exclude_draft = draft;
                Task::none()
            }
            ui::SettingsMessage::ExcludeAdded => {
                if self.scope.add_exclude(&self.exclude_draft) {
                    self.exclude_draft.clear();
                    return self.scope_changed();
                }

                self.exclude_draft.clear();
                Task::none()
            }
            ui::SettingsMessage::ExcludeRemoved(rule) => {
                self.scope.remove_exclude(&rule);
                self.scope_changed()
            }
            ui::SettingsMessage::DepthChanged(depth) => {
                // Only stores the new depth; the rebuild waits for release so a
                // drag does not restart the indexer on every step.
                self.scope.set_depth(depth as usize);
                self.persist_scope();
                Task::none()
            }
            ui::SettingsMessage::ScopeCommitted => self.scope_changed(),
            ui::SettingsMessage::HiddenToggled(hidden) => {
                self.scope.include_hidden = hidden;
                self.scope_changed()
            }
            ui::SettingsMessage::TriggerDraftChanged(draft) => {
                self.trigger_draft = draft;
                Task::none()
            }
            ui::SettingsMessage::TriggerCommitted => {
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
            ui::SettingsMessage::ResetUsageRequested => {
                self.confirm_reset_usage = true;
                Task::none()
            }
            ui::SettingsMessage::ResetUsageConfirmed => self.reset_usage(),
            ui::SettingsMessage::ResetUsageCancelled => {
                self.confirm_reset_usage = false;
                Task::none()
            }
            ui::SettingsMessage::RefreshUsage => self.refresh_usage(),
            ui::SettingsMessage::RebuildIndex => self.rebuild_index(),
            ui::SettingsMessage::DragWindow => self
                .settings_window
                .map_or_else(Task::none, window::drag::<Message>),
            ui::SettingsMessage::CategorySelected(category) => {
                self.settings_category = category;
                Task::none()
            }
        }
    }

    fn close_settings(&mut self) -> Task<Message> {
        self.recording = None;
        self.settings_opening = false;
        self.settings_window
            .take()
            .map_or_else(Task::none, window::close::<Message>)
    }

    fn open_settings(&mut self) -> Task<Message> {
        // A saved font may no longer be installed. Normalize before the
        // pickers are built so they only show working choices.
        if self.settings.use_available_fonts(available_fonts()) {
            self.persist_settings();
            util::log("configured fonts are not installed; using available fonts");
        }

        // Drives can be plugged in after boot, so refresh before showing the
        // scope controls.
        self.drives = platform::drives::list();
        self.confirm_reset_usage = false;

        let task = if let Some(id) = self.settings_window {
            window::gain_focus::<Message>(id)
        } else {
            // The launcher stays visible, so remember the pending open before
            // the new window takes focus and emits an Unfocused event.
            self.settings_opening = true;
            // The window id is recorded when the open task reports back, so a
            // failed open never leaves a dead id behind.
            let (_, open) = window::open(settings_window_settings());
            self.trigger_draft = self.scope.trigger.clone();
            self.settings_notice = self.scope_dirty().then(|| SCOPE_RESTART_NOTICE.to_owned());
            util::log("opening settings window");
            open.map(Message::SettingsOpened)
        };

        let usage = self.refresh_usage();

        // The open task runs first, so the settings window appears right away;
        // usage labels resolve in the background. The launcher is not hidden.
        Task::batch([task, usage])
    }

    // Signature is fixed by `iced::daemon`, which passes the state.
    #[allow(clippy::unused_self)]
    pub fn subscription(&self) -> Subscription<Message> {
        let platform_signals = Subscription::run(|| {
            // Deliver a first message so requests that arrived before the UI
            // was ready are handled, then wait for the next notification.
            stream::once(async { Message::Platform }).chain(stream::unfold(
                pirsa_activation::subscribe(),
                |notifier| async move {
                    notifier.notified().await;
                    Some((Message::Platform, notifier))
                },
            ))
        });

        Subscription::batch([
            platform_signals,
            iced::event::listen_with(|event, _status, window| match event {
                Event::Keyboard(_) | Event::Window(_) => Some(Message::Event(window, event)),
                _ => None,
            }),
        ])
    }

    fn tick(&mut self) -> Task<Message> {
        let requests = pirsa_activation::take_requests();
        self.apply_requests(requests)
    }

    /// Handles every request collected since the last tick.
    ///
    /// Reading the flags clears them, so dropping one here loses it. Visibility
    /// requests are merged (a toggle already decides show or hide), while a
    /// settings request is independent of them.
    fn apply_requests(&mut self, requests: pirsa_activation::Requests) -> Task<Message> {
        if requests.quit {
            return iced::exit();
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

        Task::batch(tasks)
    }

    fn toggle(&mut self) -> Task<Message> {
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

    fn show(&mut self) -> Task<Message> {
        if let Some(hwnd) = self.hwnd {
            platform::window::show(hwnd);
        }

        self.visible = true;
        self.focused = false;
        self.reset_search();

        let mut tasks = Vec::with_capacity(3);

        if let Some(id) = self.window_id {
            tasks.push(window::set_mode::<Message>(id, window::Mode::Windowed));
            tasks.push(window::gain_focus::<Message>(id));
        }

        tasks.push(focus_input());
        tasks.push(ensure_focus_later());
        Task::batch(tasks)
    }

    fn ensure_focus(&mut self) -> Task<Message> {
        // A delayed focus check from `show()` must not steal focus back from
        // a settings window opened right after the launcher.
        if !self.visible || self.settings_window.is_some() || self.settings_opening {
            return Task::none();
        }

        if let Some(hwnd) = self.hwnd {
            let _ = platform::window::focus(hwnd);
        }

        focus_input()
    }

    fn hide(&mut self) -> Task<Message> {
        if let Some(hwnd) = self.hwnd {
            platform::window::hide(hwnd);
        }

        self.visible = false;
        self.focused = false;
        self.reset_search();

        self.window_id.map_or_else(Task::none, |id| {
            window::set_mode::<Message>(id, window::Mode::Hidden)
        })
    }

    /// Launches the app identified by its stable search key.
    ///
    /// The key survives rescans, so a click that races a scan can never launch
    /// whichever app happened to move into the same row.
    fn activate(&mut self, key: &str) -> Task<Message> {
        let Some(app) = self.apps.iter().find(|app| app.search_key() == key) else {
            return Task::none();
        };

        let name = app.name().to_owned();

        match platform::launch(app) {
            Ok(()) => {
                // Remember the launch before hiding so the next visit already
                // shows this app near the top of the list. The index updates
                // the shared map immediately and persists the row in redb.
                if let Some(index) = &self.file_index {
                    index.record_launch(pirsa_rank::ids::app_item_id(key));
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

    fn activate_selected(&mut self) -> Task<Message> {
        if self.mode == ui::Mode::Calculator {
            return self.copy_calc();
        }

        self.activate_row(self.selected)
    }

    /// Launches whatever row sits at `position`: an app, file, or folder.
    fn activate_row(&mut self, position: usize) -> Task<Message> {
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
    fn activate_number(&mut self, number: usize) -> Task<Message> {
        self.activate_row(number.saturating_sub(1))
    }

    fn quick_select_number(key: &str) -> Option<usize> {
        match key {
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => key.parse().ok(),
            "0" => Some(10),
            "-" => Some(11),
            "=" => Some(12),
            _ => None,
        }
    }

    fn open_file_path(&mut self, path: &std::path::Path) -> Task<Message> {
        if let Some(file) = self.files.iter().find(|file| file.path() == path)
            && let Some(index) = &self.file_index
        {
            index.record_launch(file.usage_key().to_owned());
        }

        self.open_path(path)
    }

    fn open_path(&mut self, path: &std::path::Path) -> Task<Message> {
        if let Err(error) = platform::open_path(path) {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );

            self.error = Some(format!("Could not open {name}: {error}"));
            util::log(format!("open failed for {}: {error}", path.display()));

            return Task::none();
        }

        self.hide()
    }

    fn copy_calc(&mut self) -> Task<Message> {
        let Some(calc) = &self.calc else {
            return Task::none();
        };

        let text = calc.copy_text.clone();
        util::log("copied calculation result");

        Task::batch([iced::clipboard::write::<Message>(text), self.hide()])
    }

    /// Starts an asynchronous scan and tags it with a new generation.
    fn begin_scan(&mut self) -> Task<Message> {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;
        self.indexing = true;
        self.rescan_queued = false;

        Task::perform(platform::scan(), move |scan| Message::ScanComplete {
            generation,
            scan,
        })
    }

    fn rescan(&mut self) -> Task<Message> {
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
    fn apply_scan(&mut self, generation: u64, scan: ScanResult) -> Task<Message> {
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
        self.recompute();
        self.selected = 0;

        // Icons of apps that dropped out of the index must not linger, and the
        // batch below only covers the apps that still lack one.
        {
            let current: HashSet<&str> = self.apps.iter().map(AppEntry::search_key).collect();
            self.icons.retain(|key, _| current.contains(key.as_str()));
        }

        util::log(format!("indexed {count} apps"));

        let icons = self.load_icons();

        if self.rescan_queued {
            self.rescan_queued = false;
            return Task::batch([icons, self.begin_scan()]);
        }

        icons
    }

    /// Clears the query and any error, then rebuilds the result list.
    fn reset_search(&mut self) {
        self.mode = ui::Mode::Search;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.error = None;
        self.recompute();
        self.selected = 0;
    }

    /// Loads icons for the apps that do not have one yet.
    fn load_icons(&mut self) -> Task<Message> {
        // Bumped even when nothing is missing so a late batch from a previous
        // scan cannot insert icons for apps that just disappeared.
        self.icon_generation = self.icon_generation.wrapping_add(1);
        let generation = self.icon_generation;

        let missing: Vec<AppEntry> = self
            .apps
            .iter()
            .filter(|app| !self.icons.contains_key(app.search_key()))
            .cloned()
            .collect();

        if missing.is_empty() {
            return Task::none();
        }

        Task::perform(pirsa_icon::extract_icons(missing), move |icons| {
            Message::IconsLoaded { generation, icons }
        })
    }

    fn recompute(&mut self) {
        if self.mode == ui::Mode::Calculator
            || folders::folder_term(&self.query, &self.scope.trigger).is_some()
        {
            // Calculator mode has its own view; file-mode rows come from redb.
            return;
        }

        let usage = self
            .usage
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hits = search::rank_apps(
            &self.apps,
            &self.query,
            &usage,
            &self.frecency,
            self.result_limit(),
        );
        drop(usage);

        self.rows = hits
            .into_iter()
            .filter_map(|hit| {
                self.apps
                    .iter()
                    .position(|app| app.search_key() == hit.key)
                    .map(ResultRow::App)
            })
            .collect();

        let selectable = self.selectable_count();

        if self.selected >= selectable {
            self.selected = selectable.saturating_sub(1);
        }
    }

    /// Builds file and folder rows from the redb snapshot, preserving its
    /// ranking. Both kinds share one list so a folder launch records usage just
    /// like a file launch.
    fn apply_file_hits(&mut self, hits: Vec<FileEntry>) {
        self.files.clear();
        self.rows.clear();

        for (index, hit) in hits.into_iter().enumerate() {
            self.files.push(hit);
            self.rows.push(ResultRow::File(index));
        }

        self.selected = 0;
    }

    /// Number of rows that fit on screen.
    #[allow(clippy::unused_self)]
    pub(crate) fn result_limit(&self) -> usize {
        ui::MAX_RESULTS
    }

    /// Number of visible app or file rows.
    fn selectable_count(&self) -> usize {
        self.rows.len().min(self.result_limit())
    }

    fn handle_event(&mut self, window_id: window::Id, event: Event) -> Task<Message> {
        if self.settings_window == Some(window_id) {
            return match event {
                Event::Window(window::Event::Closed) => {
                    self.settings_window = None;
                    self.settings_opening = false;
                    self.recording = None;
                    util::log("settings window closed");
                    Task::none()
                }
                // Recording captures keys in whatever window has focus, so
                // Settings key presses must reach the same handler as those
                // from the launcher. Otherwise the combination never registers.
                Event::Keyboard(KeyboardEvent::KeyPressed {
                    key,
                    modifiers,
                    repeat,
                    ..
                }) if self.recording.is_some() => self.handle_key(key, modifiers, repeat),
                Event::Keyboard(KeyboardEvent::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                }) => self.close_settings(),
                _ => Task::none(),
            };
        }

        match event {
            Event::Keyboard(KeyboardEvent::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            }) => self.handle_key(key, modifiers, repeat),
            Event::Window(window::Event::Focused) => {
                self.focused = true;

                if self.visible {
                    focus_input()
                } else {
                    Task::none()
                }
            }
            Event::Window(window::Event::Unfocused) => {
                // Settings shares focus with the launcher. Losing focus to it
                // (or while it is opening) must not close the launcher;
                // clicking away with no settings open still hides it.
                if self.visible
                    && self.focused
                    && self.settings_window.is_none()
                    && !self.settings_opening
                {
                    self.hide()
                } else {
                    self.focused = false;
                    Task::none()
                }
            }
            Event::Window(window::Event::CloseRequested) => self.hide(),
            _ => Task::none(),
        }
    }

    fn chord_from_event<S: AsRef<str>>(key: &Key<S>, modifiers: Modifiers) -> Option<KeyChord> {
        let name = match key {
            Key::Character(character) => character.as_ref().to_owned(),
            // Winit reports a modifier key press on its own before the key
            // that follows it. Recording that would yield Alt+Alt or
            // Ctrl+Control instead of the completed combination.
            Key::Named(Named::Alt | Named::Control | Named::Shift | Named::Super) => {
                return None;
            }
            Key::Named(named) => match named {
                Named::Space => "Space".to_owned(),
                Named::Enter => "Enter".to_owned(),
                Named::Escape => "Esc".to_owned(),
                Named::Tab => "Tab".to_owned(),
                Named::Backspace => "Backspace".to_owned(),
                Named::ArrowUp => "Up".to_owned(),
                Named::ArrowDown => "Down".to_owned(),
                Named::ArrowLeft => "Left".to_owned(),
                Named::ArrowRight => "Right".to_owned(),
                Named::Home => "Home".to_owned(),
                Named::End => "End".to_owned(),
                Named::PageUp => "PageUp".to_owned(),
                Named::PageDown => "PageDown".to_owned(),
                Named::Insert => "Insert".to_owned(),
                Named::Delete => "Delete".to_owned(),
                _ => format!("{named:?}"),
            },
            Key::Unidentified => return None,
        };

        Some(KeyChord::new(
            name,
            modifiers.control(),
            modifiers.alt(),
            modifiers.shift(),
            modifiers.logo(),
        ))
    }

    fn binding_matches<S: AsRef<str>>(
        &self,
        action: BindingAction,
        key: &Key<S>,
        modifiers: Modifiers,
    ) -> bool {
        self.settings.binding(action).is_some_and(|bound| {
            Self::chord_from_event(key, modifiers).is_some_and(|chord| chord == *bound)
        })
    }

    fn apply_recorded_binding(&mut self, action: BindingAction, chord: KeyChord) -> Task<Message> {
        self.recording = None;

        if self.settings.binding(action) == Some(&chord)
            || self.settings.binding_conflicts(action, &chord)
        {
            self.settings_notice = Some("That combination is already assigned.".to_owned());
            return Task::none();
        }

        self.settings_notice = None;

        if action.is_global() {
            // Keep the old binding until Windows confirms the new one. If
            // registration fails, the platform restores the previous chord
            // and the stored setting must stay in sync with it.
            self.hotkey_pending = Some(chord.clone());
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
            self.persist_settings();
            Task::none()
        }
    }

    fn enter_calculator(&mut self) {
        self.mode = ui::Mode::Calculator;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.rows.clear();
        self.selected = 0;
        let _ = self.ensure_calculator();
    }

    fn leave_calculator(&mut self) {
        self.mode = ui::Mode::Search;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
    }

    fn toggle_calculator(&mut self) -> Task<Message> {
        if self.mode == ui::Mode::Calculator {
            self.leave_calculator();
        } else {
            self.enter_calculator();
        }

        focus_input()
    }

    /// Handles the global calculator chord: reveal the launcher when hidden,
    /// then enter calculator mode instead of toggling out of it.
    fn open_calculator(&mut self) -> Task<Message> {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };

        self.enter_calculator();

        Task::batch([show, focus_input()])
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers, repeat: bool) -> Task<Message> {
        let key = key.as_ref();

        // Repeats only ever repeat navigation. Handling this first keeps a held
        // Ctrl+, from opening one settings window per repeat.
        if repeat {
            return match key {
                Key::Named(Named::ArrowUp) => self.update(Message::Ui(ui::Message::Navigate(-1))),
                Key::Named(Named::ArrowDown) => self.update(Message::Ui(ui::Message::Navigate(1))),
                _ => Task::none(),
            };
        }

        if let Some(action) = self.recording {
            let plain =
                !modifiers.control() && !modifiers.alt() && !modifiers.shift() && !modifiers.logo();

            if plain && matches!(key, Key::Named(Named::Escape)) {
                self.recording = None;
                return Task::none();
            }

            if plain && matches!(key, Key::Named(Named::Backspace)) {
                // A cleared global binding would stay registered in Windows.
                if action.is_global() {
                    self.recording = None;
                    self.settings_notice = Some(
                        "Global bindings cannot be cleared; record another combination.".to_owned(),
                    );
                    return Task::none();
                }

                return self.update(Message::Settings(ui::SettingsMessage::BindingCleared(
                    action,
                )));
            }

            let Some(chord) = Self::chord_from_event(&key, modifiers) else {
                return Task::none();
            };

            return self.apply_recorded_binding(action, chord);
        }

        if self.binding_matches(BindingAction::Calculator, &key, modifiers) {
            return self.toggle_calculator();
        }

        if self.binding_matches(BindingAction::Settings, &key, modifiers) {
            return self.open_settings();
        }

        if self.binding_matches(BindingAction::Quit, &key, modifiers) {
            return iced::exit();
        }

        if self.binding_matches(BindingAction::Refresh, &key, modifiers) {
            let scan = self.rescan();
            let index = self.rebuild_index();
            return Task::batch([scan, index]);
        }

        // Ctrl+1..9, Ctrl+0, Ctrl+-, and Ctrl+= launch the visible rows.
        if modifiers.control()
            && let Key::Character(character) = &key
            && let Some(number) = Self::quick_select_number(character)
        {
            return self.activate_number(number);
        }

        match key {
            Key::Named(Named::Tab) => self.open_settings(),
            Key::Named(Named::Escape) => self.hide(),
            Key::Named(Named::ArrowUp) => self.update(Message::Ui(ui::Message::Navigate(-1))),
            Key::Named(Named::ArrowDown) => self.update(Message::Ui(ui::Message::Navigate(1))),
            Key::Named(Named::Enter) => self.activate_selected(),
            _ => Task::none(),
        }
    }
}

/// Loads a local font family on demand when it is selected in Settings.
///
/// Startup only loads the families already configured. This keeps the common
/// Segoe UI setup from reading a multi-gigabyte font collection.
fn load_custom_font(choice: FontChoice) {
    if !matches!(choice, FontChoice::Custom { .. }) {
        return;
    }

    let files = platform::local_fonts().files_for_family(choice.name());

    if files.is_empty() {
        return;
    }

    let mut font_system = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    for bytes in files {
        font_system.load_font(std::borrow::Cow::Owned(bytes));
    }
}

/// Installed system fonts plus families loaded from `~/.local/share/fonts`.
///
/// Cached because the settings view asks for the list on every frame.
fn available_fonts() -> &'static [FontChoice] {
    static FONTS: OnceLock<Vec<FontChoice>> = OnceLock::new();

    FONTS.get_or_init(|| {
        let mut fonts = ui::available_fonts().to_vec();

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

fn usage_label(item_id: &str, labels: &HashMap<String, String>, apps: &[AppEntry]) -> String {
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
        item_id.to_owned()
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

mod view;

#[cfg(test)]
mod tests;

fn focus_input() -> Task<Message> {
    operation::focus::<Message>(ui::INPUT_ID)
}

fn ensure_focus_later() -> Task<Message> {
    Task::future(async {
        tokio::time::sleep(Duration::from_millis(140)).await;
        Message::EnsureFocus
    })
}

fn launcher_window_settings(visible: bool) -> window::Settings {
    let platform_specific = window::settings::PlatformSpecific {
        skip_taskbar: true,
        undecorated_shadow: true,
        corner_preference: window::settings::platform::CornerPreference::RoundSmall,
        ..window::settings::PlatformSpecific::default()
    };

    window::Settings {
        size: iced::Size::new(ui::WINDOW_WIDTH, ui::WINDOW_HEIGHT),
        position: window::Position::Centered,
        resizable: false,
        minimizable: false,
        closeable: false,
        decorations: false,
        transparent: false,
        visible,
        icon: app_icon(),
        exit_on_close_request: false,
        platform_specific,
        ..window::Settings::default()
    }
}

fn settings_window_settings() -> window::Settings {
    // Borderless like the launcher: the view draws its own frame and header,
    // and the header is the drag handle.
    let platform_specific = window::settings::PlatformSpecific {
        undecorated_shadow: true,
        corner_preference: window::settings::platform::CornerPreference::RoundSmall,
        ..window::settings::PlatformSpecific::default()
    };

    window::Settings {
        size: iced::Size::new(ui::SETTINGS_WINDOW_WIDTH, ui::SETTINGS_WINDOW_HEIGHT),
        position: window::Position::Centered,
        resizable: false,
        minimizable: false,
        closeable: true,
        decorations: false,
        transparent: false,
        visible: true,
        icon: app_icon(),
        exit_on_close_request: true,
        platform_specific,
        ..window::Settings::default()
    }
}

fn app_icon() -> Option<window::icon::Icon> {
    window::icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok()
}

fn theme_from_choice(choice: ThemeChoice) -> Theme {
    match choice {
        ThemeChoice::Light => Theme::Light,
        ThemeChoice::Dark => Theme::custom(
            "Pirsa Dark",
            iced::theme::Palette {
                background: iced::Color::from_rgb8(0x15, 0x18, 0x20),
                text: iced::Color::from_rgb8(0xf3, 0xf5, 0xf9),
                primary: iced::Color::from_rgb8(0x7a, 0xa2, 0xf7),
                success: iced::Color::from_rgb8(0x73, 0xd8, 0xa3),
                warning: iced::Color::from_rgb8(0xe0, 0xaf, 0x68),
                danger: iced::Color::from_rgb8(0xf0, 0x7a, 0x8c),
            },
        ),
        ThemeChoice::Nord => Theme::Nord,
        ThemeChoice::Dracula => Theme::Dracula,
        ThemeChoice::GruvboxDark => Theme::GruvboxDark,
        ThemeChoice::CatppuccinMocha => Theme::CatppuccinMocha,
        ThemeChoice::TokyoNight => Theme::TokyoNight,
        ThemeChoice::SolarizedLight => Theme::SolarizedLight,
        ThemeChoice::GruvboxLight => Theme::GruvboxLight,
        ThemeChoice::CatppuccinLatte => Theme::CatppuccinLatte,
        ThemeChoice::TokyoNightLight => Theme::TokyoNightLight,
    }
}
