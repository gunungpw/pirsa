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
use pirsa_config::search_scope::{DriveDetails, DriveMode, IndexStatus, SearchScope};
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
    ToggleLauncher,
    ShowLauncher,
    OpenCalculator,
    ToggleCalculator,
    ToggleFiles,
    OpenFiles,
    RevealSelected,
    FileFilterChanged(FileFilter),
    Refresh,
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
    /// Drive labels and free space loaded off the UI thread.
    DrivesLoaded(Vec<DriveDetails>),
    /// Result of the native folder picker.
    FolderPicked(Option<PathBuf>),
    /// Result of launching an app off the UI thread.
    LaunchComplete {
        key: String,
        name: String,
        result: Result<(), platform::PlatformError>,
    },
    /// Result of opening a file or folder off the UI thread.
    OpenPathComplete {
        path: PathBuf,
        result: Result<(), platform::PlatformError>,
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
        // Only the drive mask and type are needed to expand roots; volume
        // labels and free space are loaded off the UI thread below.
        let drive_infos = platform::drives::infos();
        let profile =
            std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from);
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
            drives: Vec::new(),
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
        let task = Task::batch([open, scan, ticks, Self::refresh_drives()]);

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
            Message::DrivesLoaded(drives) => {
                self.drives = drives;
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
                let previous = self.index_status;
                self.index_status = self
                    .file_index
                    .as_ref()
                    .map_or_else(IndexStatus::default, IndexHandle::status);

                // Only re-run the search when the build finished (or the entry
                // count changed while idle); re-searching on every 400 ms tick
                // while the index grows is wasted work.
                let building = self.index_status.building;
                let entries_changed = previous.entries != self.index_status.entries;
                let should_refresh = (entries_changed || previous.building) && !building;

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
                    folders::folder_term(&self.query, &self.scope.trigger)
                        .map(str::to_owned)
                        .map_or_else(Task::none, |term| self.search_files(term))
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
            AppAction::ToggleLauncher => self.toggle(),
            AppAction::ShowLauncher => self.show(),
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

mod calculator;
mod files;
mod keys;
mod results;
mod settings;
#[cfg(test)]
mod tests;
mod window;
