//! Launcher state and UI-independent update logic.

use std::collections::HashMap;
use std::future::Future;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use pirsa_calc::{CalcOutcome, CalcResult, Calculator};
use pirsa_config::search_scope::{DriveDetails, DriveInfo, DriveMode, IndexStatus, SearchScope};
use pirsa_config::settings::{FontChoice, Settings, ThemeChoice};
use pirsa_config::util;
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::folders;
use pirsa_core::results::ResultRow;
use pirsa_core::search;
use pirsa_core::{AppEntry, FileCategory, FileEntry, HotkeyStatus, ScanResult};
use pirsa_index::IndexHandle;
use pirsa_platform as platform;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};

/// Which mode the launcher window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Search,
    Files,
    Calculator,
}

pub use Mode as LauncherMode;

/// The active filter in file-search mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileFilter {
    #[default]
    All,
    Folders,
    Documents,
    Images,
    Code,
}

impl FileFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Folders,
        Self::Documents,
        Self::Images,
        Self::Code,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Folders => "Folders",
            Self::Documents => "Documents",
            Self::Images => "Images",
            Self::Code => "Code",
        }
    }

    fn matches(self, file: &FileEntry) -> bool {
        match self {
            Self::All => true,
            Self::Folders => file.category() == FileCategory::Folder,
            Self::Documents => file.category() == FileCategory::Document,
            Self::Images => file.category() == FileCategory::Image,
            Self::Code => file.category() == FileCategory::Code,
        }
    }
}

/// The categories listed in the settings window's first column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Appearance,
    Keybindings,
    FileSearch,
    Maintenance,
}

impl SettingsCategory {
    pub const ALL: &'static [Self] = &[
        Self::Appearance,
        Self::Keybindings,
        Self::FileSearch,
        Self::Maintenance,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Keybindings => "Keybindings",
            Self::FileSearch => "File search",
            Self::Maintenance => "Maintenance",
        }
    }
}

/// The scope choices offered by the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopePreset {
    Profile,
    Fixed,
    All,
    Selected,
}

impl ScopePreset {
    pub const ALL: &'static [Self] = &[Self::Profile, Self::Fixed, Self::All, Self::Selected];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Profile => "Profile only",
            Self::Fixed => "Fixed drives",
            Self::All => "All drives",
            Self::Selected => "Selected drives",
        }
    }
}

impl std::fmt::Display for ScopePreset {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

/// One row in the Settings → Maintenance most-used list.
#[derive(Debug, Clone)]
pub struct UsageRow {
    pub label: String,
    pub launches: u32,
}

pub const MAX_RESULTS: usize = 24;
const SCOPE_RESTART_NOTICE: &str = "Restart Pirsa to apply file-index scope changes.";
/// Number of rows in the Settings → Maintenance most-used list.
const SETTINGS_USAGE_LIMIT: usize = 10;
/// How many calculations are remembered for the history list.
const CALC_HISTORY_LIMIT: usize = 16;

/// Window handle used by the state machine. The UI adapter maps this to its
/// own native id; the app itself never needs a framework window type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(u64);

static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

impl WindowId {
    #[must_use]
    pub fn next() -> Self {
        Self(NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed))
    }

    #[must_use]
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

impl Modifiers {
    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // four modifier flags, not four independent options
    pub fn new(control: bool, alt: bool, shift: bool, logo: bool) -> Self {
        Self {
            control,
            alt,
            shift,
            logo,
        }
    }

    #[must_use]
    pub fn control(self) -> bool {
        self.control
    }

    #[must_use]
    pub fn alt(self) -> bool {
        self.alt
    }

    #[must_use]
    pub fn shift(self) -> bool {
        self.shift
    }

    #[must_use]
    pub fn logo(self) -> bool {
        self.logo
    }

