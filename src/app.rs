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
use pirsa_core::{AppEntry, FileCategory, HotkeyStatus, ScanResult};
use pirsa_index::IndexHandle;
use pirsa_platform as platform;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;
use pirsa_store::EntryMeta;

/// Which mode the launcher window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Search,
    Files,
    Calculator,
    Clipboard,
    Unicode,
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
    Media,
    Archives,
    Exec,
}

impl FileFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Folders,
        Self::Documents,
        Self::Images,
        Self::Code,
        Self::Media,
        Self::Archives,
        Self::Exec,
    ];

    /// The next filter in the cycle order, wrapping at the end.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Folders,
            Self::Folders => Self::Documents,
            Self::Documents => Self::Images,
            Self::Images => Self::Code,
            Self::Code => Self::Media,
            Self::Media => Self::Archives,
            Self::Archives => Self::Exec,
            Self::Exec => Self::All,
        }
    }

    /// The previous filter in the cycle order, wrapping at the start.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::All => Self::Exec,
            Self::Folders => Self::All,
            Self::Documents => Self::Folders,
            Self::Images => Self::Documents,
            Self::Code => Self::Images,
            Self::Media => Self::Code,
            Self::Archives => Self::Media,
            Self::Exec => Self::Archives,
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
            Self::Media => "Media",
            Self::Archives => "Archives",
            Self::Exec => "Exec",
        }
    }

    fn matches(self, file: &EntryMeta) -> bool {
        match self {
            Self::All => true,
            Self::Folders => file.category() == FileCategory::Folder,
            Self::Documents => file.category() == FileCategory::Document,
            Self::Images => file.category() == FileCategory::Image,
            Self::Code => file.category() == FileCategory::Code,
            Self::Media => extension_in(
                file,
                &[
                    "mp4", "mkv", "avi", "mov", "webm", "mp3", "wav", "flac", "ogg", "m4a",
                ],
            ),
            Self::Archives => extension_in(file, &["zip", "7z", "rar", "tar", "gz", "bz2", "xz"]),
            Self::Exec => extension_in(file, &["exe", "msi", "com", "bat", "cmd", "ps1"]),
        }
    }
}

fn extension_in(file: &EntryMeta, extensions: &[&str]) -> bool {
    file.extension().is_some_and(|extension| {
        extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    })
}

/// Sort order for the Files mode result list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileSortKey {
    #[default]
    Modified,
    Size,
    Name,
}

