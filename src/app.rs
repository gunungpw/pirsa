//! Launcher state and UI-independent update logic.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use pirsa_calc::{CalcOutcome, CalcResult, Calculator};
use pirsa_config::search_scope::{IndexStatus, SearchScope};
use pirsa_config::settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
use pirsa_config::util;
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::results::ResultRow;
use pirsa_core::search;
use pirsa_core::{AppEntry, FileCategory, FileEntry, HotkeyStatus, ScanResult};
use pirsa_index::IndexHandle;
use pirsa_platform as platform;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;

/// Which mode the launcher window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Search,
    Files,
    Calculator,
    Clipboard,
}

pub use Mode as LauncherMode;

pub(crate) use settings::top_usage_rows;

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

    /// The next filter in the cycle order, wrapping at the end.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Folders,
            Self::Folders => Self::Documents,
            Self::Documents => Self::Images,
            Self::Images => Self::Code,
            Self::Code => Self::All,
        }
    }

    /// The previous filter in the cycle order, wrapping at the start.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::All => Self::Code,
            Self::Folders => Self::All,
            Self::Documents => Self::Folders,
            Self::Images => Self::Documents,
            Self::Code => Self::Images,
        }
    }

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

/// One row in the Settings → Maintenance most-used list.
#[derive(Debug, Clone)]
pub struct UsageRow {
    pub label: String,
    pub launches: u32,
}

/// One clipboard history entry: the copied text and when it was copied
/// (seconds since the Unix epoch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub text: String,
    pub copied_at: i64,
    /// Lowercased text, computed once at capture so refiltering per
    /// keystroke never re-lowercases (up to 256 KiB) every entry.
    /// Not persisted: the history file stores only text/copied_at and
    /// this is recomputed on load.
    lowercase: String,
    /// Whitespace-collapsed text for row rendering, also computed once
    /// at capture instead of per row per frame. Not persisted.
    preview: String,
}

impl ClipboardEntry {
    #[must_use]
    pub fn new(text: String, copied_at: i64) -> Self {
        let lowercase = text.to_lowercase();
        let preview = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Self {
            text,
            copied_at,
            lowercase,
            preview,
        }
    }

    #[must_use]
    pub fn preview(&self) -> &str {
        &self.preview
    }

    /// Whether `needle` (already lowercased by the caller) occurs in the
    /// entry text, without allocating.
    #[must_use]
    pub fn contains_lowercase(&self, needle: &str) -> bool {
        self.lowercase.contains(needle)
    }
}

/// How many clipboard entries are kept.
pub const CLIPBOARD_LIMIT: usize = 50;
/// Clipboard texts larger than this are not captured, to bound the history
/// file and keep rows readable.
pub const CLIPBOARD_MAX_TEXT_BYTES: usize = 256 * 1024;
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
}

/// Keyboard modifiers for one key event. Four flags mirror
/// `KeyChord`'s fields one-to-one, so the excessive-bools allow is
/// deliberate.
#[allow(clippy::struct_excessive_bools)]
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
    OpenClipboard,
    ToggleClipboard,
    CopyClipboardEntry(usize),
    DeleteClipboardSelected,
    RevealSelected,
    FileFilterChanged(FileFilter),
    NextFileFilter,
    PrevFileFilter,
    Refresh,
}

/// Actions produced by the settings UI.
#[derive(Debug, Clone)]
pub enum SettingsAction {
    FontChanged(FontChoice),
    AppNameFontChanged(FontChoice),
    CategoryFontChanged(FontChoice),
    ThemeChanged(ThemeChoice),
    CornerRadiusChanged(CornerRadius),
    BindingRecordRequested(BindingAction),
    BindingRecorded(KeyChord),
    BindingRecordCancelled,
    BindingCleared(BindingAction),
    BindingReset(BindingAction),
    Close,