    #[must_use]
    pub fn is_plain(self) -> bool {
        !self.control && !self.alt && !self.shift && !self.logo
    }
}

/// Framework-independent key event payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppKey {
    Character(String),
    Named(String),
    Unidentified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowEvent {
    Closed,
    Focused,
    Unfocused,
    CloseRequested,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    Window(WindowEvent),
    Keyboard {
        key: AppKey,
        modifiers: Modifiers,
        repeat: bool,
    },
}

/// Actions produced by the GPUI launcher views.
#[derive(Debug, Clone)]
pub enum AppAction {
    QueryChanged(String),
    ClearQuery,
    Navigate(i32),
    Activate(String),
    ActivateFile(PathBuf),
    CopyCalc,
    CopyCalcHistory(usize),
    OpenSettings,
    Quit,
    Hide,
    ActivateSelected,
    OpenCalculator,
    ToggleCalculator,
    ToggleFiles,
    OpenFiles,
    RevealSelected,
    FileFilterChanged(FileFilter),
    Refresh,
    DragWindow,
}

/// Actions produced by the settings UI.
#[derive(Debug, Clone)]
pub enum SettingsAction {
    FontChanged(FontChoice),
    AppNameFontChanged(FontChoice),
    CategoryFontChanged(FontChoice),
    ThemeChanged(ThemeChoice),
    BindingRecordRequested(BindingAction),
    BindingRecorded(KeyChord),
    BindingRecordCancelled,
    BindingCleared(BindingAction),
    Close,
    ScopePresetChanged(ScopePreset),
    DriveToggled(char, bool),
    AddFolderRequested,
    IncludeRemoved(PathBuf),
    ExcludeDraftChanged(String),
    ExcludeAdded,
    ExcludeRemoved(String),
    DepthChanged(u8),
    HiddenToggled(bool),
    TriggerDraftChanged(String),
    TriggerCommitted,
    ScopeCommitted,
    ResetUsageRequested,
    ResetUsageConfirmed,
    ResetUsageCancelled,
    RefreshUsage,
    RebuildIndex,
    DragWindow,
    CategorySelected(SettingsCategory),
}

/// A side effect the UI layer performs.
///
/// The state machine only describes what should happen; the GPUI shell
/// executes the effects.
#[allow(missing_debug_implementations)]
pub enum Effect {
    Exit,
    Clipboard(String),
    OpenLauncherWindow { id: WindowId, visible: bool },
    OpenSettingsWindow { id: WindowId },
    CloseWindow(WindowId),
    DragWindow(WindowId),
    FocusWindow(WindowId),
    SetWindowMode(WindowId, bool),
    FocusInput,
    EnsureFocusLater,
    LoadFont(FontChoice),
    Perform(Pin<Box<dyn Future<Output = Message> + Send + 'static>>),
}

/// Framework-independent task/effect builder.
///
/// The message parameter is only kept so existing call sites stay readable;
/// effects always produce the app's `Message`.
#[allow(missing_debug_implementations)]
pub struct Task<M = Message> {
    effects: Vec<Effect>,
    marker: PhantomData<M>,
}

impl<M> Task<M> {
    #[must_use]
    pub fn none() -> Self {
        Self {
            effects: Vec::new(),
            marker: PhantomData,
        }
    }

    #[must_use]
    pub fn batch(tasks: impl IntoIterator<Item = Self>) -> Self {
        Self {
            effects: tasks.into_iter().flat_map(|task| task.effects).collect(),
            marker: PhantomData,
        }
    }

    #[must_use]
    pub fn perform<F, O, Mapper>(future: F, mapper: Mapper) -> Self
    where
        F: Future<Output = O> + Send + 'static,
        O: Send + 'static,
        Mapper: FnOnce(O) -> Message + Send + 'static,
    {
        Self::future(async move { mapper(future.await) })
    }

    #[must_use]
    pub fn future<F>(future: F) -> Self
    where
        F: Future<Output = Message> + Send + 'static,
    {
        Self::from(Effect::Perform(Box::pin(future)))
    }

