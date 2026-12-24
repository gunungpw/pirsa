//! Public types of the launcher state machine: modes, filters,
//! actions, effects, and tasks. Kept separate from `state` so the
//! type surface can be read without the `Launcher` impl.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::Message;
use pirsa_config::settings::{CornerRadius, FontChoice, ThemeChoice};
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::FileCategory;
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

    pub(crate) fn matches(self, file: &EntryMeta) -> bool {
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
    Time,
    Size,
    Name,
}

impl FileSortKey {
    pub const ALL: &'static [Self] = &[Self::Time, Self::Size, Self::Name];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Size => "size",
            Self::Name => "name",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Time => "Time",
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
            Self::Time => Self::Size,
            Self::Size => Self::Name,
            Self::Name => Self::Time,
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
pub(crate) const SCOPE_RESTART_NOTICE: &str = "Restart Pirsa to apply file-index scope changes.";
/// Number of rows in the Settings → Maintenance most-used list.
pub(crate) const SETTINGS_USAGE_LIMIT: usize = 10;
/// How many calculations are remembered for the history list.
pub(crate) const CALC_HISTORY_LIMIT: usize = 50;

/// How often the UI polls the index worker while a build is running.
pub(crate) const INDEX_TICK_INTERVAL: Duration = Duration::from_millis(400);
/// Bounded wait for the index worker to flush and exit during graceful quit.
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// Consecutive ticks without heartbeat before a build is treated as stalled.
pub(crate) const INDEX_TICK_STALL_LIMIT: u32 = 150;

/// Graceful-quit phase so shutdown work runs once and Exit is emitted once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum QuitState {
    #[default]
    Running,
    /// Quit was requested; waiting for the index worker to flush and stop.
    DrainingIndex,
    /// The index worker stopped; waiting for in-flight writes to finish.
    DrainingWrites,
    /// `Effect::Exit` was emitted; further quit requests are no-ops.
    Exiting,
}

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
    AnimationsChanged(bool),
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