    AddFolderRequested,
    IncludeRemoved(PathBuf),
    ExcludeDraftChanged(String),
    ExcludeAdded,
    ExcludeRemoved(String),
    DepthChanged(usize),
    DotFilesToggled(bool),
    DotNameDraftChanged(String),
    DotNameAdded,
    DotNameRemoved(String),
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

/// Framework-independent task/effect builder. Effects always produce the
/// app's `Message`, so no message parameter is carried.
#[allow(missing_debug_implementations)]
pub struct Task {
    effects: Vec<Effect>,
}

impl Task {
    #[must_use]
    pub fn none() -> Self {
        Self {
            effects: Vec::new(),
        }
    }

    #[must_use]
    pub fn batch(tasks: impl IntoIterator<Item = Self>) -> Self {
        Self {
            effects: tasks.into_iter().flat_map(|task| task.effects).collect(),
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

impl From<Effect> for Task {
    fn from(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
        }
    }
}

/// Settings-window UI state: window/category bookkeeping, keybinding
/// recording, drafts, and the Maintenance usage list.
#[derive(Debug, Default)]
pub struct SettingsUiState {
    /// Native settings window id, once opened.
    window: Option<WindowId>,
    /// Set as soon as an open is requested, before the window id arrives.
    /// Keeps the launcher visible while the settings window takes focus.
    opening: bool,
    /// Category shown in the settings window's right column.
    category: SettingsCategory,
    /// Most-used apps and files shown in Settings → Maintenance.
    usage_rows: Vec<UsageRow>,
    /// Whether the maintenance pane is asking for reset confirmation.
    confirm_reset: bool,
    /// Generation for asynchronous usage-label resolution.
    usage_generation: u64,
    /// Command currently capturing a recorded key sequence.
    recording: Option<BindingAction>,
    /// Hotkey change currently round-tripping through the platform thread.
    hotkey_pending: Option<KeyChord>,
    /// Feedback shown inside the settings window, such as a rejected hotkey.
    notice: Option<String>,
    /// In-progress excluded-name draft in File search settings.
    exclude_draft: String,
    /// In-progress dot/tool-artifact draft in File search settings.
    dot_name_draft: String,
}

/// How often the UI polls the index worker while a build is running.
const INDEX_TICK_INTERVAL: Duration = Duration::from_millis(400);
/// Bounded wait for the index worker to flush and exit during graceful quit.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// Consecutive ticks with an unchanged `Building` status before the build is
/// treated as stalled. A scan updates the entry count every 4,096 entries, so
/// 150 ticks (60 seconds) without any status change means the worker is stuck
/// rather than merely busy.
const INDEX_TICK_STALL_LIMIT: u32 = 150;

/// File-search state: indexed entries and filter, the durable index
/// handle and status, and the search generation/cancellation tokens.
#[derive(Debug)]
pub struct FileSearchState {
    /// File and folder entries from the index, indexed by [`ResultRow::File`].
    entries: Vec<FileEntry>,
    /// Active filter in file-search mode.
    filter: FileFilter,
    /// Durable file index, if it started.
    index: Option<IndexHandle>,
    /// Scope fingerprint the running index was built with.
    fingerprint: u64,
    /// Index build/ready status.
    status: IndexStatus,
    /// Set when F5 arrives while a scan is running; runs once the scan lands.
    rescan_queued: bool,
    /// Monotonic token for the newest file-index search; older results are
    /// discarded.
    generation: u64,
    /// Cancellation token for the newest debounced/in-flight file search.
    cancel: Arc<AtomicBool>,
    /// Generation of the newest armed index-status tick. Replies from a
    /// superseded tick are ignored.
    tick_generation: u64,
    /// Whether one index-status tick task is currently armed. Keeping this
    /// single-flight prevents rebuilds/scope edits and tick completions from
    /// multiplying 400 ms tick chains.
    tick_pending: bool,
    /// Consecutive ticks that observed no change while the index stayed
    /// `Building`. Reaching `INDEX_TICK_STALL_LIMIT` marks the build failed
    /// and stops ticking.
    tick_stalled: u32,
}

impl Default for FileSearchState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            filter: FileFilter::All,
            index: None,
            fingerprint: 0,
            status: IndexStatus::default(),
            rescan_queued: false,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            tick_generation: 0,
            tick_pending: false,
            tick_stalled: 0,
        }
    }
}

