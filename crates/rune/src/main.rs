//! Pirsa launcher on the Rune UI framework.
//!
//! Layout: search row, divider, error/warning banners, per-mode
//! body (section label / filter bar / calculator band + history),
//! results viewport, and footer hints. All five modes (app search,
//! files, calculator, clipboard, Unicode symbols) are wired to the
//! real framework-free `pirsa` state machine.
//!
//! Host architecture: `Launcher::update` returns a `Task` of
//! `Effect`s; `Perform` futures run on a shared tokio runtime and
//! their `Message` completions return through a channel that Rune's
//! `poll` drains. Keyboard input dispatches `AppAction`s, including
//! the settings-configured chords. Clipboard capture polls the
//! Win32 sequence number in `poll` and reads through Rune's
//! clipboard API, skipping excluded/paused captures.
//!
//! The settings window (`settings.rs`) is a shared secondary
//! window over the same state: appearance (theme previews,
//! corner radius, fonts), keybinding recording, file-search
//! scope lists, and maintenance, dispatching `SettingsAction`s.
//!
//! Activation uses Rune's native APIs (`activation.rs`): system tray
//! (`rune::Tray`, `assets/icon.png`), global shortcuts
//! (`AppHandle::register_shortcut`, rebindable from Settings through
//! the same `HotkeyChangeFinished` path), and single-instance
//! (`rune::single_instance`). The launcher starts hidden unless
//! `--show` is passed (or headless tooling is active); the toggle
//! hotkey/tray shows it, losing focus or Escape hides it, and Quit
//! drains and exits.
//!
//! Font settings are applied live: the app font through Rune's
//! `Tx::set_font_families`, custom local families through off-thread
//! loading + `Tx::add_font`, and the app-name/category fonts through
//! `Family::Named` on their text elements.
//!
//! Icons are the bundled Material SVGs rasterized via Rune's
//! `ImageCache` and tinted per theme, result lists use Rune's
//! content-aware scroll edge fades, and clipboard writes go through
//! the pending-write queue in `poll`.
//!
//! `cargo run -p pirsa-rune` starts in the tray (`-- --show` opens
//! immediately); `-- --snap pirsa-rune.png --scene demo` (also
//! `files`, `calculator`, `clipboard`, `settings`) renders headlessly.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pirsa::app::{
    AppAction, Effect, FileFilter, FileSortKey, Launcher, Message, Mode, SettingsAction, Task,
    UnicodeSymbol, WindowId,
};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
use pirsa_core::model::{AppEntry, HotkeyStatus, LaunchTarget, ScanResult};
use pirsa_core::results::ResultRow;
use pirsa_rank::ids::file_item_id_from_display;
use pirsa_store::EntryMeta;
use rune::{
    Align, App, AppHandle, AppSpec, Color, Cx, El, Family, GrowthSpec, Key, KeyEvent, ResizeAnchor,
    ScrollSpec, Shortcut, Spring, TextEdit, TextStyle, Tray, Tx, Waker, WindowHandle,
    WindowOptions, col, el, row, text, text_input,
};

/// Native HWND behind a Rune window handle (Windows only; other platforms
/// fall back to Rune's own centring).
fn hwnd_of(window: &WindowHandle) -> Option<isize> {
    window
        .with_raw_handle(|raw| match raw.as_raw() {
            rune::raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Centers a Rune window on the monitor under the foreground window
/// (Pirsa's rule), falling back to Rune's `center` elsewhere.
fn center_window(window: &WindowHandle) {
    if let Some(hwnd) = hwnd_of(window) {
        let _ = pirsa_platform::window::center(hwnd);
    } else {
        window.center();
    }
}

mod activation;
mod icons;
mod settings;

/// Result-row geometry (32 + 1 gap). Calculator history rows are taller.
const ROW_H: f32 = 32.0;
const ROW_GAP: f32 = 1.0;
const CALC_ROW_H: f32 = 40.0;
/// Approximate viewport height for scroll-keeping (Rune layout reads
/// are not plumbed here yet).
const VIEW_H: f32 = 300.0;
const PAGE_ROWS: i32 = 10;

/// How long an empty Files search waits before showing “No files
/// match”, so fast typing never flashes the hint between keystrokes.
const FILE_EMPTY_HINT_DELAY: Duration = Duration::from_millis(250);

const SEARCH_WINDOW: (f32, f32) = (780.0, 480.0);
const FILES_WINDOW: (f32, f32) = (1500.0, 820.0);
const CALC_WINDOW: (f32, f32) = (780.0, 560.0);

/// Shared tokio runtime for `Effect::Perform` futures.
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn runtime() -> &'static tokio::runtime::Handle {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("pirsa-ui")
                .build()
                .expect("could not start the UI runtime")
        })
        .handle()
}

/// The shell palette, sourced from the per-theme data
/// (`ThemeChoice::palette_hex`:
/// background, foreground, muted, border, accent, secondary,
/// danger, warning, success) so every bundled theme matches.
#[derive(Clone, Copy)]
struct Palette {
    background: Color,
    foreground: Color,
    muted: Color,
    border: Color,
    accent: Color,
    secondary: Color,
    danger: Color,
    warning: Color,
    success: Color,
    /// Component radius tiers derived from the CornerRadius preset.
    radius_sm: f32,
    radius_md: f32,
    radius_lg: f32,
    radius_full: f32,
}

impl Palette {
    fn new(theme: ThemeChoice, corner_radius: CornerRadius) -> Self {
        let p = theme.palette_hex();
        // Decode the sRGB hex triples straight to Rune's linear Color
        // (no per-color format!/parse allocation in the theme grid).
        let color = |hex: u32| Color {
            r: rune::color::srgb_decode(((hex >> 16) & 0xff) as f32 / 255.0),
            g: rune::color::srgb_decode(((hex >> 8) & 0xff) as f32 / 255.0),
            b: rune::color::srgb_decode((hex & 0xff) as f32 / 255.0),
            a: 1.0,
        };
        Self {
            background: color(p[0]),
            foreground: color(p[1]),
            muted: color(p[2]),
            border: color(p[3]),
            accent: color(p[4]),
            secondary: color(p[5]),
            danger: color(p[6]),
            warning: color(p[7]),
            success: color(p[8]),
            radius_sm: corner_radius.radius() / 2.0,
            radius_md: corner_radius.radius(),
            radius_lg: corner_radius.radius_lg(),
            radius_full: if corner_radius == CornerRadius::Square {
                0.0
            } else {
                9999.0
            },
        }
    }
}

/// A text field mirrored into the state machine (search query,
/// settings drafts): edits queue as `pending`, `poll` dispatches
/// them, and external changes rewrite the field when no edit is
/// mid-flight (`synced` tracks the last text both sides agreed on).
#[derive(Default)]
struct SyncedField {
    edit: TextEdit,
    pending: Option<String>,
    synced: String,
}

impl SyncedField {
    fn edit(&self) -> &TextEdit {
        &self.edit
    }

    #[cfg(test)]
    fn edit_mut(&mut self) -> &mut TextEdit {
        &mut self.edit
    }

    /// `on_edit` handler body: stash the pending text, hand back the edit.
    fn on_edit(&mut self) -> &mut TextEdit {
        self.pending = Some(self.edit.text.clone());
        &mut self.edit
    }

    /// Replaces the field text outright (scene/test setup, clear).
    fn set(&mut self, text: &str) {
        self.edit = TextEdit::new(text.to_owned());
        self.pending = None;
        self.synced.replace_range(.., text);
    }

    fn clear(&mut self) {
        self.edit = TextEdit::default();
        self.pending = None;
        self.synced.clear();
    }

    /// Takes a queued edit that differs from `current` (the state
    /// machine's text), recording it as synced for the caller to apply.
    fn take_pending(&mut self, current: &str) -> Option<String> {
        let text = self.pending.take()?;
        if text == current {
            return None;
        }
        self.synced.clone_from(&text);
        Some(text)
    }

    /// Mirrors an external change (`current`) into the field when no
    /// edit is mid-flight. Returns true when the field was rewritten.
    fn sync_from(&mut self, current: &str) -> bool {
        if self.pending.is_some() || current == self.synced {
            return false;
        }
        self.synced.replace_range(.., current);
        self.edit = TextEdit::new(self.synced.clone());
        true
    }
}

// Independent one-shot flags (focus/close pending, exited);
// grouping them into an enum would obscure independent transitions.
#[allow(clippy::struct_excessive_bools)]
struct State {
    launcher: Launcher,
    /// The search field's text; mirrored into the launcher on edit.
    query: SyncedField,
    /// Completions from `Effect::Perform` futures on `runtime()`.
    completions: Receiver<Message>,
    sender: Sender<Message>,
    /// Set by `setup`; invoked from worker threads so `poll` drains.
    waker: Option<Waker>,
    /// Boot task held until `setup` so spawns can wake the loop.
    boot_task: Option<Task>,
    /// Text an `Effect::Clipboard` asked us to write; `poll` owns
    /// the `Tx` needed to perform and record the own-write.
    pending_clipboard: Option<String>,
    /// Last Win32 clipboard sequence handed to the state machine.
    clipboard_sequence: u32,
    /// An `Effect::FocusInput` arrived outside a frame handler.
    want_focus: bool,
    /// `Effect::Exit` or window-close arrived; `poll` quits.
    exited: bool,
    /// Last scroll offset requested for the results viewport.
    scroll_top: f32,
    /// Mode the window was last sized for.
    sized_mode: Option<Mode>,
    /// Settings-window draft fields (file-search pane), mirrored
    /// into the launcher's settings-ui drafts on edit.
    exclude_input: SyncedField,
    dot_input: SyncedField,
    /// An `Effect::OpenSettingsWindow` arrived; `poll` opens/focuses.
    pending_open_settings: Option<WindowId>,
    /// Settings `CloseWindow` / close-batch arrived.
    pending_close_settings: bool,
    pending_focus_settings: bool,
    /// Live settings-window handle, filled by the spec's `on_created`
    /// and cleared by its `on_close`.
    settings_handle: Arc<Mutex<Option<WindowHandle>>>,
    /// Thread-safe handle to this app for tray callbacks and window
    /// show/hide (absent in headless unit tests).
    app_handle: Option<AppHandle<State>>,
    /// System tray icon, kept alive for the process lifetime.
    tray: Option<Tray>,
    /// Rune global shortcut registrations keyed by action.
    shortcut_ids: HashMap<BindingAction, activation::ShortcutRegistration>,
    /// One-shot initial shortcut/tray wiring in `ensure_activation`.
    activation_ready: bool,
    /// Whether the launcher window started visible (`--show` or
    /// headless tooling); otherwise it starts hidden and shows if
    /// the toggle hotkey could not be registered.
    show_on_start: bool,
    /// App font family currently applied to Rune's sans slot, so a
    /// settings change is pushed only when it actually changes.
    applied_sans_font: Option<String>,
    /// Custom local font families already requested (loading or
    /// loaded), so each family's files are read at most once.
    font_attempts: HashSet<String>,
    /// WindowId of the currently open settings window. The state
    /// machine clears its own copy before emitting `CloseWindow`, so
    /// this id is what routes that effect to the settings window.
    settings_window_id: Option<WindowId>,
    /// Launcher window was hidden to sit behind Settings; re-show it
    /// when Settings closes. State-machine visibility/mode are not
    /// touched (the shell's focus-loss guard keeps them alive).
    launcher_hidden_for_settings: bool,
    /// Files no-match hint delay: query it was last armed for, the
    /// deadline, and whether the hint may show yet.
    file_hint_query: String,
    file_hint_deadline: Option<Instant>,
    file_hint_ready: bool,
    /// Bumped whenever a message/settings action may change the row
    /// list (not on pure selection navigation); feeds
    /// `virtual_rows_version` so huge file lists skip per-row key
    /// checks when nothing about the rows changed.
    row_list_version: u64,
}

