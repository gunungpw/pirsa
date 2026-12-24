//! Launcher state and UI-independent update logic.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use pirsa_calc::{CalcOutcome, CalcResult, Calculator};
use pirsa_config::search_scope::{IndexStatus, SearchScope};
use pirsa_config::settings::{FontChoice, Settings};
use pirsa_config::util;
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::results::ResultRow;
use pirsa_core::search;
use pirsa_core::{AppEntry, HotkeyStatus, ScanResult};
use pirsa_index::IndexHandle;
use pirsa_platform as platform;
use pirsa_rank::frecency::{self, FrecencyConfig, UsageStats};
use pirsa_rank::ids::ItemId;
use pirsa_store::EntryMeta;

pub use Mode as LauncherMode;
pub use state::{
    CalculatorState, ClipboardState, FileSearchState, Launcher, PersistState, SettingsUiState,
};
pub use types::{
    AppAction, ClipboardEntry, Effect, FileFilter, FileSortKey, Mode, SettingsAction,
    SettingsCategory, Task, UsageRow, WindowId,
};

pub use pirsa_config::settings::{CornerRadius, ThemeChoice};
pub(crate) use settings::top_usage_rows;
pub(crate) use state::{BareIndex, PersistPaths, unique_temp_path};
pub(crate) use types::{
    CALC_HISTORY_LIMIT, CLIPBOARD_MAX_TEXT_BYTES, INDEX_TICK_INTERVAL, INDEX_TICK_STALL_LIMIT,
    QuitState, SCOPE_RESTART_NOTICE, SETTINGS_USAGE_LIMIT, SHUTDOWN_TIMEOUT,
};
pub use types::{CLIPBOARD_LIMIT, CLIPBOARD_PREVIEW_MAX_CHARS};

#[allow(missing_debug_implementations)]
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
            app_index: search::AppIndex::default(),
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
            persist_paths: persist,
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
pub(crate) mod state;
pub(crate) mod types;
#[cfg(test)]
mod tests {
    mod calculator;
    mod clipboard;
    mod files;
    mod search;
    mod settings;
    mod window;
}
mod unicode;
mod window;