impl FileSortKey {
    pub const ALL: &'static [Self] = &[Self::Modified, Self::Size, Self::Name];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Modified => "modified",
            Self::Size => "size",
            Self::Name => "name",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Modified => "Modified",
            Self::Size => "Size",
            Self::Name => "Name",
        }
    }

    /// Whether a fresh sort on this key starts descending.
    #[must_use]
    pub const fn default_descending(self) -> bool {
        !matches!(self, Self::Name)
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Modified => Self::Size,
            Self::Size => Self::Name,
            Self::Name => Self::Modified,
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

/// Maximum characters kept in a clipboard entry's display preview. Rows
/// truncate visually anyway, so storing a full copy of a 256 KiB text
/// (×3 with the search lowercase) would be pure waste.
pub const CLIPBOARD_PREVIEW_MAX_CHARS: usize = 512;

impl ClipboardEntry {
    #[must_use]
    pub fn new(text: String, copied_at: i64) -> Self {
        let lowercase = text.to_lowercase();
        let preview = collapsed_preview(&text);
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

/// Whitespace-collapsed one-line preview, truncated to
/// [`CLIPBOARD_PREVIEW_MAX_CHARS`] characters (char-boundary safe).
fn collapsed_preview(text: &str) -> String {
    let mut preview = String::new();
    for word in text.split_whitespace() {
        let separator = usize::from(!preview.is_empty());
        let remaining =
            CLIPBOARD_PREVIEW_MAX_CHARS.saturating_sub(preview.chars().count() + separator);
        if remaining == 0 {
            break;
        }
        if separator == 1 {
            preview.push(' ');
        }
        let word_chars = word.chars().count();
        preview.extend(word.chars().take(remaining));
        if word_chars > remaining {
            break;
        }
    }
    preview
}

/// How many clipboard entries are kept.
pub const CLIPBOARD_LIMIT: usize = 50;
/// Clipboard texts larger than this are not captured, to bound the history
/// file and keep rows readable.
pub const CLIPBOARD_MAX_TEXT_BYTES: usize = 256 * 1024;
/// Shown only when a scope change cannot be applied live because no index
/// worker is reachable; with a worker, scope changes rescan in place.
const SCOPE_RESTART_NOTICE: &str = "Restart Pirsa to apply file-index scope changes.";
/// Number of rows in the Settings → Maintenance most-used list.
const SETTINGS_USAGE_LIMIT: usize = 10;
/// How many calculations are remembered for the history list.
const CALC_HISTORY_LIMIT: usize = 50;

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

/// Actions produced by the launcher views.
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
    ActivateNumber(usize),
    ToggleLauncher,
    ShowLauncher,
    OpenCalculator,
    ToggleCalculator,
    OpenFiles,
    OpenClipboard,
    ToggleClipboard,
    OpenUnicode,
    CopyUnicode(usize),
    CopyClipboardEntry(usize),
    DeleteClipboardSelected,
    RevealSelected,
    FileFilterChanged(FileFilter),
    NextFileFilter,
    PrevFileFilter,
    FileSortChanged(FileSortKey),
    CycleFileSort { flip: bool },
    Refresh,
}

/// Actions produced by the settings UI.
#[derive(Debug, Clone)]
pub enum SettingsAction {
    FontChanged(FontChoice),
    AppNameFontChanged(FontChoice),
    CategoryFontChanged(FontChoice),
    FileResultFontSizeChanged(u8),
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
    ResetUsageRequested,
    ResetUsageConfirmed,
    ResetUsageCancelled,
    ClearCalculatorHistory,
    ClearClipboardHistory,
    ClipboardCapturePausedChanged(bool),
    RefreshUsage,
    RebuildIndex,
    CategorySelected(SettingsCategory),
}

/// A side effect the UI layer performs.
///
/// The state machine only describes what should happen; the Rune shell
/// executes the effects.
#[allow(missing_debug_implementations)]
pub enum Effect {
    Exit,
    Clipboard(String),
    OpenLauncherWindow {
        id: WindowId,
        visible: bool,
    },
    OpenSettingsWindow {
        id: WindowId,
    },
    CloseWindow(WindowId),
    FocusWindow(WindowId),
    SetWindowMode(WindowId, bool),
    FocusInput,
    /// Register a global hotkey with the OS; the shell answers with
    /// `Message::HotkeyChangeFinished { status }`.
    RegisterHotkey {
        action: BindingAction,
        chord: KeyChord,
    },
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
    /// Hotkey change currently round-tripping through shell registration.
    hotkey_pending: Option<(BindingAction, KeyChord)>,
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
/// Consecutive ticks (400 ms each) without the worker heartbeat advancing
/// before a `Building` build is treated as stalled: the heartbeat is bumped
/// throughout the walk and around the snapshot write, so 150 ticks
/// (60 seconds) of no heartbeat means the worker is stuck rather than
/// merely busy. A stalled-but-alive worker keeps being polled, so a build
/// that resumes heartbeating clears the failure on its own.
const INDEX_TICK_STALL_LIMIT: u32 = 150;

/// File-search state: indexed entries and filter, the durable index
/// handle and status, and the search generation/cancellation tokens.
#[derive(Debug)]
pub struct FileSearchState {
    /// File and folder entries from the index, indexed by [`ResultRow::File`].
    /// Shared with the index snapshot, so a 5,000-hit result costs one
    /// pointer per hit instead of cloning every path and name.
    entries: Vec<Arc<EntryMeta>>,
    /// Active filter in file-search mode.
    filter: FileFilter,
    /// Active sort column in file-search mode.
    sort_key: FileSortKey,
    /// Whether the active sort runs descending (newest/largest/Z→A).
    sort_descending: bool,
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
    /// Consecutive ticks that observed no heartbeat advance while the
    /// index stayed `Building`. Reaching `INDEX_TICK_STALL_LIMIT` marks
    /// the build failed; polling continues while the worker is alive.
    heartbeat_age: u32,
    /// Last worker heartbeat observed by the tick handler. Any change
    /// resets `heartbeat_age`.
    last_heartbeat: u64,
}

impl Default for FileSearchState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            filter: FileFilter::All,
            sort_key: FileSortKey::Modified,
            sort_descending: true,
            index: None,
            fingerprint: 0,
            status: IndexStatus::default(),
            rescan_queued: false,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            tick_generation: 0,
            tick_pending: false,
            heartbeat_age: 0,
            last_heartbeat: 0,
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
    /// Whether the boot-time history load has landed. Until then,
    /// deletions are remembered in `deleted_before_load` so the load
    /// cannot resurrect entries removed during the boot window.
    loaded: bool,
    deleted_before_load: Vec<String>,
    /// History was cleared before the boot load landed; discard the
    /// loaded file entries instead of resurrecting them (mirrors the
    /// calculator history's `discard_loaded`).
    discard_loaded: bool,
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
    /// Whether the boot-time history load has landed. Production launchers
    /// load asynchronously; test/preview launchers load synchronously.
    loaded: bool,
    /// A change happened before the boot load landed and still needs a write
    /// once the loaded history has been merged.
    pending_save: bool,
    /// History was cleared before the boot load landed; discard the loaded
    /// entries instead of resurrecting them.
    discard_loaded: bool,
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
    /// Unicode symbol search state (filtered matches).
    unicode: UnicodeState,
    /// Shared launch history for apps and files. The index persists it.
    usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    /// Frecency tunables for app and file ranking.
    frecency: FrecencyConfig,
    /// File-search state (entries, filter, index handle/status, tokens).
    file_search: FileSearchState,
    /// File-search roots, exclusions, and index settings.
    scope: SearchScope,
    settings: Settings,
    query: String,
    selected: usize,
    visible: bool,
    window_id: Option<WindowId>,
    /// Settings-window UI state (see [`SettingsUiState`]).
    settings_ui: SettingsUiState,
    hwnd: Option<isize>,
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
    /// Explicit calculator-history path, with the same rule as
    /// `config_path`.
    calculator_path: Option<PathBuf>,
    /// Serialized async writer state for `settings.toml` (settings +
    /// file-search sections share the file-locked writer below).
    settings_persist: PersistState,
    /// Serialized async writer state for the clipboard history file.
    clipboard_persist: PersistState,
    /// Serialized async writer state for the calculator history file.
    calculator_persist: PersistState,
    /// Graceful-quit phase so shutdown work runs once and Exit is emitted once.
    quit_state: QuitState,
}

impl CalculatorState {
    #[must_use]
    pub fn result(&self) -> Option<&CalcResult> {
        self.result.as_ref()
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
    pub fn entries(&self) -> &[Arc<EntryMeta>] {
        &self.entries
    }

    #[must_use]
    pub const fn filter(&self) -> FileFilter {
        self.filter
    }

    #[must_use]
    pub const fn sort_key(&self) -> FileSortKey {
        self.sort_key
    }

    #[must_use]
    pub const fn sort_descending(&self) -> bool {
        self.sort_descending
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
    pub const fn unicode(&self) -> &UnicodeState {
        &self.unicode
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
        self.settings.theme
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
    pub const fn settings_ui(&self) -> &SettingsUiState {
        &self.settings_ui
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

    pub fn set_hwnd(&mut self, hwnd: Option<isize>) {
        self.hwnd = hwnd;
    }

    #[must_use]
    pub fn hwnd(&self) -> Option<isize> {
        self.hwnd
    }

    pub fn record_clipboard_own_write(&mut self, sequence: u32) {
        // Only pair the sequence with a text an actual copy site
        // recorded; a stale pairing would fail to suppress (or worse,
        // suppress the wrong capture).
        if self.clipboard.own_write.is_some() {
            self.clipboard.own_write_sequence = Some(sequence);
        }
    }

    pub fn set_file_entries(&mut self, entries: Vec<Arc<EntryMeta>>) {
        self.file_search.entries = entries;
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Ui(AppAction),
    Settings(SettingsAction),
    SettingsOpened(WindowId),
    ScanComplete {
        generation: u64,
        scan: ScanResult,
    },
    /// Result of a shell hotkey registration (`Effect::RegisterHotkey`).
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
    /// Result of an off-thread calculator-history write.
    CalculatorPersistComplete {
        generation: u64,
        result: Result<(), String>,
    },
    /// Result of a file-index search for the current query.
    FileSearchComplete {
        generation: u64,
        files: Vec<Arc<EntryMeta>>,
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
    /// Clipboard history loaded off the UI thread at boot.
    ClipboardLoaded(Vec<ClipboardEntry>),
    /// Calculator history loaded off the UI thread at boot.
    CalculatorHistoryLoaded(Vec<CalcResult>),
    /// Indexed display paths for the usage list.
    UsageResolved {
        generation: u64,
        labels: HashMap<ItemId, String>,
    },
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

/// Persistence paths for a `Launcher`. Production launchers leave all of
/// them `None` and use the real per-user locations; test/preview launchers
/// built by `empty_with_scope` point all of them at unique temporary files.
#[derive(Default)]
struct PersistPaths {
    config: Option<PathBuf>,
    clipboard: Option<PathBuf>,
    calculator: Option<PathBuf>,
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
            false,
            PersistPaths {
                config: Some(unique_temp_path("pirsa-test-settings")),
                clipboard: Some(unique_temp_path("pirsa-test-clipboard")),
                calculator: Some(unique_temp_path("pirsa-test-calculator")),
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
        // Production boot loads the real history asynchronously (see
        // `boot_with_scope`); test/preview launchers pass an explicit temp
        // path and load synchronously (it does not exist yet, so empty).
        let (clipboard_entries, clipboard_loaded) = match &persist.clipboard {
            Some(path) => (clipboard::load_clipboard_history(Some(path)), true),
            None => (Vec::new(), false),
        };
        let (calculator_history, calculator_loaded) = match &persist.calculator {
            Some(path) => (calculator::load_calculator_history(Some(path)), true),
            None => (Vec::new(), false),
        };

        Self {
            apps: Vec::new(),
            rows: Vec::new(),
            mode: Mode::Search,
            calculator: CalculatorState {
                history: calculator_history,
                loaded: calculator_loaded,
                ..CalculatorState::default()
            },
            clipboard: ClipboardState {
                entries: clipboard_entries,
                own_write: None,
                own_write_sequence: None,
                loaded: clipboard_loaded,
                deleted_before_load: Vec::new(),
                discard_loaded: false,
            },
            unicode: UnicodeState::default(),
            usage,
            frecency,
            file_search: FileSearchState {
                fingerprint: index_fingerprint,
                index: file_index,
                status: index_status,
                ..FileSearchState::default()
            },
            scope,
            settings,
            query: String::new(),
            selected: 0,
            visible,
            window_id: None,
            settings_ui: SettingsUiState::default(),
            hwnd: None,
            error: None,
            warning: None,
            indexing,
            scan_generation: 0,
            config_path: persist.config,
            clipboard_path: persist.clipboard,
            calculator_path: persist.calculator,
            settings_persist: PersistState::default(),
            clipboard_persist: PersistState::default(),
            calculator_persist: PersistState::default(),
            quit_state: QuitState::Running,
        }
    }

    /// Boot with an already-loaded scope. Lets the caller parse the
    /// shared `settings.toml` once for both settings and scope.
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
        // Clipboard history loads the same way: parsing up to 50 entries of
        // TOML (worst case ~12 MiB) must not stall the first frame.
        let scan = launcher.begin_scan();
        let ticks = launcher.start_index_tick();
        let clipboard_load = Task::perform(
            async {
                tokio::task::spawn_blocking(|| clipboard::load_clipboard_history(None))
                    .await
                    .unwrap_or_default()
            },
            Message::ClipboardLoaded,
        );
        let calculator_load = Task::perform(
            async {
                tokio::task::spawn_blocking(|| calculator::load_calculator_history(None))
                    .await
                    .unwrap_or_default()
            },
            Message::CalculatorHistoryLoaded,
        );
        let task = Task::batch([open, scan, ticks, clipboard_load, calculator_load]);

        (launcher, task)
    }

    // One linear dispatch over every message kind, delegating each arm to
    // the module that owns that state (files, clipboard, settings, keys,
    // results, window) so the routing stays in one readable place.
    pub fn update(&mut self, message: Message) -> Task {
        match message {
            Message::Ui(message) => self.update_ui(message),
            Message::Settings(message) => self.update_settings(message),
            Message::SettingsOpened(id) => {
                self.settings_ui.window = Some(id);
                self.settings_ui.opening = false;
                Task::none()
            }
            Message::ScanComplete { generation, scan } => self.apply_scan(generation, scan),
            Message::HotkeyChangeFinished {
                action,
                chord,
                status,
            } => self.finish_hotkey_change(action, chord, status),
            Message::FileSearchComplete { generation, files } => {
                self.apply_file_search_complete(generation, files)
            }
            Message::ClipboardCaptured { text, sequence } => self.record_clipboard(text, sequence),
            Message::ClipboardLoaded(entries) => {
                self.apply_loaded_clipboard(entries);
                Task::none()
            }
            Message::CalculatorHistoryLoaded(entries) => {
                self.apply_loaded_calculator_history(entries)
            }
            Message::SettingsPersistComplete { generation, result } => {
                self.finish_settings_persist(generation, result)
            }
            Message::ClipboardPersistComplete { generation, result } => {
                self.finish_clipboard_persist(generation, result)
            }
            Message::CalculatorPersistComplete { generation, result } => {
                self.finish_calculator_persist(generation, result)
            }
            Message::IndexShutdownComplete => self.finish_index_shutdown(),
            Message::UsageResolved { generation, labels } => {
                self.finish_usage_resolved(generation, labels)
            }
            Message::FolderPicked(picked) => self.folder_picked(picked),
            Message::LaunchComplete { key, name, result } => self.finish_launch(key, name, result),
            Message::OpenPathComplete { path, result } => self.finish_open_path(path, result),
            Message::IndexTick { generation } => self.handle_index_tick(generation),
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
                        self.selected
                            .saturating_sub(delta.unsigned_abs() as usize)
                            .min(last)
                    } else {
                        self.selected.saturating_add(delta as usize).min(last)
                    };
                }

                Task::none()
            }
            AppAction::Activate(key) => self.activate(&key),
            AppAction::ActivateFile(path) => Self::open_path(&path),
            AppAction::CopyCalc => self.copy_calc(),
            AppAction::CopyCalcHistory(index) => self.copy_calc_history(index),
            AppAction::OpenSettings => self.open_settings(),
            AppAction::Quit => self.quit(),
            AppAction::Hide => self.hide(),
            AppAction::ActivateSelected => self.activate_selected(),
            AppAction::ActivateNumber(number) => self.activate_number(number),
            AppAction::ToggleLauncher => self.toggle(),
            AppAction::ShowLauncher => self.show(),
            AppAction::OpenCalculator => self.open_calculator(),
            AppAction::ToggleCalculator => self.toggle_calculator(),
            AppAction::OpenFiles => self.open_files(),
            AppAction::OpenClipboard => self.open_clipboard(),
            AppAction::ToggleClipboard => self.toggle_clipboard(),
            AppAction::OpenUnicode => self.open_unicode(),
            AppAction::CopyUnicode(index) => self.copy_unicode(index),
            AppAction::CopyClipboardEntry(index) => self.copy_clipboard_entry(index),
            AppAction::DeleteClipboardSelected => self.delete_selected_clipboard(),
            AppAction::RevealSelected => self.reveal_selected(),
            AppAction::FileFilterChanged(filter) => self.set_file_filter(filter),
            AppAction::NextFileFilter => self.cycle_file_filter(false),
            AppAction::PrevFileFilter => self.cycle_file_filter(true),
            AppAction::FileSortChanged(key) => self.set_file_sort(key),
            AppAction::CycleFileSort { flip } => self.cycle_file_sort(flip),
            AppAction::Refresh => {
                let scan = self.rescan();
                let index = self.rebuild_index();
                Task::batch([scan, index])
            }
        }
    }
}

pub use settings::available_fonts;
pub use unicode::{UnicodeState, UnicodeSymbol};

mod calculator;
mod clipboard;
mod files;
mod history_persist;
mod keys;
mod results;
mod settings;
#[cfg(test)]
mod tests;
mod unicode;
mod window;