impl State {
    /// Placeholder init for `AppSpec`; `main` overrides it with
    /// `App::init` so the state receives the app handle.
    fn boot_placeholder() -> Self {
        Self::boot_with(None)
    }

    /// Shared constructor: production/test boots differ only in the
    /// launcher, its boot task, app handle, tray, and start visibility.
    fn bare(
        launcher: Launcher,
        boot_task: Option<Task>,
        app_handle: Option<AppHandle<State>>,
        tray: Option<Tray>,
        activation_ready: bool,
        show_on_start: bool,
    ) -> Self {
        let (sender, completions) = channel();
        Self {
            launcher,
            query: SyncedField::default(),
            completions,
            sender,
            waker: None,
            boot_task,
            pending_clipboard: None,
            clipboard_sequence: pirsa_platform::clipboard::sequence(),
            want_focus: false,
            exited: false,
            scroll_top: 0.0,
            sized_mode: None,
            exclude_input: SyncedField::default(),
            dot_input: SyncedField::default(),
            pending_open_settings: None,
            pending_close_settings: false,
            pending_focus_settings: false,
            settings_handle: Arc::new(Mutex::new(None)),
            app_handle,
            tray,
            shortcut_ids: HashMap::new(),
            activation_ready,
            show_on_start,
            applied_sans_font: None,
            font_attempts: HashSet::new(),
            settings_window_id: None,
            launcher_hidden_for_settings: false,
            file_hint_query: String::new(),
            file_hint_deadline: None,
            file_hint_ready: true,
            row_list_version: 0,
        }
    }

    /// Production boot: real settings/scope, real index worker,
    /// real app scan (all as launcher tasks once `setup` runs),
    /// plus the Rune tray icon when running interactively.
    fn boot_with(app_handle: Option<AppHandle<State>>) -> Self {
        let (settings, scope) = pirsa_config::load_settings_and_scope();
        let toggle_tooltip = format!(
            "Pirsa — {}",
            settings
                .binding(BindingAction::ToggleLauncher)
                .cloned()
                .or_else(|| BindingAction::ToggleLauncher.default_chord())
                .map_or_else(String::new, |chord| chord.label())
        );
        let (launcher, task) = Launcher::boot_with_scope(settings, scope);
        let show_on_start = pirsa_platform::start_visible();
        let tray = app_handle
            .clone()
            .filter(|_| !activation::headless_tooling())
            .and_then(|handle| activation::start_tray(handle, toggle_tooltip));
        Self::bare(launcher, Some(task), app_handle, tray, false, show_on_start)
    }

    /// Test boot: detached index, temp persistence, no tasks.
    #[cfg(test)]
    fn for_test() -> Self {
        Self::bare(
            Launcher::empty(Settings::default()),
            None,
            None,
            None,
            true,
            true,
        )
    }

    /// Loads a custom local font family off the UI thread and
    /// registers its bytes with Rune when they arrive.
    fn ensure_custom_font(&mut self, family: &'static str) {
        if self.font_attempts.contains(family) {
            return;
        }
        let Some(handle) = self.app_handle.clone() else {
            return;
        };
        self.font_attempts.insert(family.to_owned());
        let family_name = family.to_owned();
        let spawn = std::thread::Builder::new()
            .name("pirsa-fonts".to_owned())
            .spawn(move || {
                let files = pirsa_platform::local_fonts().files_for_family(&family_name);
                handle.update(move |state, tx| {
                    for bytes in files {
                        let _ = tx.add_font(bytes);
                    }
                    // The custom face may have been requested before its
                    // bytes landed; re-apply so Rune resolves the family.
                    state.applied_sans_font = None;
                    let _ = state.apply_font_change(tx);
                });
            });
        if let Err(error) = spawn {
            pirsa_config::util::log(format!("could not start the font loader: {error}"));
        }
    }

    /// Applies the configured app font and loads any custom local
    /// families; returns true when the app font changed.
    fn apply_font_change(&mut self, tx: &mut Tx) -> bool {
        let (font, app_name_font, category_font) = {
            let settings = self.launcher.settings();
            (
                settings.font,
                settings.app_name_font,
                settings.category_font,
            )
        };
        for choice in [font, app_name_font, category_font] {
            if let FontChoice::Custom { family, .. } = choice {
                self.ensure_custom_font(family);
            }
        }
        let sans = font.name();
        if self.applied_sans_font.as_deref() == Some(sans) {
            return false;
        }
        tx.set_font_families(sans, "ui-monospace");
        self.applied_sans_font = Some(sans.to_owned());
        true
    }

    fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
        if let Some(task) = self.boot_task.take() {
            self.execute(task);
        }
    }

    /// Feed one message to the state machine and host its effects.
    fn apply(&mut self, message: Message) {
        if !matches!(&message, Message::Ui(AppAction::Navigate(_))) {
            self.row_list_version = self.row_list_version.wrapping_add(1);
        }
        let task = self.launcher.update(message);
        self.refresh_file_hint_timer();
        self.execute(task);
    }

    /// Arms the Files no-match hint delay whenever the Files query
    /// changes: the hint stays hidden until the query is quiet for
    /// `FILE_EMPTY_HINT_DELAY`, preventing flicker while typing fast.
    fn refresh_file_hint_timer(&mut self) {
        if self.launcher.mode() != Mode::Files {
            self.file_hint_query.clear();
            self.file_hint_deadline = None;
            self.file_hint_ready = true;
            return;
        }
        let query = self.launcher.query().to_owned();
        if query == self.file_hint_query {
            return;
        }
        self.file_hint_query.clone_from(&query);
        if query.trim().is_empty() {
            self.file_hint_deadline = None;
            self.file_hint_ready = true;
            return;
        }
        self.file_hint_ready = false;
        self.file_hint_deadline = Some(Instant::now() + FILE_EMPTY_HINT_DELAY);
        let waker = self.waker.clone();
        runtime().spawn(async move {
            tokio::time::sleep(FILE_EMPTY_HINT_DELAY).await;
            if let Some(wake) = waker {
                wake();
            }
        });
    }

    /// Flips `file_hint_ready` once the delay has elapsed.
    fn refresh_file_hint_deadline(&mut self) -> bool {
        if let Some(deadline) = self.file_hint_deadline
            && Instant::now() >= deadline
        {
            self.file_hint_deadline = None;
            self.file_hint_ready = true;
            return true;
        }
        false
    }

    /// Hides the launcher window behind Settings (any mode). Only the
    /// native window is hidden; the state machine keeps its mode and
    /// query, and its focus-loss guard suppresses the usual Hide.
    fn hide_launcher_for_settings(&mut self) {
        if self.launcher.visible() {
            if let Some(handle) = &self.app_handle {
                handle.hide();
            }
            self.launcher_hidden_for_settings = true;
        }
    }

    /// Re-shows the launcher hidden by `hide_launcher_for_settings`
    /// when Settings closes.
    fn restore_launcher_after_settings(&mut self) {
        if self.launcher_hidden_for_settings {
            self.launcher_hidden_for_settings = false;
            if let Some(handle) = &self.app_handle {
                handle.open();
            }
        }
    }

    /// Handles one Win32 clipboard sequence change: skips excluded
    /// formats without reading and paused captures without recording.
    /// Returns true when the sequence advanced.
    fn poll_clipboard_sequence(&mut self, sequence: u32, tx: &mut Tx) -> bool {
        if sequence == self.clipboard_sequence {
            return false;
        }
        self.clipboard_sequence = sequence;
        let paused = self.launcher.settings().clipboard_paused;
        if !paused && !pirsa_platform::clipboard::excluded_from_monitoring() {
            tx.read_clipboard(move |s: &mut State, content, _tx| {
                let text = content.text().to_owned();
                s.apply(Message::ClipboardCaptured { text, sequence });
            });
        }
        true
    }

    /// Feed one settings action (settings window controls).
    fn apply_settings(&mut self, action: SettingsAction) {
        self.row_list_version = self.row_list_version.wrapping_add(1);
        let task = self.launcher.update(Message::Settings(action));
        self.execute(task);
    }

    /// Global shortcut handler: maps a bound action to the
    /// `AppAction` the chord represents.
    fn dispatch_global(&mut self, action: BindingAction) {
        let action = match action {
            BindingAction::ToggleLauncher => AppAction::ToggleLauncher,
            BindingAction::Calculator => AppAction::OpenCalculator,
            BindingAction::FileSearch => AppAction::OpenFiles,
            BindingAction::Clipboard => AppAction::OpenClipboard,
            BindingAction::Unicode => AppAction::OpenUnicode,
            _ => return,
        };
        self.apply(Message::Ui(action));
    }

    /// Registers (or rebinds) one global action through Rune's
    /// shortcut service. On conflict the previous chord is restored.
    fn rebind_shortcut(&mut self, action: BindingAction, chord: KeyChord) -> bool {
        let Some(handle) = self.app_handle.clone() else {
            return false;
        };
        let accelerator = activation::chord_to_accelerator(&chord);
        let Ok(shortcut) = accelerator.parse::<Shortcut>() else {
            pirsa_config::util::log(format!(
                "could not parse global shortcut {accelerator} for {action:?}"
            ));
            return false;
        };
        let previous = self.shortcut_ids.remove(&action);
        if let Some((_, id)) = &previous {
            let _ = handle.unregister_shortcut(*id);
        }
        match handle.register_shortcut(shortcut, activation::shortcut_handler(action)) {
            Ok(id) => {
                self.shortcut_ids.insert(action, (accelerator, id));
                if action == BindingAction::ToggleLauncher
                    && let Some(tray) = &self.tray
                {
                    tray.set_tooltip(format!("Pirsa — {}", chord.label()));
                }
                true
            }
            Err(error) => {
                pirsa_config::util::log(format!(
                    "could not register global shortcut {} for {action:?}: {error}",
                    chord.label()
                ));
                if let Some((old_accelerator, _)) = previous
                    && let Ok(old_shortcut) = old_accelerator.parse::<Shortcut>()
                    && let Ok(id) =
                        handle.register_shortcut(old_shortcut, activation::shortcut_handler(action))
                {
                    self.shortcut_ids.insert(action, (old_accelerator, id));
                }
                false
            }
        }
    }

    /// Initial global-shortcut registration (once), and the
    /// fallback show when the launcher started hidden but the
    /// toggle hotkey could not be registered.
    fn ensure_activation(&mut self) {
        if self.activation_ready {
            return;
        }
        self.activation_ready = true;
        if self.app_handle.is_none() || activation::headless_tooling() {
            return;
        }
        let settings = self.launcher.settings().clone();
        for action in [
            BindingAction::ToggleLauncher,
            BindingAction::Calculator,
            BindingAction::FileSearch,
            BindingAction::Clipboard,
            BindingAction::Unicode,
        ] {
            let chord = settings.binding(action).cloned().or_else(|| {
                (action == BindingAction::ToggleLauncher)
                    .then(|| action.default_chord())
                    .flatten()
            });
            if let Some(chord) = chord {
                self.rebind_shortcut(action, chord);
            }
        }
        if !self.show_on_start
            && !self
                .shortcut_ids
                .contains_key(&BindingAction::ToggleLauncher)
        {
            self.apply(Message::Ui(AppAction::ShowLauncher));
        }
    }

    /// Runs `Perform` futures off-thread and routes completions back
    /// through the channel; folds the rest into flags `poll` acts on.
    fn execute(&mut self, task: Task) {
        for effect in task.into_effects() {
            match effect {
                Effect::Perform(future) => {
                    let sender = self.sender.clone();
                    let waker = self.waker.clone();
                    runtime().spawn(async move {
                        let message = future.await;
                        if sender.send(message).is_ok()
                            && let Some(wake) = waker
                        {
                            wake();
                        }
                    });
                }
                Effect::Clipboard(text) => self.pending_clipboard = Some(text),
                Effect::FocusInput => self.want_focus = true,
                Effect::OpenSettingsWindow { id } => {
                    self.pending_open_settings = Some(id);
                }
                Effect::CloseWindow(id) => {
                    if self.settings_window_id == Some(id)
                        || self.launcher.settings_ui().window() == Some(id)
                    {
                        self.pending_close_settings = true;
                    } else if let Some(handle) = &self.app_handle {
                        handle.hide();
                    }
                }
                Effect::FocusWindow(id) => {
                    if self.settings_window_id == Some(id)
                        || self.launcher.settings_ui().window() == Some(id)
                    {
                        self.pending_focus_settings = true;
                    } else if let Some(handle) = &self.app_handle {
                        handle.open();
                    }
                }
                Effect::OpenLauncherWindow { visible, .. } | Effect::SetWindowMode(_, visible) => {
                    if visible {
                        // Shown by toggle/tray/show: no longer hidden
                        // behind Settings.
                        self.launcher_hidden_for_settings = false;
                    }
                    if let Some(hwnd) = self.launcher.hwnd() {
                        if visible {
                            pirsa_platform::window::show(hwnd);
                        } else {
                            pirsa_platform::window::hide(hwnd);
                        }
                    }
                    if let Some(handle) = &self.app_handle {
                        if visible {
                            handle.open();
                        } else {
                            handle.hide();
                        }
                    }
                }
                Effect::Exit => self.exited = true,
                Effect::RegisterHotkey { action, chord } => {
                    let status = if self.rebind_shortcut(action, chord.clone()) {
                        HotkeyStatus::Ready
                    } else {
                        HotkeyStatus::Unavailable
                    };
                    self.apply(Message::HotkeyChangeFinished {
                        action,
                        chord,
                        status,
                    });
                }
            }
        }
    }

    /// Drain finished `Perform` futures into the state machine.
    fn drain_completions(&mut self) -> bool {
        let mut pending = Vec::new();
        while let Ok(message) = self.completions.try_recv() {
            pending.push(message);
        }
        let changed = !pending.is_empty();
        for message in pending {
            self.apply(message);
        }
        changed
    }
}

