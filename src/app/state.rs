//! Launcher state: sub-states, the `Launcher` struct, and its
//! accessors. Update logic lives in the sibling `app::*` modules.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};

use pirsa_calc::{CalcResult, Calculator};
use pirsa_config::search_scope::{IndexStatus, SearchScope};
use pirsa_config::settings::{Settings, ThemeChoice};
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::AppEntry;
use pirsa_core::results::ResultRow;
use pirsa_core::search;
use pirsa_index::IndexHandle;
use pirsa_rank::frecency::{FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;
use pirsa_store::EntryMeta;

use super::types::{
    ClipboardEntry, FileFilter, FileSortKey, Mode, SettingsCategory, UsageRow, WindowId,
};
use super::unicode::UnicodeState;

/// Settings-window UI state: window/category bookkeeping, keybinding
/// recording, drafts, and the Maintenance usage list.
#[derive(Debug, Default)]
pub struct SettingsUiState {
    /// Native settings window id, once opened.
    pub(crate) window: Option<WindowId>,
    /// Set as soon as an open is requested, before the window id arrives.
    /// Keeps the launcher visible while the settings window takes focus.
    pub(crate) opening: bool,
    /// Category shown in the settings window's right column.
    pub(crate) category: SettingsCategory,
    /// Most-used apps and files shown in Settings → Maintenance.
    pub(crate) usage_rows: Vec<UsageRow>,
    /// Whether the maintenance pane is asking for reset confirmation.
    pub(crate) confirm_reset: bool,
    /// Generation for asynchronous usage-label resolution.
    pub(crate) usage_generation: u64,
    /// Command currently capturing a recorded key sequence.
    pub(crate) recording: Option<BindingAction>,
    /// Hotkey change currently round-tripping through shell registration.
    pub(crate) hotkey_pending: Option<(BindingAction, KeyChord)>,
    /// Feedback shown inside the settings window, such as a rejected hotkey.
    pub(crate) notice: Option<String>,
    /// In-progress excluded-name draft in File search settings.
    pub(crate) exclude_draft: String,
    /// In-progress dot/tool-artifact draft in File search settings.
    pub(crate) dot_name_draft: String,
}

/// File-search state: indexed entries and filter, the durable index
/// handle and status, and the search generation/cancellation tokens.
#[derive(Debug)]
pub struct FileSearchState {
    /// File and folder entries from the index, indexed by [`ResultRow::File`].
    /// Shared with the index snapshot, so a 5,000-hit result costs one
    /// pointer per hit instead of cloning every path and name.
    pub(crate) entries: Vec<Arc<EntryMeta>>,
    /// Active filter in file-search mode.
    pub(crate) filter: FileFilter,
    /// Active sort column in file-search mode.
    pub(crate) sort_key: FileSortKey,
    /// Whether the active sort runs descending (newest/largest/Z→A).
    pub(crate) sort_descending: bool,
    /// Durable file index, if it started.
    pub(crate) index: Option<IndexHandle>,
    /// Scope fingerprint the running index was built with.
    pub(crate) fingerprint: u64,
    /// Index build/ready status.
    pub(crate) status: IndexStatus,
    /// Set when F5 arrives while a scan is running; runs once the scan lands.
    pub(crate) rescan_queued: bool,
    /// Monotonic token for the newest file-index search; older results are
    /// discarded.
    pub(crate) generation: u64,
    /// Cancellation token for the newest debounced/in-flight file search.
    pub(crate) cancel: Arc<AtomicBool>,
    /// Generation of the newest armed index-status tick. Replies from a
    /// superseded tick are ignored.
    pub(crate) tick_generation: u64,
    /// Whether one index-status tick task is currently armed. Keeping this
    /// single-flight prevents rebuilds/scope edits and tick completions from
    /// multiplying 400 ms tick chains.
    pub(crate) tick_pending: bool,
    /// Consecutive ticks that observed no heartbeat advance while the
    /// index stayed `Building`. Reaching `INDEX_TICK_STALL_LIMIT` marks
    /// the build failed; polling continues while the worker is alive.
    pub(crate) heartbeat_age: u32,
    /// Last worker heartbeat observed by the tick handler. Any change
    /// resets `heartbeat_age`.
    pub(crate) last_heartbeat: u64,
}

impl Default for FileSearchState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            filter: FileFilter::All,
            sort_key: FileSortKey::Time,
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
    pub(crate) entries: Vec<ClipboardEntry>,
    /// Last text Pirsa itself put on the clipboard, so capturing it back is
    /// a no-op instead of a duplicate history entry. A later external copy
    /// of the same text is recognized by its new sequence number.
    pub(crate) own_write: Option<String>,
    /// Clipboard sequence number recorded right after Pirsa's own write.
    pub(crate) own_write_sequence: Option<u32>,
    /// Whether the boot-time history load has landed. Until then,
    /// deletions are remembered in `deleted_before_load` so the load
    /// cannot resurrect entries removed during the boot window.
    pub(crate) loaded: bool,
    pub(crate) deleted_before_load: Vec<String>,
    /// History was cleared before the boot load landed; discard the
    /// loaded file entries instead of resurrecting them (mirrors the
    /// calculator history's `discard_loaded`).
    pub(crate) discard_loaded: bool,
}