/// Clipboard-history state.
#[derive(Debug, Default)]
pub struct ClipboardState {
    /// Captured clipboard texts, newest first, indexed by
    /// [`ResultRow::Clipboard`]. Persisted beside the index data.
    entries: Vec<ClipboardEntry>,
    /// Last text Pirsa itself put on the clipboard, so capturing it back is
    /// a no-op instead of a duplicate history entry. A later external copy
    /// of the same text is recognized by its new sequence number.
    own_write: Option<String>,
    /// Clipboard sequence number recorded right after Pirsa's own write.
    own_write_sequence: Option<u32>,
}

/// Calculator-mode state: the Fend engine, the live result and error for
/// the current expression, and completed calculations (newest first).
#[derive(Default)]
#[allow(missing_debug_implementations)]
pub struct CalculatorState {
    /// Fend calculator, created lazily on the first calculator entry.
    engine: Option<Calculator>,
    /// Optional calculator result in calculator mode.
    result: Option<CalcResult>,
    /// Error from the calculator engine.
    error: Option<String>,
    /// Completed calculations, newest first, shown under the live result.
    history: Vec<CalcResult>,
    /// History entry selected with Up/Down; None is the live result.
    history_selected: Option<usize>,
}

/// Bookkeeping for one asynchronously persisted resource (settings file
/// or clipboard history). Writes run off the UI thread, one at a time:
/// a change requested while a write is in flight marks the state dirty
/// instead of starting a competing write, and the completion handler
/// starts one follow-up write with the latest snapshot. Rapid changes
/// therefore coalesce into at most one extra write rather than a
/// write-per-change (and never overwrite each other out of order).
#[derive(Debug, Default)]
pub struct PersistState {
    generation: u64,
    in_flight: Option<u64>,
    dirty: bool,
}

impl PersistState {
    /// Registers a change. Returns the generation to write when the
    /// caller should start a write now, or `None` when a write is
    /// already in flight (completion will schedule the follow-up).
    fn request(&mut self) -> Option<u64> {
        self.generation += 1;
        if self.in_flight.is_some() {
            self.dirty = true;
            None
        } else {
            self.in_flight = Some(self.generation);
            Some(self.generation)
        }
    }

    /// Handles completion of the write for `generation`. Returns the
    /// generation to write next when changes accumulated meanwhile.
    fn complete(&mut self, generation: u64) -> Option<u64> {
        if self.in_flight == Some(generation) {
            self.in_flight = None;
        }
        if self.dirty && generation != self.generation {
            self.dirty = false;
            self.in_flight = Some(self.generation);
            Some(self.generation)
        } else {
            self.dirty = false;
            None
        }
    }

    /// True when no write is in flight and no change is waiting for a
    /// follow-up write.
    fn is_idle(&self) -> bool {
        self.in_flight.is_none() && !self.dirty
    }
}

/// Where a graceful quit is in its drain-then-exit sequence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum QuitState {
    #[default]
    Running,
    /// Quit was requested; waiting for the index worker to flush and stop.
    DrainingIndex,
    /// The index worker stopped; waiting for in-flight settings/clipboard
    /// writes to finish.
    DrainingWrites,
    /// `Effect::Exit` was emitted; further quit requests are no-ops.
    Exiting,
}