fn setup(s: &mut State, waker: Waker) {
    s.attach(waker);
}

/// Runs at frame start: async completions, query edits queued by
/// the text field, external query sync, clipboard capture/write,
/// deferred focus, per-mode window sizing, and quit requests.
fn poll(s: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain_completions();
    changed = s.apply_font_change(tx) || changed;

    if !s.activation_ready {
        s.ensure_activation();
        changed = true;
    }

    // Search query + settings drafts: dispatch queued edits, then
    // mirror external changes (clear, mode switch, draft reset) in.
    if let Some(query) = s.query.take_pending(s.launcher.query()) {
        s.apply(Message::Ui(AppAction::QueryChanged(query)));
        changed = true;
    }
    changed = s.query.sync_from(s.launcher.query()) || changed;
    changed = s.refresh_file_hint_deadline() || changed;

    if let Some(text) = s
        .exclude_input
        .take_pending(s.launcher.settings_ui().exclude_draft())
    {
        s.apply_settings(SettingsAction::ExcludeDraftChanged(text));
        changed = true;
    }
    if let Some(text) = s
        .dot_input
        .take_pending(s.launcher.settings_ui().dot_name_draft())
    {
        s.apply_settings(SettingsAction::DotNameDraftChanged(text));
        changed = true;
    }
    changed = s
        .exclude_input
        .sync_from(s.launcher.settings_ui().exclude_draft())
        || changed;
    changed = s
        .dot_input
        .sync_from(s.launcher.settings_ui().dot_name_draft())
        || changed;

    changed = poll_settings_window(s, tx) || changed;

    // Clipboard capture: watch the Win32 sequence (the watcher thread
    // wakes `poll` while hidden too), then read via Rune's clipboard
    // callback. Excluded formats are skipped without reading; paused
    // skips recording but still advances past the copy.
    let sequence = pirsa_platform::clipboard::sequence();
    changed = s.poll_clipboard_sequence(sequence, tx) || changed;

    if let Some(text) = s.pending_clipboard.take() {
        tx.copy(text);
        // Record the sequence our own write produced so the capture
        // above ignores the echo.
        let sequence = pirsa_platform::clipboard::sequence();
        s.clipboard_sequence = sequence;
        s.launcher.record_clipboard_own_write(sequence);
        changed = true;
    }

    if s.want_focus {
        s.want_focus = false;
        tx.focus("query", false);
        changed = true;
    }

    let mode = s.launcher.mode();
    if s.sized_mode != Some(mode) {
        s.sized_mode = Some(mode);
        tx.resize_window(match mode {
            Mode::Files => FILES_WINDOW,
            Mode::Calculator => CALC_WINDOW,
            Mode::Search | Mode::Clipboard | Mode::Unicode => SEARCH_WINDOW,
        });
        changed = true;
    }

    if s.exited {
        tx.quit();
    }

    changed
}

/// Settings-window lifecycle (shared secondary window): open or
/// focus on request, close on request. Returns true on any change.
fn poll_settings_window(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;

    if let Some(id) = s.pending_open_settings.take() {
        s.hide_launcher_for_settings();
        let already_open = s.settings_handle.lock().is_ok_and(|slot| slot.is_some());
        if already_open {
            if let Ok(slot) = s.settings_handle.lock()
                && let Some(handle) = slot.as_ref()
            {
                center_window(handle);
                handle.focus();
            }
        } else {
            tx.open_shared_window(settings::spec(s.settings_handle.clone()));
            s.settings_window_id = Some(id);
            s.exclude_input
                .set(s.launcher.settings_ui().exclude_draft());
            s.dot_input.set(s.launcher.settings_ui().dot_name_draft());
            s.apply(Message::SettingsOpened(id));
        }
        changed = true;
    }
    if s.pending_close_settings {
        s.pending_close_settings = false;
        if let Ok(slot) = s.settings_handle.lock()
            && let Some(handle) = slot.as_ref()
        {
            handle.close();
        }
        s.restore_launcher_after_settings();
        changed = true;
    }
    if s.pending_focus_settings {
        s.pending_focus_settings = false;
        if let Ok(slot) = s.settings_handle.lock()
            && let Some(handle) = slot.as_ref()
        {
            center_window(handle);
            handle.focus();
        }
    }

    changed
}

/// Keep the selected row (or calculator history entry) in view.
fn scroll_selected(s: &mut State, tx: &mut Tx) {
    let (index, row_h) = match s.launcher.mode() {
        Mode::Calculator => (
            s.launcher.calculator().history_selected().unwrap_or(0),
            CALC_ROW_H,
        ),
        _ => (s.launcher.selected(), ROW_H),
    };
    let top = index as f32 * (row_h + ROW_GAP);
    let bottom = top + row_h;
    let to = if top < s.scroll_top {
        top
    } else if bottom > s.scroll_top + VIEW_H {
        bottom - VIEW_H
    } else {
        return;
    };
    s.scroll_top = to;
    tx.scroll_to_with("results", 0.0, to, Spring::new(0.18, 0.0));
}

/// The settings-configured launcher-local bindings (global chords —
/// Calculator,
/// clipboard global, toggle — go through Rune's shortcut service).
fn configured_action(s: &State, e: &KeyEvent, key_name: Option<&str>) -> Option<AppAction> {
    const BINDINGS: [(BindingAction, AppAction); 8] = [
        (BindingAction::FileSearch, AppAction::OpenFiles),
        (BindingAction::Clipboard, AppAction::ToggleClipboard),
        (BindingAction::Unicode, AppAction::OpenUnicode),
        (BindingAction::Settings, AppAction::OpenSettings),
        (BindingAction::Quit, AppAction::Quit),
        (BindingAction::Refresh, AppAction::Refresh),
        (BindingAction::NextFileFilter, AppAction::NextFileFilter),
        (BindingAction::PrevFileFilter, AppAction::PrevFileFilter),
    ];

    let key_name = key_name?;
    let settings = s.launcher.settings();
    BINDINGS.iter().find_map(|(binding, action)| {
        if let Some(chord) = settings.binding(*binding) {
            return matches_chord(e, chord, key_name).then(|| action.clone());
        }
        let default = binding.default_chord()?;
        matches_chord(e, &default, key_name).then(|| action.clone())
    })
}

/// Canonical lowercase key name for chord comparison. Borrowed whenever
/// the text is already lowercase (the common keystroke case), so a key
/// event allocates nothing unless its text actually needs lowercasing.
fn event_key_name(e: &KeyEvent) -> Option<Cow<'_, str>> {
    let name = match &e.key {
        Key::Text(text) if text == " " => Cow::Borrowed("space"),
        Key::Text(text) if text.chars().any(char::is_uppercase) => Cow::Owned(text.to_lowercase()),
        Key::Text(text) => Cow::Borrowed(text.as_str()),
        Key::Command(' ') => Cow::Borrowed("space"),
        Key::Command(ch) => Cow::Owned(ch.to_string()),
        Key::Enter => Cow::Borrowed("enter"),
        Key::Escape => Cow::Borrowed("escape"),
        Key::Delete => Cow::Borrowed("delete"),
        Key::Backspace => Cow::Borrowed("backspace"),
        Key::Tab => Cow::Borrowed("tab"),
        Key::PageUp => Cow::Borrowed("pageup"),
        Key::PageDown => Cow::Borrowed("pagedown"),
        Key::Home => Cow::Borrowed("home"),
        Key::End => Cow::Borrowed("end"),
        Key::Function(n) => Cow::Owned(format!("f{n}")),
        _ => return None,
    };
    Some(name)
}

/// Compares a chord's key against the canonical event name. The chord key
/// is lowercased on the fly instead of allocating a second string per
/// binding checked.
fn matches_chord(e: &KeyEvent, chord: &KeyChord, key_name: &str) -> bool {
    // On Windows Rune reports Ctrl both as `mods.ctrl`/`mods.cmd`
    // and as `Key::Command(ch)` for shortcut letters.
    let ctrl = e.mods.ctrl || e.mods.cmd || matches!(e.key, Key::Command(_));
    chord
        .key
        .chars()
        .flat_map(char::to_lowercase)
        .eq(key_name.chars())
        && chord.ctrl == ctrl
        && chord.alt == e.mods.alt
        && (!chord.shift || e.mods.shift)
        && chord.logo == e.mods.logo
}