/// Calculator-mode state: the Fend engine, the live result and error for
/// the current expression, and completed calculations (newest first).
#[derive(Default)]
#[allow(missing_debug_implementations)]
pub struct CalculatorState {
    /// Fend calculator, created lazily on the first calculator entry.
    pub(crate) engine: Option<Calculator>,
    /// Optional calculator result in calculator mode.
    pub(crate) result: Option<CalcResult>,
    /// Error from the calculator engine.
    pub(crate) error: Option<String>,
    /// Completed calculations, newest first, shown under the live result.
    pub(crate) history: Vec<CalcResult>,
    /// History entry selected with Up/Down; None is the live result.
    pub(crate) history_selected: Option<usize>,
    /// Whether the boot-time history load has landed. Production launchers
    /// load asynchronously; test/preview launchers load synchronously.
    pub(crate) loaded: bool,
    /// A change happened before the boot load landed and still needs a write
    /// once the loaded history has been merged.
    pub(crate) pending_save: bool,
    /// History was cleared before the boot load landed; discard the loaded
    /// entries instead of resurrecting them.
    pub(crate) discard_loaded: bool,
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
    pub(crate) generation: u64,
    pub(crate) in_flight: Option<u64>,
    pub(crate) dirty: bool,
}

impl PersistState {
    /// Registers a change. Returns the generation to write when the
    /// caller should start a write now, or `None` when a write is
    /// already in flight (completion will schedule the follow-up).
    pub(crate) fn request(&mut self) -> Option<u64> {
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
    pub(crate) fn complete(&mut self, generation: u64) -> Option<u64> {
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
    pub(crate) fn is_idle(&self) -> bool {
        self.in_flight.is_none() && !self.dirty
    }
}

use super::types::QuitState;

/// The application's complete state.
#[allow(missing_debug_implementations)]
pub struct Launcher {
    pub(crate) apps: Vec<AppEntry>,
    /// Text index built together with `apps` in `apply_scan` (empty
    /// until the first scan lands, matching the empty app list).
    pub(crate) app_index: search::AppIndex,
    /// Rows for the active query: apps, or files and folders from the index.
    pub(crate) rows: Vec<ResultRow>,
    /// Which mode the launcher is showing.
    pub(crate) mode: Mode,
    /// Calculator-mode state (engine, live result/error, history).
    pub(crate) calculator: CalculatorState,
    /// Clipboard-history state (captured entries and own-write marker).
    pub(crate) clipboard: ClipboardState,
    /// Unicode symbol search state (filtered matches).
    pub(crate) unicode: UnicodeState,
    /// Shared launch history for apps and files. The index persists it.
    pub(crate) usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    /// Frecency tunables for app and file ranking.
    pub(crate) frecency: FrecencyConfig,
    /// File-search state (entries, filter, index handle/status, tokens).
    pub(crate) file_search: FileSearchState,
    /// File-search roots, exclusions, and index settings.
    pub(crate) scope: SearchScope,
    pub(crate) settings: Settings,
    pub(crate) query: String,
    pub(crate) selected: usize,
    pub(crate) visible: bool,
    pub(crate) window_id: Option<WindowId>,
    /// Settings-window UI state (see [`SettingsUiState`]).
    pub(crate) settings_ui: SettingsUiState,
    pub(crate) hwnd: Option<isize>,
    pub(crate) error: Option<String>,
    pub(crate) warning: Option<String>,
    pub(crate) indexing: bool,
    /// Monotonic token for the newest scan; older results are discarded.
    pub(crate) scan_generation: u64,
    /// Explicit persistence paths for test/preview launchers (see
    /// [`PersistPaths`]); production uses the real per-user locations.
    pub(crate) persist_paths: PersistPaths,
    /// Serialized async writer state for `settings.toml` (settings +
    /// file-search sections share the file-locked writer below).
    pub(crate) settings_persist: PersistState,
    /// Serialized async writer state for the clipboard history file.
    pub(crate) clipboard_persist: PersistState,
    /// Serialized async writer state for the calculator history file.
    pub(crate) calculator_persist: PersistState,
    /// Graceful-quit phase so shutdown work runs once and Exit is emitted once.
    pub(crate) quit_state: QuitState,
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

/// Index/usage wiring shared by every `Launcher` construction path.
pub(crate) struct BareIndex {
    pub(crate) usage: Arc<RwLock<HashMap<ItemId, UsageStats>>>,
    pub(crate) file_index: Option<IndexHandle>,
    pub(crate) index_status: IndexStatus,
}

impl BareIndex {
    pub(crate) fn detached() -> Self {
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
pub(crate) struct PersistPaths {
    pub(crate) config: Option<PathBuf>,
    pub(crate) clipboard: Option<PathBuf>,
    pub(crate) calculator: Option<PathBuf>,
}

/// A unique, unused file path in the system temp directory.
pub(crate) fn unique_temp_path(prefix: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{unique}.toml", std::process::id()))
}