/// The application's complete state.
#[allow(missing_debug_implementations)]
pub struct Launcher {
    apps: Vec<AppEntry>,
    /// Rows for the active query: apps, or files and folders from the index.
    rows: Vec<ResultRow>,
    /// Which mode the launcher is showing.
    mode: Mode,
    /// Calculator-mode state (engine, live result/error, history).
    calculator: CalculatorState,
    /// Clipboard-history state (captured entries and own-write marker).
    clipboard: ClipboardState,
    /// Shared launch history for apps and files. The index persists it.
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    /// Frecency tunables for app and file ranking.
    frecency: FrecencyConfig,
    /// File-search state (entries, filter, index handle/status, tokens).
    file_search: FileSearchState,
    /// File-search roots, exclusions, and index settings.
    scope: SearchScope,
    settings: Settings,
    theme: ThemeChoice,
    query: String,
    selected: usize,
    visible: bool,
    focused: bool,
    window_id: Option<WindowId>,
    /// Settings-window UI state (see [`SettingsUiState`]).
    settings_ui: SettingsUiState,
    hwnd: Option<isize>,
    hotkey: HotkeyStatus,
    error: Option<String>,
    warning: Option<String>,
    indexing: bool,
    /// Monotonic token for the newest scan; older results are discarded.
    scan_generation: u64,
    /// Explicit `settings.toml` path for persistence. `Some` only for
    /// test/preview launchers from `empty_with_scope`, so they can never
    /// overwrite the installed app's settings; production uses `save()`.
    config_path: Option<PathBuf>,
    /// Explicit clipboard-history path, with the same rule as
    /// `config_path`.
    clipboard_path: Option<PathBuf>,
    /// Serialized async writer state for `settings.toml` (settings +
    /// file-search sections share the file-locked writer below).
    settings_persist: PersistState,
    /// Serialized async writer state for the clipboard history file.
    clipboard_persist: PersistState,
    /// Graceful-quit phase so shutdown work runs once and Exit is emitted once.
    quit_state: QuitState,
}

impl CalculatorState {
    #[must_use]
    pub fn result(&self) -> Option<&CalcResult> {
        self.result.as_ref()
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub fn history(&self) -> &[CalcResult] {
        &self.history
    }

    #[must_use]
    pub const fn history_selected(&self) -> Option<usize> {
        self.history_selected
    }
}

impl ClipboardState {
    #[must_use]
    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.entries
    }
}

impl FileSearchState {
    #[must_use]
    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }

    #[must_use]
    pub const fn filter(&self) -> FileFilter {
        self.filter
    }

    #[must_use]
    pub fn index(&self) -> &Option<IndexHandle> {
        &self.index
    }

    #[must_use]
    pub const fn status(&self) -> IndexStatus {
        self.status
    }
}

impl SettingsUiState {
    #[must_use]
    pub const fn window(&self) -> Option<WindowId> {
        self.window
    }

    #[must_use]
    pub const fn opening(&self) -> bool {
        self.opening
    }

    #[must_use]
    pub const fn category(&self) -> SettingsCategory {
        self.category
    }

    #[must_use]
    pub fn usage_rows(&self) -> &[UsageRow] {
        &self.usage_rows
    }

    #[must_use]
    pub const fn confirm_reset(&self) -> bool {
        self.confirm_reset
    }

    #[must_use]
    pub const fn recording(&self) -> Option<BindingAction> {
        self.recording
    }

    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    #[must_use]
    pub fn exclude_draft(&self) -> &str {
        &self.exclude_draft
    }

    #[must_use]
    pub fn dot_name_draft(&self) -> &str {
        &self.dot_name_draft
    }
}

impl Launcher {
    #[must_use]
    pub fn apps(&self) -> &[AppEntry] {
        &self.apps
    }

    #[must_use]
    pub fn rows(&self) -> &[ResultRow] {
        &self.rows
    }

    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    #[must_use]
    pub const fn calculator(&self) -> &CalculatorState {
        &self.calculator
    }

    #[must_use]
    pub const fn clipboard(&self) -> &ClipboardState {
        &self.clipboard
    }

    #[must_use]
    pub fn usage(&self) -> &Arc<RwLock<HashMap<ItemId, UsageStats>>> {
        &self.usage
    }

    #[must_use]
    pub const fn file_search(&self) -> &FileSearchState {
        &self.file_search
    }

    #[must_use]
    pub fn scope(&self) -> &SearchScope {
        &self.scope
    }

    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    #[must_use]
    pub const fn theme(&self) -> ThemeChoice {
        self.theme
    }

    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn focused(&self) -> bool {
        self.focused
    }

    #[must_use]
    pub const fn settings_ui(&self) -> &SettingsUiState {
        &self.settings_ui
    }

    #[must_use]
    pub const fn hwnd(&self) -> Option<isize> {
        self.hwnd
    }