/// Capture-phase keys on the root element: runs even while the
/// search field is focused (and is skipped during IME composition,
/// so Enter still commits a preedit), then consumes the key.
fn on_key_preview(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let ctrl = e.mods.ctrl || e.mods.cmd || matches!(e.key, Key::Command(_));

    // Ctrl+Enter reveals the selected file (hard bind).
    if ctrl && !e.mods.alt && e.key == Key::Enter {
        s.apply(Message::Ui(AppAction::RevealSelected));
        scroll_selected(s, tx);
        return true;
    }

    // Computed once per key event and shared by every chord check below;
    // ordinary typing then allocates nothing here.
    let key_name = event_key_name(e);

    if let Some(action) = configured_action(s, e, key_name.as_deref()) {
        // Cycling the Files filter is a tab switch: snap it like a tab
        // click instead of exit-fading the removed rows.
        if matches!(
            action,
            AppAction::NextFileFilter | AppAction::PrevFileFilter
        ) {
            tx.instant();
        }
        s.apply(Message::Ui(action));
        scroll_selected(s, tx);
        return true;
    }

    // Ctrl+S cycles the Files sort column; Ctrl+Shift+S flips its
    // direction (hard bind, like Ctrl+Enter reveal).
    if ctrl && !e.mods.alt && s.launcher.mode() == Mode::Files && key_name.as_deref() == Some("s") {
        s.apply(Message::Ui(AppAction::CycleFileSort { flip: e.mods.shift }));
        return true;
    }

    // Ctrl+1..9, Ctrl+0, Ctrl+-, Ctrl+= activate rows 1..12.
    if ctrl && !e.mods.alt {
        let number = match key_name.as_deref() {
            Some("1") => Some(1),
            Some("2") => Some(2),
            Some("3") => Some(3),
            Some("4") => Some(4),
            Some("5") => Some(5),
            Some("6") => Some(6),
            Some("7") => Some(7),
            Some("8") => Some(8),
            Some("9") => Some(9),
            Some("0") => Some(10),
            Some("-") => Some(11),
            Some("=") => Some(12),
            _ => None,
        };
        if let Some(number) = number {
            s.apply(Message::Ui(AppAction::ActivateNumber(number)));
            return true;
        }
    }

    let action = match e.key {
        Key::Down => AppAction::Navigate(1),
        Key::Up => AppAction::Navigate(-1),
        Key::PageDown => AppAction::Navigate(PAGE_ROWS),
        Key::PageUp => AppAction::Navigate(-PAGE_ROWS),
        Key::Home => AppAction::Navigate(-1_000_000),
        Key::End => AppAction::Navigate(1_000_000),
        Key::Enter => AppAction::ActivateSelected,
        Key::Escape => AppAction::Hide,
        Key::Delete => AppAction::DeleteClipboardSelected,
        _ => return false,
    };
    s.apply(Message::Ui(action));
    scroll_selected(s, tx);
    true
}

fn small(dim: f32) -> TextStyle {
    TextStyle::new(dim, 400.0)
}

/// Hover and press fill feedback for a control with resting fill `rest`:
/// a translucent foreground wash for unfilled controls, or a blend of
/// `rest` toward the foreground (10% hover, 20% pressed) when filled.
fn hover_press(el: El, rest: Color, palette: Palette) -> El {
    if rest.a <= 0.0 {
        el.hover_fill(palette.foreground.alpha(0.10))
            .press_fill(palette.foreground.alpha(0.20))
    } else {
        el.hover_fill(rest.mix(palette.foreground, 0.10))
            .press_fill(rest.mix(palette.foreground, 0.20))
    }
}

/// One keycap: small raised surface, bordered, muted edge.
fn kbd_chip(label: &str, palette: Palette) -> El {
    el().h(22.0)
        .px(6.0)
        .radius(palette.radius_md)
        .fill(palette.secondary)
        .border(1.0, palette.muted.alpha(0.45))
        .items_center()
        .justify_center()
        .child(
            text(label.to_owned())
                .font(small(11.0))
                .color(palette.foreground),
        )
}

/// A key combination as adjacent keycaps with no "+" separators.
fn kbd_combo(label: &str, palette: Palette) -> El {
    let mut combo = row().items_center().gap(4.0);
    for part in label.split('+').filter(|part| !part.is_empty()) {
        combo = combo.child(kbd_chip(part, palette));
    }
    combo
}

/// One clickable footer hint: shortcut keycaps plus label.
fn footer_hint(
    palette: Palette,
    label: &str,
    color: Color,
    shortcut: Option<String>,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut hint = hover_press(
        row()
            .items_center()
            .gap(4.0)
            .px(4.0)
            .py(4.0)
            .radius(palette.radius_sm)
            .on_press(on_press),
        Color::TRANSPARENT,
        palette,
    );
    if let Some(shortcut) = shortcut {
        hint = hint.child(kbd_combo(&shortcut, palette));
    }
    hint.child(text(label.to_owned()).font(small(12.0)).color(color))
}

/// Row shell shared by every result list: 32px row with striped odd
/// rows and the selected accent-bar highlight.
fn result_row(
    palette: Palette,
    position: usize,
    selected: bool,
    key: String,
    label: String,
    on_press: impl Fn(&mut State) + 'static,
    build: impl FnOnce(El) -> El,
) -> El {
    let mut base = el()
        .key(key)
        .label(label)
        .w_full()
        .h(ROW_H)
        .px(16.0)
        .items_center()
        .on_press(on_press);
    if selected {
        base = base
            .fill(palette.border)
            .border_sides([0.0, 0.0, 0.0, 3.0], palette.accent);
        base = hover_press(base, palette.border, palette);
    } else if position % 2 == 1 {
        let rest = palette.secondary.alpha(0.35);
        base = hover_press(base.fill(rest), rest, palette);
    } else {
        base = hover_press(base, Color::TRANSPARENT, palette);
    }
    build(base)
}

fn app_row(s: &State, palette: Palette, position: usize, app: &AppEntry) -> El {
    let selected = position == s.launcher.selected();
    let name_style = TextStyle::new(14.0, 400.0)
        .family(Family::Named(s.launcher.settings().app_name_font.name()));
    let action_key = app.search_key().to_owned();
    result_row(
        palette,
        position,
        selected,
        format!("app-{}", app.search_key()),
        app.name().to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::Activate(action_key.clone())));
        },
        |row| {
            row.child(
                text(app.name().to_owned())
                    .font(name_style)
                    .color(palette.foreground)
                    .grow(1.0)
                    .truncate(),
            )
            .child(
                text(entry_kind(app.target()))
                    .font(small(12.0))
                    .color(palette.muted),
            )
        },
    )
}

fn entry_kind(target: &LaunchTarget) -> &'static str {
    match target {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}

fn file_row(
    palette: Palette,
    position: usize,
    selected: bool,
    file: &EntryMeta,
    font_size: f32,
) -> El {
    let path = file_parent_label(file.path());
    let extension = file_extension_label(file);
    let size = if file.is_dir {
        "—".to_owned()
    } else {
        format_file_size(file.size)
    };
    let modified = pirsa_platform::local_date(file.mtime);
    let action_path = file.path().to_path_buf();
    let secondary_size = (font_size - 2.0).max(9.0);
    result_row(
        palette,
        position,
        selected,
        format!("file-{}", file.path_key()),
        file.name.clone(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::ActivateFile(action_path.clone())));
        },
        |row| {
            row.gap(12.0)
                .child(file_ext_badge(&extension, file.is_dir, selected, palette))
                .child(
                    text(file.name.clone())
                        .font(small(font_size))
                        .color(palette.foreground)
                        .w(420.0)
                        .truncate(),
                )
                .child(
                    text(path)
                        .font(small(secondary_size))
                        .color(palette.muted)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(size)
                        .font(small(11.5))
                        .color(palette.muted)
                        .w(74.0)
                        .align(Align::End),
                )
                .child(
                    text(modified)
                        .font(small(11.5))
                        .color(palette.muted)
                        .w(96.0)
                        .align(Align::End),
                )
        },
    )
}

/// Uppercase extension shown in the row's right-aligned badge; folders
/// get `DIR`, and extensions longer than five letters fall back to
/// `FILE` like extensionless files.
fn file_extension_label(file: &EntryMeta) -> String {
    if file.is_dir {
        return "DIR".to_owned();
    }
    match file.extension().filter(|extension| !extension.is_empty()) {
        Some(extension) if extension.chars().count() <= 5 => extension.to_ascii_uppercase(),
        Some(_) | None => "FILE".to_owned(),
    }
}

fn file_ext_badge(label: &str, is_dir: bool, selected: bool, palette: Palette) -> El {
    let (fg, bg, border) = if is_dir {
        (palette.muted, palette.secondary, palette.border)
    } else if selected {
        (
            palette.foreground,
            palette.accent.alpha(0.20),
            palette.accent.alpha(0.55),
        )
    } else {
        (
            palette.accent.mix(palette.foreground, 0.25),
            palette.accent.alpha(0.12),
            palette.accent.alpha(0.36),
        )
    };
    el().w(46.0).justify_end().child(
        el().px(6.0)
            .py(1.0)
            .radius(palette.radius_sm)
            .fill(bg)
            .border(1.0, border)
            .child(
                text(label.to_owned())
                    .font(TextStyle::new(11.0, 700.0).tracking(0.5))
                    .color(fg),
            ),
    )
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Short relative age for a clipboard entry, like "just now" or "5m ago".
fn clipboard_time_label(copied_at: i64) -> String {
    let elapsed = (pirsa_config::util::now_secs() - copied_at).max(0);
    match elapsed {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", elapsed / 60),
        3600..86_400 => format!("{}h ago", elapsed / 3600),
        _ => format!("{}d ago", elapsed / 86_400),
    }
}

/// Display name for a Unicode symbol: sentence-case the official
/// uppercase Unicode name.
fn sentence_case_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn unicode_row(
    palette: Palette,
    position: usize,
    selected: bool,
    entry_index: usize,
    symbol: UnicodeSymbol,
) -> El {
    result_row(
        palette,
        position,
        selected,
        format!("unicode-{:04X}", symbol.codepoint),
        symbol.name.to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyUnicode(entry_index)));
        },
        |row| {
            row.gap(12.0)
                .child(
                    el().w(32.0).justify_center().child(
                        text(symbol.symbol.to_string())
                            .font(TextStyle::new(18.0, 600.0))
                            .color(palette.foreground),
                    ),
                )
                .child(
                    text(sentence_case_name(symbol.name))
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(symbol.code_label())
                        .font(small(12.0))
                        .color(palette.muted),
                )
        },
    )
}

fn clipboard_row(
    palette: Palette,
    position: usize,
    selected: bool,
    entry_index: usize,
    preview: &str,
    copied_at: i64,
) -> El {
    result_row(
        palette,
        position,
        selected,
        format!("clip-{entry_index}"),
        preview.to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyClipboardEntry(entry_index)));
        },
        |row| {
            row.gap(12.0)
                .child(
                    text(preview.to_owned())
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(clipboard_time_label(copied_at))
                        .font(small(12.0))
                        .color(palette.muted),
                )
        },
    )
}

/// Shows the parent directory with the home directory shortened to `~`.
fn file_parent_label(path: &Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let parent = parent.display().to_string();

    if let Some(home) = cached_home_dir()
        && let Some(rest) = parent.get(home.len()..).filter(|_| {
            parent
                .get(..home.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(home))
        })
    {
        let rest = rest.trim_start_matches(['\\', '/']);
        return if rest.is_empty() {
            "~".to_owned()
        } else {
            format!("~\\{rest}")
        };
    }

    parent
}

fn cached_home_dir() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();
    HOME.get_or_init(|| {
        pirsa_config::util::home_dir().map(|path| path.to_string_lossy().into_owned())
    })
    .as_deref()
}

/// How an expression is shown: the division operator as ÷ instead
/// of /, except inside a compound unit (`km/h`) where the slash is
/// part of the unit name.
fn display_expression(expression: &str) -> String {
    let chars: Vec<char> = expression.chars().collect();
    let mut displayed = String::with_capacity(expression.len());
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '/' && !is_unit_slash(&chars, index) {
            displayed.push('÷');
        } else {
            displayed.push(*ch);
        }
    }
    displayed
}

fn is_unit_slash(chars: &[char], index: usize) -> bool {
    if !chars.get(index + 1).is_some_and(|ch| ch.is_alphabetic()) {
        return false;
    }
    let mut end = index;
    while end > 0 && (chars[end - 1].is_ascii_digit() || chars[end - 1] == '^') {
        end -= 1;
    }
    end > 0 && chars[end - 1].is_alphanumeric()
}