    #[must_use]
    pub fn into_effects(self) -> Vec<Effect> {
        self.effects
    }
}

impl<M> From<Effect> for Task<M> {
    fn from(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            marker: PhantomData,
        }
    }
}

/// The application's complete state.
#[allow(missing_debug_implementations)]
pub struct Launcher {
    pub apps: Vec<AppEntry>,
    /// Rows for the active query: apps, or files and folders from the index.
    pub rows: Vec<ResultRow>,
    /// Which mode the launcher is showing.
    pub mode: Mode,
    /// Optional calculator result in calculator mode.
    pub calc: Option<CalcResult>,
    /// Error from the calculator engine.
    pub calc_error: Option<String>,
    /// Numbat calculator, created lazily on the first calculator entry.
    pub calculator: Option<Calculator>,
    /// Store a calculator startup failure instead of retrying every keystroke.
    pub calculator_failed: Option<String>,
    /// Completed calculations, newest first, shown under the live result.
    pub calculator_history: Vec<CalcResult>,
    /// Shared launch history for apps and files. The index persists it in redb.
    pub usage: Arc<RwLock<HashMap<String, UsageStats>>>,
    /// Frecency tunables for app and file ranking.
    pub frecency: FrecencyConfig,
    /// File and folder entries from the index, indexed by [`ResultRow::File`].
    pub files: Vec<FileEntry>,
    /// Active filter in file-search mode.
    pub file_filter: FileFilter,
    /// Durable redb file index, if it started.
    pub file_index: Option<IndexHandle>,
    /// Scope fingerprint the running index was built with.
    pub index_fingerprint: u64,
    /// File-search trigger, roots, exclusions, and index settings.
    pub scope: SearchScope,
    pub drives: Vec<DriveDetails>,
    pub trigger_draft: String,
    pub exclude_draft: String,
    pub index_status: IndexStatus,
    pub settings: Settings,
    pub theme: ThemeChoice,
    pub query: String,
    pub selected: usize,
    pub visible: bool,
    pub focused: bool,
    pub window_id: Option<WindowId>,
    pub settings_window: Option<WindowId>,
    /// Set as soon as an open is requested, before the window id arrives.
    /// Keeps the launcher visible while the settings window takes focus.
    pub settings_opening: bool,
    pub hwnd: Option<isize>,
    pub hotkey: HotkeyStatus,
    /// Hotkey change currently round-tripping through the platform thread.
    pub hotkey_pending: Option<KeyChord>,
    /// Command currently capturing a recorded key sequence.
    pub recording: Option<BindingAction>,
    /// Feedback shown inside the settings window, such as a rejected hotkey.
    pub settings_notice: Option<String>,
    /// Category shown in the settings window's right column.
    pub settings_category: SettingsCategory,
    /// Most-used apps and files shown in Settings → Maintenance.
    pub usage_rows: Vec<UsageRow>,
    /// Whether the maintenance pane is asking for reset confirmation.
    pub confirm_reset_usage: bool,
    /// Generation for asynchronous usage-label resolution.
    pub usage_generation: u64,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub indexing: bool,
    /// Set when F5 arrives while a scan is running; runs once the scan lands.
    pub rescan_queued: bool,
    /// Monotonic token for the newest file-index search; older results are discarded.
    pub file_generation: u64,
    /// Monotonic token for the newest scan; older results are discarded.
    pub scan_generation: u64,
}

#[derive(Debug, Clone)]
pub enum Message {
    Ui(AppAction),
    Settings(SettingsAction),
    SettingsOpened(WindowId),
    Platform,
    EnsureFocus,
    WindowReady(WindowId, isize),
    ScanComplete {
        generation: u64,
        scan: ScanResult,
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
    /// Result of launching an app off the UI thread.
    LaunchComplete {
        key: String,
        name: String,
        result: Result<(), String>,
    },
    /// Result of opening a file or folder off the UI thread.
    OpenPathComplete {
        path: PathBuf,
        result: Result<(), String>,
    },
    /// Periodic refresh while the file index is building.
    IndexTick,
    /// Indexed display paths for the usage list.
    UsageResolved {
        generation: u64,
        labels: HashMap<String, String>,
    },
    Event(WindowId, AppEvent),
}

impl Launcher {
    /// Builds a lightweight launcher for UI tests and previews: no file index,
    /// no background work, and no persisted state.
    #[must_use]
    pub fn empty(settings: Settings) -> Self {
        let scope = SearchScope::default();
        let frecency = FrecencyConfig::from_scope(&scope);
        let trigger_draft = scope.trigger.clone();

        Self {
            apps: Vec::new(),
            rows: Vec::new(),
            mode: Mode::Search,
            calc: None,
            calc_error: None,
            calculator: None,
            calculator_failed: None,
            calculator_history: Vec::new(),
            usage: Arc::new(RwLock::new(HashMap::new())),
            frecency,
            files: Vec::new(),
            file_filter: FileFilter::All,
            file_index: None,
            index_fingerprint: scope.fingerprint(),
            scope,
            drives: Vec::new(),
            trigger_draft,
            exclude_draft: String::new(),
            index_status: IndexStatus::default(),
            theme: settings.theme,
            settings,
            query: String::new(),
            selected: 0,
            visible: true,
            focused: false,
            window_id: None,
            settings_window: None,
            settings_opening: false,
            hwnd: None,
            hotkey: HotkeyStatus::Ready,
            hotkey_pending: None,
            recording: None,
            settings_notice: None,
            settings_category: SettingsCategory::default(),
            usage_rows: Vec::new(),
            confirm_reset_usage: false,
            usage_generation: 0,
            error: None,
            warning: None,
            indexing: false,
            rescan_queued: false,
            file_generation: 0,
            scan_generation: 0,
        }
    }