    #[must_use]
    pub const fn hotkey(&self) -> HotkeyStatus {
        self.hotkey
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    #[must_use]
    pub const fn indexing(&self) -> bool {
        self.indexing
    }

    /// Seeds the file-index state the settings window's local fallback
    /// launcher needs to act on the live index (maintenance actions).
    pub fn attach_index_state(
        &mut self,
        index: Option<IndexHandle>,
        usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
        status: IndexStatus,
        apps: Vec<AppEntry>,
    ) {
        self.file_search.index = index;
        self.usage = usage;
        self.file_search.status = status;
        self.apps = apps;
    }

    /// Marks the launcher window shown/hidden; focus follows visibility.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.focused = visible;
    }

    pub fn set_hwnd(&mut self, hwnd: Option<isize>) {
        self.hwnd = hwnd;
    }

    pub fn record_clipboard_own_write(&mut self, sequence: u32) {
        self.clipboard.own_write_sequence = Some(sequence);
    }

    pub fn set_settings_ui_opening(&mut self, opening: bool) {
        self.settings_ui.opening = opening;
    }

    pub fn set_settings_ui_notice(&mut self, notice: Option<String>) {
        self.settings_ui.notice = notice;
    }

    /// Mutable settings for callers that edit bindings/values through
    /// `Settings`' own mutators (e.g. seeding a binding in tests).
    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    pub fn set_apps(&mut self, apps: Vec<AppEntry>) {
        self.apps = apps;
    }

    pub fn set_rows(&mut self, rows: Vec<ResultRow>) {
        self.rows = rows;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    pub fn set_calculator_result(&mut self, result: Option<CalcResult>) {
        self.calculator.result = result;
    }

    pub fn set_calculator_history(&mut self, history: Vec<CalcResult>) {
        self.calculator.history = history;
    }

    pub fn set_calculator_error(&mut self, error: Option<String>) {
        self.calculator.error = error;
    }

    pub fn set_clipboard_entries(&mut self, entries: Vec<ClipboardEntry>) {
        self.clipboard.entries = entries;
    }

    pub fn set_file_entries(&mut self, entries: Vec<FileEntry>) {
        self.file_search.entries = entries;
    }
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
    /// Result of an off-thread `settings.toml` write (see `PersistState`).
    SettingsPersistComplete {
        generation: u64,
        result: Result<(), String>,
    },
    /// Result of an off-thread clipboard-history write.
    ClipboardPersistComplete {
        generation: u64,
        result: Result<(), String>,
    },
    /// Result of a file-index search for the current query.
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
        result: Result<(), platform::PlatformError>,
    },
    /// Result of opening a file or folder off the UI thread.
    OpenPathComplete {
        path: PathBuf,
        result: Result<(), platform::PlatformError>,
    },
    /// Periodic refresh while the file index is building. `generation`
    /// identifies the single-flight tick that produced it; stale ticks are
    /// ignored.
    IndexTick {
        generation: u64,
    },
    /// The index worker stopped during graceful quit (or the wait timed out).
    IndexShutdownComplete,
    /// Text newly placed on the system clipboard by another application,
    /// with the clipboard sequence number observed for that change.
    ClipboardCaptured {
        text: String,
        sequence: u32,
    },
    /// Indexed display paths for the usage list.
    UsageResolved {
        generation: u64,
        labels: HashMap<ItemId, String>,
    },
    Event(WindowId, AppEvent),
}

/// Index/usage wiring shared by every `Launcher` construction path.
struct BareIndex {
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    file_index: Option<IndexHandle>,
    index_status: IndexStatus,
}

impl BareIndex {
    fn detached() -> Self {
        Self {
            usage: Arc::new(RwLock::new(HashMap::new())),
            file_index: None,
            index_status: IndexStatus::default(),
        }
    }
}

/// Persistence paths for a `Launcher`. Production launchers leave both
/// `None` and use the real per-user locations; test/preview launchers
/// built by `empty_with_scope` point both at unique temporary files.
#[derive(Default)]
struct PersistPaths {
    config: Option<PathBuf>,
    clipboard: Option<PathBuf>,
}