/// Circular badge carrying the SVG arrow, centered on the band's
/// divider line.
fn calculator_arrow_badge(palette: Palette) -> El {
    el().w(34.0)
        .h(34.0)
        .radius(palette.radius_full)
        .fill(palette.background)
        .border(1.0, palette.border)
        .items_center()
        .justify_center()
        .child(icons::icon(&icons::set().arrow, palette.accent, 18.0))
}

/// Calculator result band: Expression/Result labels on one line,
/// values below (expression left, result right, arrow between).
/// Selecting a history entry previews it here instead of the live
/// result.
fn calculator_band(s: &State, palette: Palette) -> El {
    let calculator = s.launcher.calculator();
    let displayed = calculator
        .history_selected()
        .and_then(|index| calculator.history().get(index))
        .or_else(|| calculator.result());

    let (expression, result, expression_color, result_color) = match displayed {
        Some(calc) => (
            display_expression(&calc.expression),
            calc.primary.clone(),
            palette.foreground.alpha(0.75),
            palette.foreground,
        ),
        None => (
            "...".to_owned(),
            "...".to_owned(),
            palette.muted,
            palette.muted,
        ),
    };

    let label = |word: &str, color: Color| {
        text(word.to_owned())
            .font(TextStyle::new(11.0, 600.0).tracking(0.88))
            .color(color)
    };

    row()
        .key("calc-band")
        .w_full()
        .gradient(palette.secondary.alpha(0.45), palette.secondary.alpha(0.25))
        .border_sides([0.0, 0.0, 1.0, 0.0], palette.border)
        .hover_border(palette.accent.alpha(0.6))
        .press_border(palette.accent)
        .on_press(|s: &mut State| s.apply(Message::Ui(AppAction::CopyCalc)))
        .child(
            // Center hairline behind the arrow badge, inset 14px from
            // the band edges (calculator window width is fixed).
            el().key("calc-center-divider")
                .pin(
                    Some(SEARCH_WINDOW.0 / 2.0 - 0.5),
                    Some(14.0),
                    None,
                    Some(14.0),
                )
                .w(1.0)
                .fill(palette.border),
        )
        .child(
            col()
                .grow(1.0)
                .px(20.0)
                .py(20.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .child(label("EXPRESSION", palette.muted))
                        .child(el().grow(1.0))
                        .child(label("RESULT", palette.accent)),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(16.0)
                        .child(
                            el().grow(1.0).child(
                                text(expression)
                                    .font(TextStyle::new(24.0, 600.0))
                                    .color(expression_color)
                                    .truncate(),
                            ),
                        )
                        // Spacer under the overlay badge below.
                        .child(el().w(34.0))
                        .child(
                            el().grow(1.0).justify_end().child(
                                text(result)
                                    .font(TextStyle::new(24.0, 600.0))
                                    .color(result_color)
                                    .align(Align::End)
                                    .truncate(),
                            ),
                        ),
                ),
        )
        .child(
            // Arrow badge centered on the divider: the wrapper is pinned
            // inset 14px top/bottom like the divider, so centering the
            // badge inside it puts its center on the band's midpoint.
            el().key("calc-arrow-badge")
                .pin(
                    Some(SEARCH_WINDOW.0 / 2.0 - 17.0),
                    Some(14.0),
                    None,
                    Some(14.0),
                )
                .w(34.0)
                .items_center()
                .justify_center()
                .child(calculator_arrow_badge(palette)),
        )
}

fn calculator_history_row(
    palette: Palette,
    index: usize,
    selected: bool,
    expression: &str,
    primary: &str,
) -> El {
    let mut base = el()
        .key(format!("history-{index}"))
        .label(display_expression(expression))
        .w_full()
        .h(CALC_ROW_H)
        .px(16.0)
        .items_center()
        .gap(12.0)
        .on_press(move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyCalcHistory(index)));
        });
    if selected {
        base = base
            .fill(palette.border)
            .linear_gradient(
                std::f32::consts::FRAC_PI_2,
                [
                    (0.0, palette.accent.alpha(0.16)),
                    (0.08, palette.accent.alpha(0.0)),
                ],
            )
            .border_sides([0.0, 0.0, 0.0, 3.0], palette.accent);
        base = hover_press(base, palette.border, palette);
    } else if index % 2 == 1 {
        let rest = palette.secondary.alpha(0.35);
        base = hover_press(base.fill(rest), rest, palette);
    } else {
        base = hover_press(base, Color::TRANSPARENT, palette);
    }
    base.child(
        text(display_expression(expression))
            .font(small(18.0))
            .color(palette.foreground)
            .grow(1.0)
            .truncate(),
    )
    .child(
        text(primary.to_owned())
            .font(TextStyle::new(14.0, 600.0))
            .color(palette.accent),
    )
}

fn search_row(s: &State, palette: Palette) -> El {
    let input = text_input(s.query.edit(), TextStyle::new(20.0, 600.0).lh(28.0))
        .key("query")
        .label("Search")
        .grow(1.0)
        .single_line()
        .autofocus()
        .on_edit(|s: &mut State| s.query.on_edit());

    let mut bar = row()
        .key("search-row")
        .w_full()
        .items_center()
        .gap(12.0)
        .px(20.0)
        .py(16.0)
        .child(icons::icon(
            icons::mode_icon(s.launcher.mode()),
            palette.muted,
            20.0,
        ))
        .child(input);

    if !s.launcher.query().is_empty() {
        bar = bar.child(hover_press(
            el().key("clear")
                .label("Clear query")
                .padding(4.0)
                .radius(palette.radius_md)
                .items_center()
                .on_press(|s: &mut State| {
                    s.query.clear();
                    s.apply(Message::Ui(AppAction::ClearQuery));
                })
                .child(icons::icon(&icons::set().close, palette.muted, 16.0)),
            Color::TRANSPARENT,
            palette,
        ));
    }

    bar.child(hover_press(
        kbd_chip("Esc", palette)
            .key("search-esc")
            .label("Hide launcher (Esc)")
            .on_press(|s: &mut State| s.apply(Message::Ui(AppAction::Hide))),
        palette.secondary,
        palette,
    ))
}

fn section_label(s: &State, palette: Palette) -> El {
    let launcher = &s.launcher;
    let title = if launcher.mode() == Mode::Unicode {
        format!("Unicode symbols ({})", launcher.rows().len())
    } else if launcher.indexing() && launcher.apps().is_empty() {
        "Indexing…".to_owned()
    } else if launcher.query().trim().is_empty() {
        format!("Applications ({})", launcher.apps().len())
    } else {
        format!("Results ({})", launcher.rows().len())
    };
    let category_style =
        TextStyle::new(12.0, 400.0).family(Family::Named(launcher.settings().category_font.name()));
    el().key("section-label")
        .w_full()
        .px(16.0)
        .py(4.0)
        .child(text(title).font(category_style).color(palette.muted))
}

/// Type tabs (left) and sort controls (right) above the Files list.
/// The selected tab is a fused flat tab: its background matches the
/// results surface and its bottom edge covers the bar's hairline.
#[allow(clippy::too_many_lines)]
fn file_filter_bar(s: &State, palette: Palette) -> El {
    let launcher = &s.launcher;
    let active_filter = launcher.file_search().filter();
    let sort_key = launcher.file_search().sort_key();
    let sort_descending = launcher.file_search().sort_descending();
    let active_border = palette.border.mix(palette.foreground, 0.12);

    let mut tabs = row().items_center().gap(6.0);
    for filter in FileFilter::ALL {
        let filter = *filter;
        let selected = filter == active_filter;
        let fill = if selected {
            palette.background
        } else {
            Color::TRANSPARENT
        };
        let base = el()
            .key(format!("file-filter-{}", filter.label()))
            .label(filter.label())
            .h(33.0)
            .px(10.0)
            .corners([5.0, 5.0, 0.0, 0.0])
            .fill(fill)
            .border_sides(
                [1.0, 1.0, 0.0, 1.0],
                if selected {
                    active_border
                } else {
                    Color::TRANSPARENT
                },
            )
            .items_center()
            .justify_center()
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.apply(Message::Ui(AppAction::FileFilterChanged(filter)));
                // A tab switch replaces the whole row set; snap the commit
                // instead of exit-fading the removed rows (the fade reads
                // as a torn cut between tab and list).
                tx.instant();
            });
        let mut chip = if selected {
            base
        } else {
            hover_press(base, fill, palette).hover_group().press_group()
        };
        chip = chip.child(
            text(filter.label().to_uppercase())
                .font(TextStyle::new(11.5, if selected { 700.0 } else { 600.0 }).tracking(0.5))
                .color(if selected {
                    palette.foreground
                } else {
                    palette.muted
                }),
        );
        if selected {
            // Square connector carrying the tab's side borders through the
            // bar's bottom padding to meet the results hairline, so the
            // active filter reads as a bookmark hung from the list.
            chip = chip.child(
                el().pin(Some(0.0), Some(33.0), Some(0.0), None)
                    .h(4.0)
                    .fill(palette.background)
                    .border_sides([0.0, 1.0, 0.0, 1.0], active_border),
            );
        } else {
            // The hover/press wash continues down to the hairline too, so
            // hovered filters read as bookmarks instead of floating chips.
            chip = chip.child(
                el().pin(Some(0.0), Some(33.0), Some(0.0), None)
                    .h(4.0)
                    .fill(Color::TRANSPARENT)
                    .group_fill(palette.foreground.alpha(0.10))
                    .group_press()
                    .press_fill(palette.foreground.alpha(0.20)),
            );
        }
        tabs = tabs.child(chip);
    }

    let mut sort_bar = row().items_center().gap(8.0).child(
        text("SORT")
            .font(TextStyle::new(11.0, 600.0).tracking(0.4))
            .color(palette.muted),
    );
    for key in FileSortKey::ALL {
        let key = *key;
        sort_bar = sort_bar.child(file_sort_button(
            palette,
            key,
            key == sort_key,
            sort_descending,
        ));
    }

    let content = row()
        .w_full()
        .items_center()
        .gap(14.0)
        .px(16.0)
        .child(tabs)
        .child(el().grow(1.0))
        .child(sort_bar);

    el().key("file-filters")
        .w_full()
        .pt(4.0)
        .pb(4.0)
        .fill(palette.secondary.alpha(0.22))
        // Hairline painted first so the active tab's connector covers it.
        .child(
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(1.0)
                .fill(palette.border),
        )
        .child(content)
}

fn file_sort_button(palette: Palette, key: FileSortKey, active: bool, descending: bool) -> El {
    let fill = if active {
        palette.accent.alpha(0.12)
    } else {
        Color::TRANSPARENT
    };
    let border = if active {
        palette.accent.alpha(0.36)
    } else {
        Color::TRANSPARENT
    };
    let text_color = if active {
        palette.accent.mix(palette.foreground, 0.30)
    } else {
        palette.muted
    };
    let triangle = if active {
        if descending { "▾" } else { "▴" }
    } else if key == FileSortKey::Name {
        "▴"
    } else {
        "▾"
    };
    let button = hover_press(
        el().key(format!("file-sort-{}", key.key()))
            .label(format!("Sort by {}", key.label()))
            .items_center()
            .gap(5.0)
            .px(8.0)
            .py(3.0)
            .radius(5.0)
            .fill(fill)
            .border(1.0, border)
            .on_press(move |s: &mut State| {
                s.apply(Message::Ui(AppAction::FileSortChanged(key)));
            }),
        fill,
        palette,
    );
    button
        .child(
            text(key.label().to_owned())
                .font(TextStyle::new(11.5, 600.0))
                .color(text_color),
        )
        .child(
            text(triangle.to_owned())
                .font(TextStyle::new(10.0, 400.0))
                .color(if active {
                    text_color
                } else {
                    palette.muted.alpha(0.55)
                }),
        )
}