    pub fn boot(settings: Settings) -> (Self, Task<Message>) {
        let theme = settings.theme;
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
            mode: Mode::Search,
            calc: None,
            calc_error: None,
            calculator: None,
            calculator_failed: None,
            calculator_history: Vec::new(),
            usage,
            frecency,
            files: Vec::new(),
            file_filter: FileFilter::All,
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
            hotkey_pending: None,
            recording: None,
            settings_notice: None,
            settings_category: SettingsCategory::default(),
            usage_rows: Vec::new(),
            confirm_reset_usage: false,
            usage_generation: 0,
            error: None,
            warning: None,
            indexing: true,
            rescan_queued: false,
            file_generation: 0,
            scan_generation: 0,
        };

        let window_id = WindowId::next();
        launcher.window_id = Some(window_id);
        let open = Task::from(Effect::OpenLauncherWindow {
            id: window_id,
            visible: launcher.visible,
        });

        // Do not block window creation on the Start Menu scan. The window
        // appears immediately while the shell worker indexes in the background.
        let scan = launcher.begin_scan();
        let ticks = launcher.start_index_tick();
        let task = Task::batch([open, scan, ticks]);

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
            Message::LaunchComplete { key, name, result } => match result {
                Ok(()) => {
                    // Remember the launch before hiding so the next visit
                    // already shows this app near the top of the list.
                    if let Some(index) = &self.file_index {
                        index.record_launch(pirsa_rank::ids::app_item_id(&key));
                    }
                    self.hide()
                }
                Err(error) => {
                    self.error = Some(format!("Could not launch {name}: {error}"));
                    util::log(format!("launch failed for {name}: {error}"));
                    Task::none()
                }
            },
            Message::OpenPathComplete { path, result } => match result {
                Ok(()) => self.hide(),
                Err(error) => {
                    let name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );

                    self.error = Some(format!("Could not open {name}: {error}"));
                    util::log(format!("open failed for {}: {error}", path.display()));

                    Task::none()
                }
            },
            Message::IndexTick => {
                self.index_status = self
                    .file_index
                    .as_ref()
                    .map_or_else(IndexStatus::default, IndexHandle::status);

                let refresh = if self.mode == Mode::Files {
                    let term = self.query.trim().to_owned();

                    if term.is_empty() {
                        Task::none()
                    } else {
                        self.search_files(term)
                    }
                } else if self.index_status.building {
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
                        Task::from(Effect::SetWindowMode(id, true)),
                        Task::from(Effect::FocusWindow(id)),
                        Task::from(Effect::FocusInput),
                        Task::from(Effect::EnsureFocusLater),
                    ])
                } else {
                    Task::none()
                }
            }
            Message::Event(window, event) => self.handle_event(window, event),
        }
    }

    fn update_ui(&mut self, message: AppAction) -> Task<Message> {
        match message {
            AppAction::QueryChanged(query) => self.change_query(query),
            AppAction::ClearQuery => self.clear_query(),
            AppAction::Navigate(delta) => {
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
            AppAction::Activate(key) => self.activate(&key),
            AppAction::ActivateFile(path) => self.open_file_path(&path),
            AppAction::CopyCalc => self.copy_calc(),
            AppAction::CopyCalcHistory(index) => self.copy_calc_history(index),
            AppAction::OpenSettings => self.open_settings(),
            AppAction::Quit => Task::from(Effect::Exit),
            AppAction::Hide => self.hide(),
            AppAction::ActivateSelected => self.activate_selected(),
            AppAction::OpenCalculator => self.open_calculator(),
            AppAction::ToggleCalculator => self.toggle_calculator(),
            AppAction::ToggleFiles => self.toggle_files(),
            AppAction::OpenFiles => self.open_files(),
            AppAction::RevealSelected => self.reveal_selected(),
            AppAction::FileFilterChanged(filter) => {
                self.file_filter = filter;
                self.refilter_files();
                self.selected = 0;
                Task::none()
            }
            AppAction::Refresh => {
                let scan = self.rescan();
                let index = self.rebuild_index();
                Task::batch([scan, index])
            }
            AppAction::DragWindow => self
                .window_id
                .map_or_else(Task::none, |id| Task::from(Effect::DragWindow(id))),
        }
    }

    fn change_query(&mut self, query: String) -> Task<Message> {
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

    fn clear_query(&mut self) -> Task<Message> {
        self.query.clear();
        self.error = None;

        if self.mode == Mode::Calculator {
            self.calc = None;
            self.calc_error = self.calculator_failed.clone();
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
            .map(|(_, item_id, launches)| UsageRow {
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

    fn update_settings(&mut self, message: SettingsAction) -> Task<Message> {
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
            SettingsAction::DragWindow => self
                .settings_window
                .map_or_else(Task::none, |id| Task::from(Effect::DragWindow(id))),
            SettingsAction::CategorySelected(category) => {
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
            .map_or_else(Task::none, |id| Task::from(Effect::CloseWindow(id)))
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
            return Task::from(Effect::Exit);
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
            tasks.push(Task::from(Effect::SetWindowMode(id, true)));
            tasks.push(Task::from(Effect::FocusWindow(id)));
        }

        tasks.push(Task::from(Effect::FocusInput));
        tasks.push(Task::from(Effect::EnsureFocusLater));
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

        Task::from(Effect::FocusInput)
    }

    fn hide(&mut self) -> Task<Message> {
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

    /// Launches the app identified by its stable search key.
    ///
    /// The key survives rescans, so a click that races a scan can never launch
    /// whichever app happened to move into the same row.
    fn activate(&mut self, key: &str) -> Task<Message> {
        let Some(app) = self.apps.iter().find(|app| app.search_key() == key) else {
            return Task::none();
        };

        // Launch off the UI thread. ShellExecuteW runs a nested Windows message
        // loop; calling it inside a GPUI event handler lets GPUI's own tasks
        // (such as the input cursor blink) re-borrow the App and panic.
        let app = app.clone();
        let key = key.to_owned();
        let name = app.name().to_owned();

        Task::perform(async move { platform::launch(&app) }, move |result| {
            Message::LaunchComplete { key, name, result }
        })
    }

    fn activate_selected(&mut self) -> Task<Message> {
        if self.mode == Mode::Calculator {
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

        Self::open_path(path)
    }

    fn open_path(path: &std::path::Path) -> Task<Message> {
        // ShellExecuteW runs a nested Windows message loop, so run it off the
        // UI thread just like app launches.
        let path = path.to_path_buf();
        let open = path.clone();

        Task::perform(async move { platform::open_path(&open) }, move |result| {
            Message::OpenPathComplete { path, result }
        })
    }

    fn copy_calc(&mut self) -> Task<Message> {
        let Some(calc) = &self.calc else {
            return Task::none();
        };

        let text = calc.copy_text.clone();
        self.remember_calc();
        util::log("copied calculation result");

        Task::batch([Task::from(Effect::Clipboard(text)), self.hide()])
    }

    /// Copies a result selected from the calculator history.
    fn copy_calc_history(&mut self, index: usize) -> Task<Message> {
        let Some(calc) = self.calculator_history.get(index) else {
            return Task::none();
        };

        let text = calc.copy_text.clone();
        util::log("copied calculation from history");

        Task::batch([Task::from(Effect::Clipboard(text)), self.hide()])
    }

    /// Moves the live result into the history list. Called when a calculation
    /// is copied or when calculator mode closes, so typing partial expressions
    /// never fills the list with noise.
    fn remember_calc(&mut self) {
        let Some(calc) = self.calc.as_ref() else {
            return;
        };

        if self
            .calculator_history
            .first()
            .is_some_and(|last| last.expression == calc.expression && last.primary == calc.primary)
        {
            return;
        }

        self.calculator_history.insert(0, calc.clone());
        self.calculator_history.truncate(CALC_HISTORY_LIMIT);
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
    fn reset_search(&mut self) {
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

    fn recompute(&mut self) {
        if self.mode != Mode::Search
            || folders::folder_term(&self.query, &self.scope.trigger).is_some()
        {
            // Calculator and file modes have their own rows.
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
        self.files = hits;
        self.refilter_files();
    }

    /// Rebuilds the visible rows from `files` using the active filter.
    fn refilter_files(&mut self) {
        self.rows.clear();

        for (index, file) in self.files.iter().enumerate() {
            if self.file_filter.matches(file) {
                self.rows.push(ResultRow::File(index));
            }
        }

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
    fn selectable_count(&self) -> usize {
        self.rows.len().min(self.result_limit())
    }

    fn handle_event(&mut self, window_id: WindowId, event: AppEvent) -> Task<Message> {
        if self.settings_window == Some(window_id) {
            return match event {
                AppEvent::Window(WindowEvent::Closed) => {
                    self.settings_window = None;
                    self.settings_opening = false;
                    self.recording = None;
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
                } if self.recording.is_some() => self.handle_key(key, modifiers, repeat),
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
                    && self.settings_window.is_none()
                    && !self.settings_opening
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

    fn chord_from_event(key: &AppKey, modifiers: Modifiers) -> Option<KeyChord> {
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

        Some(KeyChord::new(
            name,
            modifiers.control(),
            modifiers.alt(),
            modifiers.shift(),
            modifiers.logo(),
        ))
    }

    fn binding_matches(&self, action: BindingAction, key: &AppKey, modifiers: Modifiers) -> bool {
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
        self.mode = Mode::Calculator;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.rows.clear();
        self.selected = 0;
        let _ = self.ensure_calculator();
    }

    fn leave_calculator(&mut self) {
        self.remember_calc();
        self.mode = Mode::Search;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
    }

    fn toggle_calculator(&mut self) -> Task<Message> {
        if self.mode == Mode::Calculator {
            self.leave_calculator();
        } else {
            self.enter_calculator();
        }

        Task::from(Effect::FocusInput)
    }

    fn enter_files(&mut self) -> Task<Message> {
        self.remember_calc();
        self.mode = Mode::Files;
        self.file_filter = FileFilter::All;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.selected = 0;
        Task::from(Effect::FocusInput)
    }

    fn leave_files(&mut self) -> Task<Message> {
        self.mode = Mode::Search;
        self.file_filter = FileFilter::All;
        self.query.clear();
        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
        Task::from(Effect::FocusInput)
    }

    fn toggle_files(&mut self) -> Task<Message> {
        if self.mode == Mode::Files {
            self.leave_files()
        } else {
            self.enter_files()
        }
    }

    /// Global file-search chord: show the launcher in Files mode. When it is
    /// already visible, Alt+L toggles back out of Files instead.
    fn open_files(&mut self) -> Task<Message> {
        if self.visible {
            return self.toggle_files();
        }

        let show = self.show();
        self.enter_files();
        Task::batch([show, Task::from(Effect::FocusInput)])
    }

    /// Opens Explorer with the selected file or folder selected.
    fn reveal_selected(&mut self) -> Task<Message> {
        let Some(ResultRow::File(index)) = self.rows.get(self.selected) else {
            return Task::none();
        };
        let Some(file) = self.files.get(*index) else {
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
    /// Handles the global calculator chord: reveal the launcher when hidden,
    /// then enter calculator mode instead of toggling out of it.
    fn open_calculator(&mut self) -> Task<Message> {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };

        self.enter_calculator();

        Task::batch([show, Task::from(Effect::FocusInput)])
    }

    fn handle_key(&mut self, key: AppKey, modifiers: Modifiers, repeat: bool) -> Task<Message> {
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

        if let Some(action) = self.recording {
            if modifiers.is_plain() && matches!(&key, AppKey::Named(name) if name == "Escape") {
                self.recording = None;
                return Task::none();
            }

            if modifiers.is_plain() && matches!(&key, AppKey::Named(name) if name == "Backspace") {
                // A cleared global binding would stay registered in Windows.
                if action.is_global() {
                    self.recording = None;
                    self.settings_notice = Some(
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
            return self.toggle_files();
        }

        if self.binding_matches(BindingAction::Settings, &key, modifiers) {
            return self.open_settings();
        }

        if self.binding_matches(BindingAction::Quit, &key, modifiers) {
            return Task::from(Effect::Exit);
        }

        if self.binding_matches(BindingAction::Refresh, &key, modifiers) {
            let scan = self.rescan();
            let index = self.rebuild_index();
            return Task::batch([scan, index]);
        }

        if self.mode == Mode::Files
            && modifiers.control()
            && matches!(&key, AppKey::Named(name) if name == "Enter")
        {
            return self.reveal_selected();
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

#[cfg(test)]
mod tests;