/// A unique, unused file path in the system temp directory.
fn unique_temp_path(prefix: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{unique}.toml", std::process::id()))
}

impl Launcher {
    /// Builds a lightweight launcher for UI tests and previews: no file index,
    /// no background work, and persistence redirected to unique temporary
    /// files so tests can never touch the installed app's data.
    #[must_use]
    pub fn empty(settings: Settings) -> Self {
        Self::empty_with_scope(settings, SearchScope::default())
    }

    /// Like [`Self::empty`], but shows `scope` instead of the default one.
    #[must_use]
    pub fn empty_with_scope(settings: Settings, scope: SearchScope) -> Self {
        Self::bare(
            settings,
            scope,
            BareIndex::detached(),
            true,
            HotkeyStatus::Ready,
            false,
            PersistPaths {
                config: Some(unique_temp_path("pirsa-test-settings")),
                clipboard: Some(unique_temp_path("pirsa-test-clipboard")),
            },
        )
    }

    /// The one construction path for every `Launcher`: `empty_with_scope`
    /// for tests/previews, `boot_with_scope` for production.
    fn bare(
        settings: Settings,
        scope: SearchScope,
        index: BareIndex,
        visible: bool,
        hotkey: HotkeyStatus,
        indexing: bool,
        persist: PersistPaths,
    ) -> Self {
        let BareIndex {
            usage,
            file_index,
            index_status,
        } = index;
        let frecency = FrecencyConfig::from_scope(&scope);
        let index_fingerprint = scope.fingerprint();
        let theme = settings.theme;
        let clipboard_entries = clipboard::load_clipboard_history(persist.clipboard.as_deref());

        Self {
            apps: Vec::new(),
            rows: Vec::new(),
            mode: Mode::Search,
            calculator: CalculatorState::default(),
            clipboard: ClipboardState {
                entries: clipboard_entries,
                own_write: None,
                own_write_sequence: None,
            },
            usage,
            frecency,
            file_search: FileSearchState {
                fingerprint: index_fingerprint,
                index: file_index,
                status: index_status,
                ..FileSearchState::default()
            },
            scope,
            theme,
            settings,
            query: String::new(),
            selected: 0,
            visible,
            focused: false,
            window_id: None,
            settings_ui: SettingsUiState::default(),
            hwnd: None,
            hotkey,
            error: None,
            warning: None,
            indexing,
            scan_generation: 0,
            config_path: persist.config,
            clipboard_path: persist.clipboard,
            settings_persist: PersistState::default(),
            clipboard_persist: PersistState::default(),
            quit_state: QuitState::Running,
        }
    }

    #[must_use]
    pub fn boot(settings: Settings) -> (Self, Task) {
        Self::boot_with_scope(settings, SearchScope::load())
    }