/// Centered title + muted subtitle empty-state block.
fn empty_state(title: String, subtitle: &str, palette: Palette, key: &'static str) -> El {
    col()
        .key(key)
        .w_full()
        .h(320.0)
        .center()
        .gap(8.0)
        .child(text(title).font(small(18.0)).color(palette.foreground))
        .child(
            text(subtitle.to_owned())
                .font(small(14.0))
                .color(palette.muted),
        )
}

// One per-mode body assembly (calculator history, empty states,
// result lists).
#[allow(clippy::too_many_lines)]
fn body(s: &State, palette: Palette) -> El {
    let launcher = &s.launcher;
    let mode = launcher.mode();
    let row_version = s.row_list_version;

    if mode == Mode::Calculator {
        let history_count = launcher.calculator().history().len();
        let rows = col()
            .key("rows")
            .w_full()
            .gap(ROW_GAP)
            .growth(GrowthSpec::default())
            .virtual_rows(
                history_count,
                CALC_ROW_H,
                |_s: &State, index| Cow::Owned(format!("history-{index}")),
                move |s: &State, index| {
                    let calculator = s.launcher.calculator();
                    calculator.history().get(index).map_or_else(
                        || el().h(CALC_ROW_H),
                        |entry| {
                            let selected = calculator.history_selected() == Some(index);
                            calculator_history_row(
                                palette,
                                index,
                                selected,
                                &entry.expression,
                                &entry.primary,
                            )
                        },
                    )
                },
            )
            .virtual_rows_version(row_version);
        return col()
            .key("results")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.0)
            .child(rows);
    }

    if launcher.rows().is_empty() {
        let query = launcher.query().trim();
        let (title, subtitle, key) = match mode {
            Mode::Files => {
                if launcher.indexing() && launcher.file_search().entries().is_empty() {
                    (
                        "Indexing files…".to_owned(),
                        "Results will appear in a moment.",
                        "empty-files-idle",
                    )
                } else if query.is_empty() {
                    (
                        "Search files and folders".to_owned(),
                        "Type a name to search your indexed files.",
                        "empty-files-idle",
                    )
                } else if !s.file_hint_ready {
                    // Still inside the debounce/typing window: leave the
                    // area blank rather than flashing "No files match".
                    return el().key("empty-files-waiting").w_full().h(320.0);
                } else {
                    (
                        format!("No files match “{query}”"),
                        "Try a different name or filter.",
                        "empty-files-no-match",
                    )
                }
            }
            Mode::Clipboard => {
                if launcher.clipboard().entries().is_empty() {
                    (
                        "No clipboard history yet".to_owned(),
                        "Copy some text and it will appear here.",
                        "empty-clipboard-idle",
                    )
                } else {
                    (
                        format!("No entries match “{query}”"),
                        "Try a different search.",
                        "empty-clipboard-no-match",
                    )
                }
            }
            Mode::Unicode => (
                format!("No symbols match “{query}”"),
                "Try a different name or U+XXXX code point.",
                "empty-unicode",
            ),
            _ => {
                if launcher.indexing() {
                    (
                        "Indexing Start Menu…".to_owned(),
                        "Apps will appear in a moment.",
                        "empty-apps",
                    )
                } else if launcher.apps().is_empty() {
                    (
                        "No apps indexed".to_owned(),
                        "Press F5 to scan the Start Menu again.",
                        "empty-apps",
                    )
                } else {
                    (
                        format!("No matches for “{query}”"),
                        "Try a different name, or press Esc to close.",
                        "empty-apps",
                    )
                }
            }
        };
        return empty_state(title, subtitle, palette, key);
    }

    let row_count = launcher.rows().len();
    let rows = col()
        .key("rows")
        .w_full()
        .gap(ROW_GAP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            row_count,
            ROW_H,
            result_row_key,
            move |s: &State, position| {
                let launcher = &s.launcher;
                let selected = position == launcher.selected();
                let Some(row) = launcher.rows().get(position).copied() else {
                    return el().h(ROW_H);
                };
                match row {
                    ResultRow::App(index) => launcher
                        .apps()
                        .get(index)
                        .map_or_else(|| el().h(ROW_H), |app| app_row(s, palette, position, app)),
                    ResultRow::File(index) => {
                        let font_size = f32::from(launcher.settings().file_result_font_size);
                        launcher.file_search().entries().get(index).map_or_else(
                            || el().h(ROW_H),
                            |file| file_row(palette, position, selected, file, font_size),
                        )
                    }
                    ResultRow::Clipboard(index) => {
                        launcher.clipboard().entries().get(index).map_or_else(
                            || el().h(ROW_H),
                            |entry| {
                                clipboard_row(
                                    palette,
                                    position,
                                    selected,
                                    index,
                                    entry.preview(),
                                    entry.copied_at,
                                )
                            },
                        )
                    }
                    ResultRow::Unicode(index) => launcher
                        .unicode()
                        .matches()
                        .get(index)
                        .copied()
                        .map_or_else(
                            || el().h(ROW_H),
                            |symbol| unicode_row(palette, position, selected, index, symbol),
                        ),
                }
            },
        )
        .virtual_rows_version(row_version);

    col()
        .key("results")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(16.0)
        .child(rows)
}

/// Stable key for a virtualized result row: apps by search key,
/// files by normalized path key, clipboard by entry index.
fn result_row_key(s: &State, position: usize) -> Cow<'_, str> {
    match s.launcher.rows().get(position) {
        Some(ResultRow::App(index)) => s
            .launcher
            .apps()
            .get(*index)
            .map_or(Cow::Borrowed("missing-app"), |app| {
                Cow::Borrowed(app.search_key())
            }),
        Some(ResultRow::File(index)) => s
            .launcher
            .file_search()
            .entries()
            .get(*index)
            .map_or(Cow::Borrowed("missing-file"), |file| {
                Cow::Borrowed(file.path_key())
            }),
        Some(ResultRow::Clipboard(index)) => Cow::Owned(format!("clip-{index}")),
        Some(ResultRow::Unicode(index)) => s
            .launcher
            .unicode()
            .matches()
            .get(*index)
            .map_or(Cow::Borrowed("missing-unicode"), |symbol| {
                Cow::Owned(format!("unicode-{:04X}", symbol.codepoint))
            }),
        None => Cow::Borrowed("missing-row"),
    }
}

// Per-mode footer hint assembly in one match.
#[allow(clippy::too_many_lines)]
fn footer(s: &State, palette: Palette) -> El {
    let launcher = &s.launcher;
    let mut hints = row().items_center().gap(12.0);

    let enter = |label: &str, color: Color, action: AppAction, hints: El| {
        hints.child(footer_hint(
            palette,
            label,
            color,
            Some("Enter".to_owned()),
            move |s: &mut State| {
                s.apply(Message::Ui(action.clone()));
            },
        ))
    };

    hints = match launcher.mode() {
        Mode::Files => {
            let next_key = launcher
                .settings()
                .binding(BindingAction::NextFileFilter)
                .map(KeyChord::label);
            let prev_key = launcher
                .settings()
                .binding(BindingAction::PrevFileFilter)
                .map(KeyChord::label);
            enter(
                "Open",
                palette.foreground,
                AppAction::ActivateSelected,
                hints,
            )
            .child(footer_hint(
                palette,
                "Reveal",
                palette.muted,
                Some("Ctrl+Enter".to_owned()),
                |s: &mut State| s.apply(Message::Ui(AppAction::RevealSelected)),
            ))
            .child(footer_hint(
                palette,
                "Next filter",
                palette.muted,
                next_key,
                |s: &mut State| s.apply(Message::Ui(AppAction::NextFileFilter)),
            ))
            .child(footer_hint(
                palette,
                "Prev filter",
                palette.muted,
                prev_key,
                |s: &mut State| s.apply(Message::Ui(AppAction::PrevFileFilter)),
            ))
            .child(footer_hint(
                palette,
                "Cycle / flip sort",
                palette.muted,
                Some("Ctrl+S".to_owned()),
                |s: &mut State| {
                    s.apply(Message::Ui(AppAction::CycleFileSort { flip: false }));
                },
            ))
        }
        Mode::Calculator => enter(
            "Copy Answer",
            palette.foreground,
            AppAction::CopyCalc,
            hints,
        ),
        Mode::Clipboard => enter(
            "Copy",
            palette.foreground,
            AppAction::ActivateSelected,
            hints,
        )
        .child(footer_hint(
            palette,
            "Delete",
            palette.muted,
            Some("Del".to_owned()),
            |s: &mut State| s.apply(Message::Ui(AppAction::DeleteClipboardSelected)),
        )),
        Mode::Unicode => enter(
            "Copy",
            palette.foreground,
            AppAction::ActivateSelected,
            hints,
        ),
        Mode::Search => enter(
            "Open",
            palette.foreground,
            AppAction::ActivateSelected,
            hints,
        ),
    };

    row()
        .key("footer")
        .w_full()
        .items_center()
        .gap(12.0)
        .px(20.0)
        .py(8.0)
        .child(hints)
        .child(el().grow(1.0))
        .child(
            el().key("footer-settings")
                .label("Open settings")
                .padding(4.0)
                .radius(palette.radius_sm)
                .hover_fill(palette.secondary)
                .press_fill(palette.border)
                .items_center()
                .on_press(|s: &mut State| s.apply(Message::Ui(AppAction::OpenSettings)))
                .child(icons::icon(&icons::set().settings, palette.muted, 14.0)),
        )
        .child(
            el().key("footer-quit")
                .label("Quit Pirsa")
                .padding(4.0)
                .radius(palette.radius_sm)
                .hover_fill(palette.secondary)
                .press_fill(palette.border)
                .items_center()
                .on_press(|s: &mut State| s.apply(Message::Ui(AppAction::Quit)))
                .child(icons::icon(&icons::set().quit, palette.muted, 14.0)),
        )
}

/// Applies Pirsa's Animations setting on top of the OS reduced-motion
/// preference: disabling animations forces Rune's reduced-motion path
/// (instant transitions, fades, and scroll glides) in every window.
fn apply_motion_preference(s: &State, cx: &mut Cx<State>) {
    let system_reduced_motion = cx.system_reduced_motion();
    let animations = s.launcher.settings().animations;
    cx.reduced_motion(!animations || system_reduced_motion);
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    apply_motion_preference(s, cx);
    let palette = Palette::new(s.launcher.theme(), s.launcher.settings().corner_radius);
    let launcher = &s.launcher;
    let mode = launcher.mode();

    let mut root = col()
        .key("launcher-root")
        .w_full()
        .h_full()
        .fill(palette.background)
        .on_key_preview(on_key_preview)
        .child(search_row(s, palette))
        .child(el().w_full().h(1.0).fill(palette.border));

    if let Some(error) = launcher.error() {
        root = root.child(
            el().w_full().px(12.0).py(4.0).child(
                text(error.to_owned())
                    .font(small(12.0))
                    .color(palette.danger),
            ),
        );
    }
    if let Some(warning) = launcher.warning() {
        root = root.child(
            el().w_full().px(12.0).py(4.0).child(
                text(warning.to_owned())
                    .font(small(12.0))
                    .color(palette.muted),
            ),
        );
    }

    // Files toolbar: its own 4px padding centers the controls in a compact
    // band; the body gap leaves 8px below its hairline before the first row.
    let (pad_top, pad_bottom) = match mode {
        Mode::Calculator => (0.0, 0.0),
        Mode::Files => (0.0, 12.0),
        Mode::Search | Mode::Clipboard | Mode::Unicode => (12.0, 12.0),
    };
    let mut body_col = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pt(pad_top)
        .pb(pad_bottom)
        .gap(if mode == Mode::Calculator { 0.0 } else { 8.0 });

    match mode {
        Mode::Search | Mode::Unicode => body_col = body_col.child(section_label(s, palette)),
        Mode::Files => body_col = body_col.child(file_filter_bar(s, palette)),
        Mode::Calculator => {
            body_col = body_col.child(calculator_band(s, palette)).child(
                el().w_full().px(20.0).pt(14.0).pb(8.0).child(
                    text("HISTORY")
                        .font(TextStyle::new(11.0, 600.0).tracking(0.88))
                        .color(palette.muted),
                ),
            );
        }
        Mode::Clipboard => {}
    }
    body_col = body_col.child(body(s, palette));

    root.child(body_col)
        .child(el().w_full().h(1.0).fill(palette.border))
        .child(footer(s, palette))
}

/// Deterministic stand-in scan for the `demo` snapshot scene and
/// the headless tests (real launches never run from these).
fn demo_scan() -> ScanResult {
    let names = [
        "Calculator",
        "Calendar",
        "Camera",
        "Terminal",
        "Text Editor",
        "Visual Studio Code",
        "Firefox",
        "File Explorer",
    ];
    ScanResult {
        apps: names
            .iter()
            .map(|name| {
                AppEntry::new(
                    (*name).to_owned(),
                    LaunchTarget::Shell(format!("test:{name}")),
                )
            })
            .collect(),
        warning: None,
    }
}

fn demo_file(display: &str, is_dir: bool, size: u64, mtime: i64) -> Arc<EntryMeta> {
    Arc::new(EntryMeta {
        item_id: file_item_id_from_display(display),
        name: Path::new(display).file_name().map_or_else(
            || display.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        display: display.to_owned(),
        is_dir,
        size,
        mtime,
        indexed_at: 0,
    })
}

fn demo_files() -> Vec<Arc<EntryMeta>> {
    vec![
        demo_file(
            r"C:\Users\me\Documents\report.pdf",
            false,
            2_516_582,
            1_780_000_000,
        ),
        demo_file(r"C:\Users\me\Documents\photos", true, 0, 1_770_000_000),
        demo_file(r"C:\Users\me\code\main.rs", false, 24_576, 1_785_000_000),
        demo_file(
            r"C:\Users\me\Pictures\cat.png",
            false,
            421_888,
            1_760_000_000,
        ),
    ]
}

/// Snapshot scenes swap in the detached test launcher so PNGs are
/// deterministic regardless of the host's real scans/index.
fn demo_scene(s: &mut State) {
    s.launcher = Launcher::empty(Settings::default());
    s.apply(Message::ScanComplete {
        generation: 0,
        scan: demo_scan(),
    });
    s.apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
    s.query.set("cal");
}

fn files_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenFiles));
    s.apply(Message::Ui(AppAction::QueryChanged(String::new())));
    s.query.clear();
    // Let the detached index's empty searches land (40 ms
    // debounce) so they cannot clobber the injected entries,
    // then inject and refilter last.
    std::thread::sleep(Duration::from_millis(150));
    s.drain_completions();
    s.launcher.set_file_entries(demo_files());
    s.apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
}

fn calculator_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenCalculator));
    s.apply(Message::Ui(AppAction::QueryChanged(
        "2 inch to cm".to_owned(),
    )));
    s.query.set("2 inch to cm");
}

fn clipboard_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenClipboard));
    s.apply(Message::Ui(AppAction::QueryChanged(String::new())));
    s.query.clear();
    for (sequence, text) in [
        (1, "release notes draft"),
        (2, "https://example.com/rune"),
        (3, "fn main() { rune::run(spec) }"),
    ] {
        s.apply(Message::ClipboardCaptured {
            text: text.to_owned(),
            sequence,
        });
    }
}

fn unicode_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenUnicode));
    s.apply(Message::Ui(AppAction::QueryChanged(
        "rightwards arrow".to_owned(),
    )));
    s.query.set("rightwards arrow");
}

/// Snapshot scene: request Settings through the real action path
/// so `poll` opens the shared settings window.
fn settings_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenSettings));
}

/// Losing focus hides the launcher, unless the settings window is
/// opening or open and must keep it alive.
fn on_focus(s: &mut State, focused: bool, _tx: &mut Tx) {
    if focused || !s.launcher.visible() {
        return;
    }
    if s.pending_open_settings.is_some()
        || s.launcher.settings_ui().opening()
        || s.launcher.settings_ui().window().is_some()
    {
        return;
    }
    s.apply(Message::Ui(AppAction::Hide));
}

/// A second launch (via `rune::single_instance`) reopens the
/// launcher through the state machine so it shows in Search mode.
fn on_reopen(s: &mut State, _visible: bool, _tx: &mut Tx) -> bool {
    s.apply(Message::Ui(AppAction::ShowLauncher));
    true
}

/// The native window closing hides the launcher and resets state
/// (the app keeps running in the tray until Quit).
fn on_close(s: &mut State, _tx: &mut Tx) {
    if s.launcher.visible() {
        s.apply(Message::Ui(AppAction::Hide));
    }
}

fn main() {
    if let Some(code) = pirsa::cli::run_from_args() {
        std::process::exit(code);
    }

    let headless = activation::headless_tooling();
    if !headless && !rune::single_instance(activation::INSTANCE_ID) {
        // Another instance owns the app; `rune::single_instance`
        // already brought it forward.
        return;
    }

    let show_on_start = headless || std::env::args().any(|argument| argument == "--show");
    pirsa_platform::set_start_visible(show_on_start);

    let spec = AppSpec::<State> {
        setup: Some(setup),
        poll: Some(poll),
        // Same handler as the root's `on_key_preview`: preview covers
        // keys while the search field is focused; this fallback
        // covers the unfocused case. A consumed preview never
        // reaches the fallback, so navigation cannot double-fire.
        on_key: Some(on_key_preview),
        scenes: &[
            ("demo", demo_scene),
            ("files", files_scene),
            ("calculator", calculator_scene),
            ("clipboard", clipboard_scene),
            ("unicode", unicode_scene),
            ("settings", settings_scene),
        ],
        ..AppSpec::new("Pirsa", SEARCH_WINDOW, State::boot_placeholder, view)
    };

    let app = App::new(spec);
    let handle = app.handle();
    let init_handle = handle.clone();
    let window_handle = handle.clone();
    let release_handle = handle.clone();
    let app = app
        .init(move || State::boot_with(Some(init_handle.clone())))
        .window_options(
            WindowOptions::default()
                .borderless(true)
                .resizable(false)
                .visible(show_on_start)
                .windows(|win| win.tool_window(true)),
        )
        .centered()
        .resize_anchor(ResizeAnchor::Center)
        .keep_running()
        .on_window(move |window| {
            let hwnd = hwnd_of(window);
            if let Some(hwnd) = hwnd {
                window_handle.update(move |state, _tx| {
                    state.launcher.set_hwnd(Some(hwnd));
                    if state.launcher.visible() {
                        let _ = pirsa_platform::window::center(hwnd);
                    }
                });
            }
        })
        .on_window_released(move |_window| {
            release_handle.update(|state, _tx| {
                state.launcher.set_hwnd(None);
            });
        })
        .on_focus(on_focus)
        .on_reopen(on_reopen)
        .on_close(on_close);

    if !headless {
        // Runs once the loop starts, so shortcut registration is
        // ready even if the window starts hidden with no first frame.
        let boot_handle = handle.clone();
        boot_handle.update(|state, tx| {
            state.apply_font_change(tx);
            state.ensure_activation();
        });
        activation::start_clipboard_watcher(handle.clone());
    }

    app.run();

    if !headless {
        rune::release_instance();
    }
}

#[cfg(test)]
mod tests {
    use pirsa::app::SettingsCategory;

    use super::*;
    use rune::{Env, Mods, Runtime};

    fn env() -> Env {
        Env {
            system_dark: true,
            scale: 2.0,
        }
    }

    fn scanned_state() -> State {
        let mut s = State::for_test();
        s.apply(Message::ScanComplete {
            generation: 0,
            scan: demo_scan(),
        });
        s
    }