    /// Like [`Self::boot`], with an already-loaded scope. Lets the caller
    /// parse the shared `settings.toml` once for both settings and scope.
    #[must_use]
    pub fn boot_with_scope(settings: Settings, scope: SearchScope) -> (Self, Task) {
        let index_config = pirsa_index::IndexConfig::from_scope(&scope);
        // Keep the index out of the install directory at all costs: without
        // LOCALAPPDATA there is no durable per-user location to write to.
        let file_index = util::data_directory()
            .map(|directory| pirsa_index::start(directory.join("index"), index_config));
        let usage = file_index.as_ref().map_or_else(
            || Arc::new(RwLock::new(HashMap::new())),
            IndexHandle::usage_map,
        );
        let index_status = file_index
            .as_ref()
            .map_or_else(IndexStatus::default, IndexHandle::status);
        let mut launcher = Self::bare(
            settings,
            scope,
            BareIndex {
                usage,
                file_index,
                index_status,
            },
            platform::start_visible(),
            pirsa_activation::hotkey_status(),
            true,
            PersistPaths::default(),
        );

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

    // One linear dispatch over every message kind; splitting it would
    // scatter the routing the state machine owns.
    #[allow(clippy::too_many_lines)]
    pub fn update(&mut self, message: Message) -> Task {
        match message {
            Message::Ui(message) => self.update_ui(message),
            Message::Settings(message) => self.update_settings(message),
            Message::SettingsOpened(id) => {
                self.settings_ui.window = Some(id);
                self.settings_ui.opening = false;
                Task::none()
            }
            Message::EnsureFocus => self.ensure_focus(),
            Message::ScanComplete { generation, scan } => self.apply_scan(generation, scan),
            Message::HotkeyChangeFinished {
                action,
                chord,
                status,
            } => {
                self.settings_ui.hotkey_pending = None;

                if status.available() {
                    self.settings.set_binding(action, chord);
                    if action == BindingAction::ToggleLauncher {
                        self.hotkey = status;
                    }
                    self.settings_ui.notice = None;
                    self.persist_settings()
                } else {
                    self.settings_ui.notice = Some(format!(
                        "{} is already in use; press another combination.",
                        chord.label()
                    ));
                    Task::none()
                }
            }
            Message::FileSearchComplete { generation, files } => {
                if generation != self.file_search.generation {
                    return Task::none();
                }

                self.apply_file_hits(files);
                Task::none()
            }
            Message::ClipboardCaptured { text, sequence } => self.record_clipboard(text, sequence),
            Message::SettingsPersistComplete { generation, result } => {
                if let Err(error) = &result {
                    self.settings_ui.notice = Some(format!("Could not save settings: {error}"));
                }
                let next = match self.settings_persist.complete(generation) {
                    Some(next) => self.start_settings_write(next),
                    None => Task::none(),
                };
                Task::batch([next, self.finish_quit()])
            }
            Message::ClipboardPersistComplete { generation, result } => {
                if let Err(error) = &result {
                    util::log(format!("could not save clipboard history: {error}"));
                }
                let next = match self.clipboard_persist.complete(generation) {
                    Some(next) => self.start_clipboard_write(next),
                    None => Task::none(),
                };
                Task::batch([next, self.finish_quit()])
            }
            Message::IndexShutdownComplete => {
                if self.quit_state == QuitState::DrainingIndex {
                    self.quit_state = QuitState::DrainingWrites;
                }
                self.finish_quit()
            }
            Message::UsageResolved { generation, labels } => {
                if generation == self.settings_ui.usage_generation {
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
            Message::IndexTick { generation } => self.handle_index_tick(generation),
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

    fn update_ui(&mut self, message: AppAction) -> Task {
        match message {
            AppAction::QueryChanged(query) => self.change_query(query),
            AppAction::ClearQuery => self.clear_query(),
            AppAction::Navigate(delta) => {
                if self.mode == Mode::Calculator {
                    self.navigate_calc_history(delta);
                    return Task::none();
                }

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
            AppAction::Quit => self.quit(),
            AppAction::Hide => self.hide(),
            AppAction::ActivateSelected => self.activate_selected(),
            AppAction::ToggleLauncher => self.toggle(),
            AppAction::ShowLauncher => self.show(),
            AppAction::OpenCalculator => self.open_calculator(),
            AppAction::ToggleCalculator => self.toggle_calculator(),
            AppAction::ToggleFiles => self.toggle_files(),
            AppAction::OpenFiles => self.open_files(),
            AppAction::OpenClipboard => self.open_clipboard(),
            AppAction::ToggleClipboard => self.toggle_clipboard(),
            AppAction::CopyClipboardEntry(index) => self.copy_clipboard_entry(index),
            AppAction::DeleteClipboardSelected => self.delete_selected_clipboard(),
            AppAction::RevealSelected => self.reveal_selected(),
            AppAction::FileFilterChanged(filter) => {
                self.file_search.filter = filter;
                self.refilter_files();
                self.selected = 0;
                Task::none()
            }
            AppAction::NextFileFilter => self.cycle_file_filter(false),
            AppAction::PrevFileFilter => self.cycle_file_filter(true),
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

mod calculator;
mod clipboard;
mod files;
mod keys;
mod results;
mod settings;
#[cfg(test)]
mod tests;
mod window;