    /// A bare `Runtime` does not apply the `AppSpec` hooks
    /// `rune::run` installs, and focus starts unset (the real app
    /// autofocuses); mirror both here.
    fn runtime(state: State) -> Runtime<State> {
        let mut rt = Runtime::new(state, view, SEARCH_WINDOW, env());
        rt.on_key = Some(on_key_preview);
        rt.state.query.edit_mut().focused = true;
        rt
    }

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Mods::default(),
        }
    }

    #[test]
    fn typing_filters_the_real_scan() {
        let mut rt = runtime(scanned_state());
        rt.state
            .apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
        rt.state.query.set("cal");
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.rows().len(), 2, "Calculator + Calendar");
        assert!(rt.find("calculator").is_some(), "first match rendered");
        assert!(rt.find("calendar").is_some(), "second match rendered");
        assert!(rt.find("camera").is_none(), "non-match not rendered");
    }

    #[test]
    fn arrow_keys_move_the_launcher_selection() {
        let mut rt = runtime(scanned_state());
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 0);

        rt.key(key(Key::Down));
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 1);

        rt.key(key(Key::Down));
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 2);

        rt.key(key(Key::Up));
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 1);
    }

    #[test]
    fn files_mode_lists_entries_and_filters_folders() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenFiles));
        // Let the detached index's empty search land (40 ms
        // debounce) so it cannot clobber the injected entries.
        std::thread::sleep(Duration::from_millis(120));
        rt.state.drain_completions();
        rt.state.launcher.set_file_entries(demo_files());
        rt.state
            .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.mode(), Mode::Files);
        assert_eq!(rt.state.launcher.rows().len(), 4, "all demo files listed");
        let report_key = rt.state.launcher.file_search().entries()[0]
            .path_key()
            .to_owned();
        let photos_key = rt.state.launcher.file_search().entries()[1]
            .path_key()
            .to_owned();
        assert!(rt.find(&report_key).is_some(), "first file rendered");

        rt.state.apply(Message::Ui(AppAction::FileFilterChanged(
            FileFilter::Folders,
        )));
        // Let the removed rows' exit transition settle before
        // probing the presented tree.
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.launcher.rows().len(), 1, "only the photos folder");
        assert!(rt.find(&photos_key).is_some());
    }

    #[test]
    fn file_extension_badges_are_short_or_file() {
        assert_eq!(
            file_extension_label(&demo_file(r"C:\x\a.pdf", false, 0, 0)),
            "PDF"
        );
        assert_eq!(
            file_extension_label(&demo_file(r"C:\x\a.verylong", false, 0, 0)),
            "FILE"
        );
        assert_eq!(
            file_extension_label(&demo_file(r"C:\x\folder", true, 0, 0)),
            "DIR"
        );
    }

    #[test]
    fn files_empty_hint_waits_for_typing_to_settle() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenFiles));
        rt.state
            .apply(Message::Ui(AppAction::QueryChanged("zzzz".to_owned())));
        rt.state.query.set("zzzz");
        rt.frame(0.0);

        assert!(
            rt.find("empty-files-waiting").is_some(),
            "no-match hint is held back while typing"
        );
        assert!(rt.find("empty-files-no-match").is_none());

        std::thread::sleep(Duration::from_millis(300));
        rt.update(|s, _tx| {
            assert!(s.refresh_file_hint_deadline());
        });
        rt.frame(0.0);

        assert!(
            rt.find("empty-files-no-match").is_some(),
            "hint appears after the query settles"
        );
    }

    #[test]
    fn files_tab_click_switches_filter_without_exit_transition() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenFiles));
        std::thread::sleep(Duration::from_millis(120));
        rt.state.drain_completions();
        rt.state.launcher.set_file_entries(demo_files());
        rt.state
            .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
        rt.frame(0.0);

        let report_key = rt.state.launcher.file_search().entries()[0]
            .path_key()
            .to_owned();
        let photos_key = rt.state.launcher.file_search().entries()[1]
            .path_key()
            .to_owned();
        assert!(rt.find(&report_key).is_some(), "all-filter row rendered");

        click(&mut rt, "file-filter-Folders");
        assert_eq!(
            rt.state.launcher.file_search().filter(),
            FileFilter::Folders
        );
        // Instant commit: removed rows are gone in the same frame instead
        // of lingering through an exit fade.
        assert!(
            rt.find(&report_key).is_none(),
            "removed row must not exit-fade after a tab click"
        );
        assert!(rt.find(&photos_key).is_some(), "folder row rendered");
        assert!(!rt.animating(), "tab switch must not start an animation");

        // Keyboard cycling (Ctrl+W) is the same tab switch: also instant.
        rt.key(KeyEvent {
            key: Key::Text("w".to_owned()),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        });
        rt.frame(0.0);
        assert_eq!(
            rt.state.launcher.file_search().filter(),
            FileFilter::Documents
        );
        assert!(rt.find(&report_key).is_some(), "document row rendered");
        assert!(
            rt.find(&photos_key).is_none(),
            "folder row must not exit-fade after Ctrl+W"
        );
    }

    #[test]
    fn files_toolbar_sort_button_toggles_sort() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenFiles));
        std::thread::sleep(Duration::from_millis(120));
        rt.state.drain_completions();
        rt.state.launcher.set_file_entries(demo_files());
        rt.state
            .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
        rt.frame(0.0);

        assert!(rt.find("file-sort-size").is_some(), "sort control rendered");
        assert_eq!(
            rt.state.launcher.file_search().sort_key(),
            FileSortKey::Time
        );
        click(&mut rt, "file-sort-size");
        assert_eq!(
            rt.state.launcher.file_search().sort_key(),
            FileSortKey::Size
        );
        assert!(rt.state.launcher.file_search().sort_descending());
        click(&mut rt, "file-sort-size");
        assert!(!rt.state.launcher.file_search().sort_descending());

        click(&mut rt, "file-filter-Media");
        assert_eq!(rt.state.launcher.file_search().filter(), FileFilter::Media);
        assert!(rt.state.launcher.rows().is_empty(), "no media demo files");
    }

    #[test]
    fn calculator_mode_evaluates_the_query() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenCalculator));
        rt.state
            .apply(Message::Ui(AppAction::QueryChanged("2+2".to_owned())));
        rt.state.query.set("2+2");
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.mode(), Mode::Calculator);
        let primary = rt
            .state
            .launcher
            .calculator()
            .result()
            .map_or_else(String::new, |result| result.primary.clone());
        assert!(primary.contains('4'), "2+2 evaluates, got {primary:?}");
        assert!(rt.find("calc-band").is_some(), "result band rendered");
    }

    #[test]
    fn clipboard_mode_records_captures() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenClipboard));
        rt.state.apply(Message::ClipboardCaptured {
            text: "hello rune".to_owned(),
            sequence: 7,
        });
        rt.state.apply(Message::ClipboardCaptured {
            text: "second copy".to_owned(),
            sequence: 8,
        });
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.mode(), Mode::Clipboard);
        assert_eq!(rt.state.launcher.clipboard().entries().len(), 2);
        assert_eq!(rt.state.launcher.rows().len(), 2);
        assert!(rt.find("clip-0").is_some(), "newest entry rendered first");
    }

    fn settings_runtime(state: State) -> Runtime<State> {
        Runtime::new(state, settings::view, settings::SETTINGS_WINDOW, env())
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is presented"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn settings_nav_switches_panes() {
        let mut rt = settings_runtime(scanned_state());
        rt.frame(0.0);
        assert!(rt.find("category-Appearance").is_some());

        click(&mut rt, "category-Keybindings");
        assert_eq!(
            rt.state.launcher.settings_ui().category(),
            SettingsCategory::Keybindings
        );
        assert!(
            rt.find("binding-ToggleLauncher").is_some(),
            "keybindings pane rendered"
        );
    }

    #[test]
    fn settings_theme_click_applies() {
        let mut rt = settings_runtime(scanned_state());
        rt.frame(0.0);
        click(&mut rt, "theme-preview-light");
        assert_eq!(rt.state.launcher.theme(), ThemeChoice::Light);
    }

    #[test]
    fn settings_file_result_font_size_row_updates_setting() {
        let mut rt = settings_runtime(scanned_state());
        rt.frame(0.0);
        assert!(
            rt.find("file-font-size-value").is_some(),
            "file result font size control is rendered"
        );
        let before = rt.state.launcher.settings().file_result_font_size;

        rt.state
            .apply_settings(SettingsAction::FileResultFontSizeChanged(before + 1));
        rt.frame(0.0);
        assert_eq!(
            rt.state.launcher.settings().file_result_font_size,
            before + 1
        );
    }

    #[test]
    fn settings_animations_toggle_disables_rune_motion() {
        let mut rt = settings_runtime(scanned_state());
        rt.frame(0.0);
        assert!(!rt.reduced_motion());

        click(&mut rt, "animations-toggle");
        rt.frame(0.0);
        assert!(!rt.state.launcher.settings().animations);
        assert!(rt.reduced_motion());

        click(&mut rt, "animations-toggle");
        rt.frame(0.0);
        assert!(rt.state.launcher.settings().animations);
        assert!(!rt.reduced_motion());
    }

    #[test]
    fn launcher_applies_animations_setting() {
        let mut rt = runtime(scanned_state());
        rt.frame(0.0);
        assert!(!rt.reduced_motion());

        rt.update(|s, _| {
            s.apply_settings(SettingsAction::AnimationsChanged(false));
        });
        rt.frame(0.0);
        assert!(rt.reduced_motion());
    }

    #[test]
    fn settings_recording_captures_a_chord() {
        let mut rt = settings_runtime(scanned_state());
        rt.frame(0.0);
        click(&mut rt, "category-Keybindings");
        click(&mut rt, "record-Refresh");
        assert_eq!(
            rt.state.launcher.settings_ui().recording(),
            Some(BindingAction::Refresh)
        );

        rt.key(KeyEvent {
            key: Key::Text("r".to_owned()),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(0.0);

        // Refresh is launcher-local, so the binding updates immediately.
        let chord = rt
            .state
            .launcher
            .settings()
            .binding(BindingAction::Refresh)
            .expect("refresh binding exists");
        assert!(chord.key.eq_ignore_ascii_case("r"), "recorded r: {chord:?}");
        assert!(
            chord.ctrl && chord.shift,
            "recorded chord keeps modifiers: {chord:?}"
        );
        assert_eq!(rt.state.launcher.settings_ui().recording(), None);
    }

    #[test]
    fn settings_font_change_updates_rune_families() {
        let mut rt = runtime(scanned_state());
        rt.update(|s, tx| {
            s.apply_font_change(tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.font_families().0, "Cascadia Mono");

        rt.update(|s, tx| {
            s.apply_settings(SettingsAction::FontChanged(FontChoice::Georgia));
            s.apply_font_change(tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.font_families().0, "Georgia");
    }

    #[test]
    fn unicode_mode_searches_and_copies_symbols() {
        let mut rt = runtime(scanned_state());
        rt.state.apply(Message::Ui(AppAction::OpenUnicode));
        rt.state
            .apply(Message::Ui(AppAction::QueryChanged("U+2192".to_owned())));
        rt.state.query.set("U+2192");
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.mode(), Mode::Unicode);
        assert_eq!(rt.state.launcher.rows().len(), 1);
        assert!(rt.find("unicode-2192").is_some(), "arrow row rendered");

        let effects = rt
            .state
            .launcher
            .update(Message::Ui(AppAction::CopyUnicode(0)))
            .into_effects();
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::Clipboard(text) if text == "→")),
            "copy effect carries the symbol"
        );
    }

    #[test]
    fn settings_escape_closes_the_settings_window() {
        let mut s = scanned_state();
        let id = WindowId::next();
        s.apply(Message::SettingsOpened(id));
        s.settings_window_id = Some(id);
        let mut rt = settings_runtime(s);
        rt.on_key = Some(settings::settings_on_key);
        rt.frame(0.0);

        rt.key(key(Key::Escape));
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.settings_ui().window(), None);
        assert!(
            rt.state.pending_close_settings,
            "Escape asks the host to close the tracked settings window"
        );
    }

    #[test]
    fn settings_hides_launcher_window_and_restores_it_on_close() {
        let mut s = scanned_state();
        s.apply(Message::Ui(AppAction::OpenCalculator));
        assert_eq!(s.launcher.mode(), Mode::Calculator);

        s.hide_launcher_for_settings();
        assert!(s.launcher_hidden_for_settings);
        assert!(s.launcher.visible(), "state visibility is untouched");
        assert_eq!(s.launcher.mode(), Mode::Calculator);

        s.restore_launcher_after_settings();
        assert!(!s.launcher_hidden_for_settings);
        assert_eq!(s.launcher.mode(), Mode::Calculator);
    }

    /// Ignored timing probe (Phase 1 palette-cache measurement, 2026-12-24):
    /// measured ~727–740 ns per `Palette::new` in release — negligible per
    /// frame (one launcher palette, plus 9 theme preview cards in Settings),
    /// so no palette cache was added. Re-run explicitly to re-check:
    /// `cargo test -p pirsa-rune palette_new_timing_probe --release -- --ignored --nocapture`
    #[test]
    #[ignore = "timing probe; run explicitly with --ignored"]
    fn palette_new_timing_probe() {
        use std::hint::black_box;
        use std::time::Instant;

        let iterations = 1_000_000_u32;
        let start = Instant::now();
        let mut sink = 0.0_f32;
        for i in 0..iterations {
            let theme = ThemeChoice::ALL[(i as usize) % ThemeChoice::ALL.len()];
            let radius = CornerRadius::ALL[(i as usize) % CornerRadius::ALL.len()];
            let palette = Palette::new(theme, radius);
            sink += palette.background.r + palette.radius_md;
        }
        let elapsed = start.elapsed();
        let calibrated = black_box(sink);
        eprintln!(
            "Palette::new: {iterations} iterations in {elapsed:?} ({:.1} ns each, sink={calibrated})",
            elapsed.as_nanos() as f64 / f64::from(iterations),
        );
    }

    #[test]
    fn changing_corner_radius_updates_palette_tiers() {
        let m = Palette::new(ThemeChoice::Dark, CornerRadius::Medium);
        let square = Palette::new(ThemeChoice::Dark, CornerRadius::Square);
        let large = Palette::new(ThemeChoice::Dark, CornerRadius::Large);
        assert_eq!((m.radius_sm, m.radius_md, m.radius_lg), (3.0, 6.0, 8.0));
        assert_eq!(
            (
                square.radius_sm,
                square.radius_md,
                square.radius_lg,
                square.radius_full
            ),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            (large.radius_sm, large.radius_md, large.radius_lg),
            (4.5, 9.0, 12.0)
        );
    }

    #[test]
    fn alt_l_opens_files_mode() {
        let mut rt = runtime(scanned_state());
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Text("l".to_owned()),
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        });
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.mode(), Mode::Files);
    }
}
