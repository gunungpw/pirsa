//! GPUI launcher view for Pirsa (Phase 2).
//!
//! The state machine lives in `pirsa::app`; this crate owns only rendering and
//! translating GPUI events into `AppAction` / `SettingsAction`.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::component::ThemeMode;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use pirsa::app::{AppAction, Effect, FileFilter, Launcher, LauncherMode, Message, Task, WindowId};
use pirsa_config::settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::{AppEntry, LaunchTarget, ResultRow};

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

const ICON_SETTINGS: &[u8] = include_bytes!("../../../assets/material/settings.svg");
const ICON_QUIT: &[u8] = include_bytes!("../../../assets/material/power_settings_new.svg");
const ICON_CLOSE: &[u8] = include_bytes!("../../../assets/material/close.svg");
const ICON_SEARCH: &[u8] = include_bytes!("../../../assets/material/search.svg");
const ICON_FOLDER: &[u8] = include_bytes!("../../../assets/material/folder.svg");
const ICON_CALCULATOR: &[u8] = include_bytes!("../../../assets/material/calculator.svg");
const ICON_CLIPBOARD: &[u8] = include_bytes!("../../../assets/material/clipboard.svg");

const RESULT_ROW_HEIGHT: f32 = 32.0;
const RESULT_ROW_GAP: f32 = 1.0;
/// Width reserved for the results scrollbar; selected rows extend into
/// it so their highlight reaches the right edge.
const SCROLLBAR_GUTTER_WIDTH: f32 = 8.0;
const FILE_TYPE_WIDTH: f32 = 110.0;

/// Content size of the launcher in search mode.
const LAUNCHER_WINDOW_SIZE: (f32, f32) = (780.0, 480.0);
/// File search lists long names and paths, so it gets a wider, taller window.
const FILES_WINDOW_SIZE: (f32, f32) = (1280.0, 600.0);
/// The calculator keeps the search width but is taller for its history.
const CALCULATOR_WINDOW_SIZE: (f32, f32) = (780.0, 560.0);

/// How long an empty file search waits before saying nothing matched, so the
/// message does not flash between keystrokes.
const EMPTY_HINT_DELAY: Duration = Duration::from_millis(250);

/// Clamps a logical window size to the primary display, so per-mode sizes
/// cannot overflow small screens or large system text scaling. The native
/// resize path additionally clamps against the window's own monitor work
/// area; this covers window creation and the test-window fallback.
pub(crate) fn clamped_window_size(width: f32, height: f32, cx: &App) -> (f32, f32) {
    let Some(display) = cx.primary_display() else {
        return (width, height);
    };
    let valid = display.visible_bounds();
    let max_width = valid.size.width.to_f64() as f32;
    let max_height = valid.size.height.to_f64() as f32;

    (
        width.min(max_width).max(1.0),
        height.min(max_height).max(1.0),
    )
}

/// Native window handle, when the platform window has one.
pub(crate) fn window_hwnd_raw(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window).ok()?;

    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

pub(crate) fn runtime() -> &'static tokio::runtime::Handle {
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

actions!(
    pirsa_gpui,
    [
        NavigateUp,
        NavigateDown,
        NavigatePageUp,
        NavigatePageDown,
        NavigateTop,
        NavigateBottom,
        Activate,
        Hide,
        OpenSettings,
        Quit,
        Refresh,
        OpenFiles,
        ToggleClipboard,
        DeleteClipboard,
        NextFileFilter,
        PrevFileFilter,
        RevealSelected
    ]
);

mod theme;
mod theme_data;
use theme::{apply_corner_radius, apply_font, apply_theme};
mod root;
pub use root::{Root, Tab, TabPrev, open_window};
mod scrollbar;
use scrollbar::Scrollbar;
mod select;
pub(crate) use select::{IndexPath, SearchableVec, Select, SelectEvent, SelectState};
mod smooth_scroll;
use smooth_scroll::SmoothScroller;
mod calc_rows;
mod clipboard_capture;
mod input;
use input::{Input, InputEvent, InputState};
mod footer;
mod rows;
mod settings;
mod shell;

pub use settings::SettingsView;
pub use shell::run_app;

/// Initializes the GPUI Kit layers and Pirsa's launcher key bindings.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    bind_default_keys(cx);
}

fn bind_default_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", NavigateUp, None),
        KeyBinding::new("down", NavigateDown, None),
        KeyBinding::new("pageup", NavigatePageUp, None),
        KeyBinding::new("pagedown", NavigatePageDown, None),
        KeyBinding::new("home", NavigateTop, None),
        KeyBinding::new("end", NavigateBottom, None),
        KeyBinding::new("escape", Hide, None),
        KeyBinding::new("alt-l", OpenFiles, None),
        KeyBinding::new("alt-j", ToggleClipboard, None),
        KeyBinding::new("delete", DeleteClipboard, None),
        KeyBinding::new("ctrl-enter", RevealSelected, None),
        KeyBinding::new("tab", Tab, Some("PirsaRoot")),
        KeyBinding::new("shift-tab", TabPrev, Some("PirsaRoot")),
    ]);
    input::bind_keys(cx);
}

/// Rebinds every key from `settings` so binding edits take effect
/// immediately instead of at the next restart. GPUI has no per-binding
/// unbind, so this clears the keymap, re-runs init (component defaults
/// plus Pirsa's), binds the configured chords, and re-applies the
/// appearance the re-init may have reset.
pub fn rebind_all_keys(settings: &Settings, cx: &mut App) {
    cx.clear_key_bindings();
    init(cx);
    bind_configured_keys(settings, cx);
    apply_theme(settings.theme, cx);
    apply_font(settings.font, cx);
    apply_corner_radius(settings.corner_radius, cx);
}

fn gpui_keystroke(chord: &KeyChord) -> String {
    let mut parts = Vec::new();

    if chord.ctrl {
        parts.push("ctrl".to_owned());
    }
    if chord.alt {
        parts.push("alt".to_owned());
    }
    if chord.shift {
        parts.push("shift".to_owned());
    }
    if chord.logo {
        parts.push("win".to_owned());
    }

    let key = chord.key.to_ascii_lowercase();
    parts.push(if key == "esc" {
        "escape".to_owned()
    } else {
        key
    });
    parts.join("-")
}

/// Binds the configured launcher-local keys on top of the defaults.
pub fn bind_configured_keys(settings: &Settings, cx: &mut App) {
    bind_configured_key(settings, BindingAction::FileSearch, Box::new(OpenFiles), cx);
    bind_configured_key(
        settings,
        BindingAction::Clipboard,
        Box::new(ToggleClipboard),
        cx,
    );
    bind_configured_key(
        settings,
        BindingAction::NextFileFilter,
        Box::new(NextFileFilter),
        cx,
    );
    bind_configured_key(
        settings,
        BindingAction::PrevFileFilter,
        Box::new(PrevFileFilter),
        cx,
    );
    bind_configured_key(
        settings,
        BindingAction::Settings,
        Box::new(OpenSettings),
        cx,
    );
    bind_configured_key(settings, BindingAction::Quit, Box::new(Quit), cx);
    bind_configured_key(settings, BindingAction::Refresh, Box::new(Refresh), cx);
}

fn bind_configured_key(
    settings: &Settings,
    action: BindingAction,
    toggle: Box<dyn Action>,
    cx: &mut App,
) {
    let Some(chord) = settings.binding(action) else {
        return;
    };

    let keystroke = gpui_keystroke(chord);

    match KeyBinding::load(&keystroke, toggle, None, false, None, cx) {
        Ok(binding) => cx.bind_keys([binding]),
        Err(error) => pirsa_config::util::log(format!("could not bind {keystroke}: {error}")),
    }
}

/// The one launcher state shared by the launcher and settings views.
pub type LauncherState = Rc<RefCell<Launcher>>;

/// Wraps a launcher for sharing between views on the UI thread.
#[must_use]
pub fn shared_launcher(launcher: Launcher) -> LauncherState {
    Rc::new(RefCell::new(launcher))
}

#[allow(missing_debug_implementations)]
// View-local state flags (focus request, hiding, scroll fades); grouping
// them into an enum would obscure independent transitions.
#[allow(clippy::struct_excessive_bools)]
pub struct LauncherView {
    launcher: LauncherState,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    focus: FocusHandle,
    focus_input: bool,
    scroll: SmoothScroller,
    hiding: bool,
    /// Whether the results viewport has content hidden above or below.
    fade_top: bool,
    fade_bottom: bool,
    /// Query the empty-state hint delay was last started for.
    hint_query: String,
    /// Whether the current query has waited long enough for its hint.
    hint_ready: bool,
    /// Guards old timers from marking a newer query ready.
    hint_generation: u64,
}

/// Window-level commands an effect can request, mapped per host view:
/// the launcher hides itself where settings closes its own window.
pub(crate) enum WindowCommand {
    FocusLauncher,
    HideLauncher,
    OpenSettings(WindowId),
}

/// A GPUI view that executes launcher `Effect`s. Shared by the launcher
/// and settings views so effect handling cannot diverge between them.
pub(crate) trait EffectHost {
    fn focus_for_effect(&mut self);
    fn window_command(&mut self, command: WindowCommand);
    /// Called after Pirsa writes text to the clipboard, with the clipboard
    /// sequence number that write produced.
    fn clipboard_written(&mut self, _sequence: u32) {}
    fn apply_task_message(&mut self, message: Message, cx: &mut Context<'_, Self>)
    where
        Self: Sized;
}

pub(crate) fn execute_task<T: EffectHost + Render>(
    host: &mut T,
    task: Task,
    cx: &mut Context<'_, T>,
) {
    for effect in task.into_effects() {
        match effect {
            Effect::Exit => cx.quit(),
            Effect::Clipboard(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                host.clipboard_written(pirsa_platform::clipboard::sequence());
            }
            Effect::FocusInput => host.focus_for_effect(),
            Effect::LoadFont(choice) => load_font(choice, cx),
            Effect::Perform(future) => {
                let handle = runtime().clone();
                cx.spawn(async move |this, cx| match handle.spawn(future).await {
                    Ok(message) => {
                        this.update(cx, |host, cx| host.apply_task_message(message, cx))
                            .ok();
                    }
                    Err(error) => {
                        pirsa_config::util::log(format!("app task failed: {error}"));
                    }
                })
                .detach();
            }
            Effect::OpenLauncherWindow { visible, .. } => {
                if visible {
                    host.window_command(WindowCommand::FocusLauncher);
                }
            }
            Effect::FocusWindow(_) => host.window_command(WindowCommand::FocusLauncher),
            Effect::OpenSettingsWindow { id } => {
                host.window_command(WindowCommand::OpenSettings(id));
            }
            Effect::CloseWindow(_) => host.window_command(WindowCommand::HideLauncher),
            Effect::SetWindowMode(_, visible) => host.window_command(if visible {
                WindowCommand::FocusLauncher
            } else {
                WindowCommand::HideLauncher
            }),
        }
    }
}

impl EffectHost for LauncherView {
    fn focus_for_effect(&mut self) {
        self.focus_input = true;
    }

    fn window_command(&mut self, command: WindowCommand) {
        shell::request(match command {
            WindowCommand::FocusLauncher => shell::ShellCommand::FocusLauncher,
            WindowCommand::HideLauncher => shell::ShellCommand::HideLauncher,
            WindowCommand::OpenSettings(id) => shell::ShellCommand::OpenSettings(id),
        });
    }

    fn clipboard_written(&mut self, sequence: u32) {
        self.launcher
            .borrow_mut()
            .record_clipboard_own_write(sequence);
    }

    fn apply_task_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        self.apply_message(message, cx);
    }
}
impl LauncherView {
    pub fn with_launcher(
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        Self::with_shared_launcher(Rc::new(RefCell::new(launcher)), window, cx)
    }

    pub fn with_shared_launcher(
        launcher: LauncherState,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let query = launcher.borrow().query().to_owned();
        let hint_query = query.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type to search…")
                .default_value(query)
        });
        let focus = cx.focus_handle();

        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        let text = state.read(cx).value().to_string();
                        this.apply_action(AppAction::QueryChanged(text), window, cx);
                    }
                    InputEvent::PressEnter { .. } => {
                        this.apply_action(AppAction::ActivateSelected, window, cx);
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );

        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            let hidden_or_busy = {
                let launcher = this.launcher.borrow();
                !launcher.visible()
                    || this.hiding
                    || launcher.settings_ui().opening()
                    || launcher.settings_ui().window().is_some()
            };
            if window.is_window_active() || hidden_or_busy {
                return;
            }

            // Hiding the native window can itself report deactivation; guard
            // against re-entering hide while the first one is in flight.
            this.hiding = true;
            this.apply_action(AppAction::Hide, window, cx);
            this.hiding = false;
        });

        let input_focus = input.read(cx).focus_handle(cx).clone();
        window.focus(&input_focus, cx);

        Self {
            launcher,
            input,
            _subscriptions: vec![subscription, activation_subscription],
            focus,
            focus_input: true,
            scroll: SmoothScroller::new(),
            hiding: false,
            fade_top: false,
            fade_bottom: false,
            hint_query,
            hint_ready: true,
            hint_generation: 0,
        }
    }

    /// The shared launcher state, for views that must observe/update the
    /// same state instead of keeping a second `Launcher`.
    #[must_use]
    pub fn launcher_state(&self) -> LauncherState {
        Rc::clone(&self.launcher)
    }

    /// Read-only borrow of the shared launcher state.
    #[must_use]
    pub fn launcher(&self) -> std::cell::Ref<'_, Launcher> {
        self.launcher.borrow()
    }

    /// Mutable borrow of the shared launcher state, for shell/state update
    /// calls that are not exposed through the view's action methods.
    #[must_use]
    pub(crate) fn launcher_mut(&self) -> std::cell::RefMut<'_, Launcher> {
        self.launcher.borrow_mut()
    }

    pub(crate) fn start(&mut self, boot: Task, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.run_task(boot, cx);
        self.sync_input(window, cx);
        cx.notify();
    }

    /// Gives each mode its own window size: file search is larger, the
    /// calculator is smaller, and search keeps the original size.
    ///
    /// The native resize is deferred until the window borrow is released and
    /// keeps the window centered. GPUI is then told about the new bounds
    /// explicitly, so the next frame is laid out at the final size even if the
    /// platform's own resize callback was skipped while a window was borrowed.
    /// The test window has no native handle, so it falls back to GPUI's resize.
    fn resize_for_mode(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (width, height) = match self.launcher.borrow().mode() {
            LauncherMode::Files => FILES_WINDOW_SIZE,
            LauncherMode::Calculator => CALCULATOR_WINDOW_SIZE,
            LauncherMode::Search | LauncherMode::Clipboard => LAUNCHER_WINDOW_SIZE,
        };
        let (width, height) = clamped_window_size(width, height, cx);

        let desired = size(px(width), px(height));

        if window.viewport_size() == desired {
            return;
        }

        let Some(hwnd) = window_hwnd_raw(window) else {
            window.resize(desired);
            return;
        };

        let handle = window.window_handle();
        let scale = window.scale_factor();

        cx.defer(move |cx| {
            let _ = pirsa_platform::window::resize_content_centered(hwnd, (width, height), scale);
            let _ = handle.update(cx, |_, window, cx| window.bounds_changed(cx));
        });
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<'_, Self>) {
        self.launcher.borrow_mut().set_visible(visible);

        if visible {
            self.focus_input = true;
        }

        cx.notify();
    }

    #[must_use]
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn input_focus(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx).clone()
    }

    pub fn apply_action(
        &mut self,
        action: AppAction,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let was_mode = self.launcher.borrow().mode();
        let task = self.launcher.borrow_mut().update(Message::Ui(action));
        self.scroll_selected_into_view();
        self.run_task(task, cx);
        self.sync_input(window, cx);
        self.refresh_empty_hint(window, cx);

        if was_mode != self.launcher.borrow().mode() {
            self.resize_for_mode(window, cx);
        }

        cx.notify();
    }

    /// Keeps the keyboard-selected row inside the visible part of the list.
    /// Rows have a fixed height, so the target offset can be computed without
    /// reading child layout. The scroll glides to the target over the next
    /// frames (started from `render`) instead of jumping.
    fn scroll_selected_into_view(&mut self) {
        let (row_top, row_bottom) = {
            let launcher = self.launcher.borrow();
            if launcher.mode() == LauncherMode::Calculator {
                let Some(index) = launcher.calculator().history_selected() else {
                    return;
                };
                let row_top = px(RESULT_ROW_HEIGHT) * index as f32;
                (row_top, row_top + px(RESULT_ROW_HEIGHT))
            } else {
                let stride = px(RESULT_ROW_HEIGHT + RESULT_ROW_GAP);
                let row_top = stride * launcher.selected() as f32;
                (row_top, row_top + px(RESULT_ROW_HEIGHT))
            }
        };

        let viewport = self.scroll.bounds().size.height;
        if viewport <= px(0.) {
            return;
        }

        // Judge visibility at the scroll destination, not the lagging
        // animated position: with an animation in flight, the selected
        // row may already be inside the current viewport yet end up
        // outside it once the scroll settles (or vice versa when the
        // animation is heading the other way). Rows visible at the
        // destination need no new scroll, so the animation continues.
        let destination = self.scroll.destination_position();
        if row_top < destination {
            self.scroll.scroll_to(row_top);
        } else if row_bottom > destination + viewport {
            self.scroll.scroll_to(row_bottom - viewport);
        }
    }

    /// Rows per page for PageUp/PageDown: the visible row count from the
    /// results viewport height and the mode's row stride (calculator
    /// history rows have no gap). At least 1 before first layout.
    pub(crate) fn page_rows(&self) -> i32 {
        let stride = if self.launcher().mode() == LauncherMode::Calculator {
            RESULT_ROW_HEIGHT
        } else {
            RESULT_ROW_HEIGHT + RESULT_ROW_GAP
        };
        let viewport = f32::from(self.scroll.bounds().size.height);
        (viewport / stride).floor().clamp(1.0, 1_000.0) as i32
    }

    /// Runs one step of the results-list scroll animation per frame until
    /// it settles. Started from `render`, which always has a window.
    fn schedule_scroll_tick(window: &mut Window, cx: &mut Context<'_, Self>) {
        smooth_scroll::schedule_tick(cx, window, |this, _window, cx| {
            let running = this.scroll.tick();
            if running {
                cx.notify();
            }
            running
        });
    }

    /// Wheel over the results: GPUI has already applied the delta to the
    /// offset by the time this runs, so the scroller undoes it and glides
    /// to the destination instead. The next render starts the tick loop.
    fn on_results_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.scroll.wheel_event(event, window);
        cx.notify();
    }

    /// Restarts the empty-hint delay whenever the query changes.
    fn refresh_empty_hint(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let query = self.launcher.borrow().query().to_owned();
        if query == self.hint_query {
            return;
        }

        self.hint_query = query;
        self.hint_ready = false;
        self.hint_generation = self.hint_generation.wrapping_add(1);
        let generation = self.hint_generation;

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(EMPTY_HINT_DELAY).await;
            this.update_in(cx, |this, _window, cx| {
                if this.hint_generation == generation {
                    this.hint_ready = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Applies a captured clipboard text without a window borrow: the
    /// query does not change, so no input sync or resize is needed.
    pub fn apply_captured_clipboard(
        &mut self,
        text: String,
        sequence: u32,
        cx: &mut Context<'_, Self>,
    ) {
        let task = self
            .launcher
            .borrow_mut()
            .update(Message::ClipboardCaptured { text, sequence });
        self.run_task(task, cx);
        cx.notify();
    }

    fn sync_input(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let query = self.launcher.borrow().query().to_owned();
        if self.input.read(cx).value() != query.as_str() {
            self.input
                .update(cx, |input, cx| input.set_value(query, window, cx));
        }
    }

    fn run_task(&mut self, task: Task, cx: &mut Context<'_, Self>) {
        execute_task(self, task, cx);
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        let task = self.launcher.borrow_mut().update(message);
        self.scroll_selected_into_view();
        execute_task(self, task, cx);
        cx.notify();
    }
}

fn entry_kind(target: &LaunchTarget) -> &'static str {
    match target {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}

pub(crate) fn load_font<T: Render>(choice: FontChoice, cx: &mut Context<'_, T>) {
    if !matches!(choice, FontChoice::Custom { .. }) {
        return;
    }

    // Reading font files is disk I/O; keep it off the UI thread and hand
    // the bytes to the text system only when they are ready.
    let name = choice.name();
    cx.spawn(async move |this, cx| {
        // GPUI's executor does not run inside the Tokio runtime, so the
        // blocking lookup goes through the explicit runtime handle
        // (like Effect::Perform) instead of tokio::task::spawn_blocking,
        // which panics without a reactor context.
        let files = runtime()
            .spawn_blocking(move || pirsa_platform::local_fonts().files_for_family(name))
            .await
            .unwrap_or_default();

        if files.is_empty() {
            return;
        }

        this.update(cx, move |_, cx| {
            let _ = cx
                .text_system()
                .add_fonts(files.into_iter().map(Cow::Owned).collect());
        })
        .ok();
    })
    .detach();
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Palette {
    background: Hsla,
    foreground: Hsla,
    muted: Hsla,
    border: Hsla,
    accent: Hsla,
    secondary: Hsla,
    danger: Hsla,
    /// Small-surface radius (half the base tier), from the corner radius preset.
    radius_sm: Pixels,
    /// Base radius for controls and medium surfaces.
    radius_md: Pixels,
    /// Radius for large surfaces such as cards.
    radius_lg: Pixels,
    /// Pill radius; zero when the preset is Square.
    radius_full: Pixels,
    /// Radius for the window corners themselves.
    window_radius: Pixels,
}

impl Palette {
    pub(crate) fn new(cx: &App) -> Self {
        let state = theme::ThemeState::global(cx);
        let colors = state.colors;
        let radius = state.corner_radius;
        Self {
            background: colors.background,
            foreground: colors.foreground,
            muted: colors.muted_foreground,
            border: colors.border,
            accent: colors.accent,
            secondary: colors.secondary,
            danger: colors.danger,
            // Same tier derivation the kit theme used: sm is half the
            // base radius, md the base, lg the large tier, full a pill
            // unless the preset is Square.
            radius_sm: px(radius.radius() / 2.),
            radius_md: px(radius.radius()),
            radius_lg: px(radius.radius_lg()),
            radius_full: if radius == CornerRadius::Square {
                px(0.)
            } else {
                px(9999.)
            },
            window_radius: px(radius.window_radius()),
        }
    }
}

/// One keycap, styled like a physical key: raised surface, a thicker darker
/// bottom edge, and a soft drop shadow.
pub(crate) fn kbd_chip(label: &str, palette: Palette) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(22.))
        .min_w(px(22.))
        .px(px(6.))
        .text_xs()
        .text_color(palette.foreground)
        .bg(palette.secondary)
        .border_1()
        .border_b_2()
        .border_color(palette.muted.opacity(0.45))
        .rounded(palette.radius_md)
        .shadow_2xs()
        .child(label.to_owned())
        .into_any_element()
}

/// A key combination as adjacent keycaps with no "+" separators, such as
/// `Ctrl` `K` for "Ctrl+K".
pub(crate) fn kbd_combo(label: &str, palette: Palette) -> AnyElement {
    let mut combo = div().flex().items_center().gap_1();

    for part in label.split('+').filter(|part| !part.is_empty()) {
        combo = combo.child(kbd_chip(part, palette));
    }

    combo.into_any_element()
}
#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Theme;
    use gpui_kit::{KeyBinding, point, px};

    use super::Palette;
    use super::clipboard_capture::ClipboardCapture;
    use super::smooth_scroll::SmoothScroller;

    #[gpui_kit::test]
    fn unchanged_clipboard_yields_nothing(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut capture = ClipboardCapture::new();
            assert!(capture.take_new_text(cx).is_none());
        });
    }

    fn contrast_rgb_of(color: gpui_kit::Hsla) -> (f64, f64, f64) {
        let rgba = gpui_kit::Rgba::from(color);
        (f64::from(rgba.r), f64::from(rgba.g), f64::from(rgba.b))
    }

    fn contrast_luminance(rgb: (f64, f64, f64)) -> f64 {
        let lin = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(rgb.0) + 0.7152 * lin(rgb.1) + 0.0722 * lin(rgb.2)
    }

    fn contrast_ratio(fg: gpui_kit::Hsla, bg: gpui_kit::Hsla) -> f64 {
        let (a, b) = (
            contrast_luminance(contrast_rgb_of(fg)),
            contrast_luminance(contrast_rgb_of(bg)),
        );
        let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// WCAG contrast floors for every bundled theme. Foreground text meets
    /// AA for normal text (4.5:1). Muted text, accent, and danger use 3:1
    /// (AA large-text / non-text): muted is deliberately secondary in every
    /// upstream palette, and 4.5:1 would collapse it into the foreground;
    /// accent and danger carry UI meaning rather than body text. Borders
    /// are decorative and exempt.
    #[test]
    fn theme_text_contrast_meets_floors() {
        use super::theme_data::theme_spec;

        let mut violations = Vec::new();
        for choice in ThemeChoice::ALL {
            let (_, colors) = theme_spec(*choice);
            for (pair, ratio_value, floor) in [
                (
                    "foreground/background",
                    contrast_ratio(colors.foreground, colors.background),
                    4.5,
                ),
                (
                    "muted/background",
                    contrast_ratio(colors.muted_foreground, colors.background),
                    3.0,
                ),
                (
                    "muted/secondary",
                    contrast_ratio(colors.muted_foreground, colors.secondary),
                    3.0,
                ),
                (
                    "accent/background",
                    contrast_ratio(colors.accent, colors.background),
                    3.0,
                ),
                (
                    "danger/background",
                    contrast_ratio(colors.danger, colors.background),
                    3.0,
                ),
            ] {
                if ratio_value < floor {
                    violations.push(format!(
                        "{}: {pair} is {ratio_value:.2} (< {floor})",
                        choice.label()
                    ));
                }
            }
        }

        assert!(
            violations.is_empty(),
            "theme contrast violations:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn calculator_expressions_display_division_as_divide_sign() {
        use super::calc_rows::display_expression;

        assert_eq!(display_expression("3/1"), "3÷1");
        assert_eq!(display_expression("10 / 2 + 1"), "10 ÷ 2 + 1");
        assert_eq!(display_expression("2 * 3"), "2 * 3");
    }

    use pirsa_config::BindingAction;
    use pirsa_config::settings::{CornerRadius, Settings, ThemeChoice};

    #[gpui_kit::test]
    fn default_local_chords_render_as_valid_gpui_keystrokes(cx: &mut TestAppContext) {
        let settings = Settings::default();

        for action in [
            BindingAction::FileSearch,
            BindingAction::Clipboard,
            BindingAction::NextFileFilter,
            BindingAction::PrevFileFilter,
            BindingAction::Settings,
            BindingAction::Quit,
            BindingAction::Refresh,
        ] {
            let chord = settings.binding(action).expect("default binding");
            let keystroke = super::gpui_keystroke(chord);
            let result = cx.update(|cx| {
                KeyBinding::load(
                    &keystroke,
                    Box::new(super::OpenSettings),
                    None,
                    false,
                    None,
                    cx,
                )
            });
            assert!(
                result.is_ok(),
                "{keystroke} should be a valid GPUI keystroke"
            );
        }
    }

    #[test]
    fn runtime_runs_tokio_time() {
        let value = super::runtime().block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            42
        });

        assert_eq!(value, 42);
    }

    fn snapshot(cx: &mut TestAppContext) -> (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla) {
        cx.update(|cx| {
            let palette = Palette::new(cx);
            (palette.background, palette.foreground, palette.accent)
        })
    }

    #[gpui_kit::test]
    fn corner_radius_preset_scales_theme_radii(cx: &mut TestAppContext) {
        cx.update(super::init);

        for choice in CornerRadius::ALL {
            cx.update(|cx| super::apply_corner_radius(*choice, cx));
            cx.update(|cx| {
                // Pirsa's own palette tiers…
                let palette = Palette::new(cx);
                assert_eq!(palette.radius_md, px(choice.radius()), "{choice}");
                assert_eq!(palette.radius_lg, px(choice.radius_lg()), "{choice}");
                assert_eq!(palette.window_radius, px(choice.window_radius()), "{choice}");
                if *choice == CornerRadius::Square {
                    assert_eq!(palette.radius_full, px(0.));
                }
                // …and the kit theme (still used by kit Input/Select).
                let theme = Theme::global(cx);
                assert_eq!(theme.radius, px(choice.radius()), "{choice}");
                assert_eq!(theme.radius_lg, px(choice.radius_lg()), "{choice}");
                assert_eq!(theme.window_radius, px(choice.window_radius()), "{choice}");
                if *choice == CornerRadius::Square {
                    assert_eq!(theme.radius_full(), px(0.));
                }
            });
        }

        // A theme change reloads the mode config but must keep the preset.
        cx.update(|cx| super::apply_corner_radius(CornerRadius::Large, cx));
        cx.update(|cx| super::apply_theme(ThemeChoice::Nord, cx));
        cx.update(|cx| {
            let palette = Palette::new(cx);
            assert_eq!(palette.radius_md, px(CornerRadius::Large.radius()));
            assert_eq!(palette.window_radius, px(CornerRadius::Large.window_radius()));
            let theme = Theme::global(cx);
            assert_eq!(theme.radius, px(CornerRadius::Large.radius()));
            assert_eq!(theme.window_radius, px(CornerRadius::Large.window_radius()));
        });
    }

    #[gpui_kit::test]
    fn named_themes_have_distinct_colors(cx: &mut TestAppContext) {
        cx.update(super::init);

        cx.update(|cx| super::apply_theme(ThemeChoice::Dark, cx));
        let dark = snapshot(cx);

        cx.update(|cx| super::apply_theme(ThemeChoice::TokyoNight, cx));
        let tokyo = snapshot(cx);

        cx.update(|cx| super::apply_theme(ThemeChoice::Nord, cx));
        let nord = snapshot(cx);

        assert_ne!(dark, tokyo, "Tokyo Night should differ from Dark");
        assert_ne!(tokyo, nord, "Nord should differ from Tokyo Night");

        let mut seen = Vec::new();
        for choice in ThemeChoice::ALL {
            cx.update(|cx| super::apply_theme(*choice, cx));
            let colors = snapshot(cx);
            assert!(
                !seen.contains(&colors),
                "{} should differ from every other theme",
                choice.label()
            );
            seen.push(colors);
        }
    }

    fn settle_scroll(scroller: &mut SmoothScroller) {
        for _ in 0..200 {
            if !scroller.tick() {
                return;
            }
        }
        panic!("scroll animation did not settle");
    }

    #[test]
    fn smooth_scroll_to_chases_the_target_over_frames() {
        let mut scroller = SmoothScroller::new();
        scroller.scroll_to(px(100.));

        assert!(scroller.tick(), "first tick is still animating");
        let mid = scroller.position();
        assert!(
            mid > px(0.) && mid < px(100.),
            "first tick moves part-way, got {mid:?}"
        );

        settle_scroll(&mut scroller);
        assert_eq!(scroller.position(), px(100.));
        assert!(!scroller.tick(), "settled scroller stays idle");
    }

    #[test]
    fn smooth_destination_tracks_the_target_while_animating() {
        let mut scroller = SmoothScroller::new();
        assert_eq!(scroller.destination_position(), px(0.));

        scroller.scroll_to(px(100.));
        assert_eq!(scroller.position(), px(0.), "position lags the target");
        assert_eq!(
            scroller.destination_position(),
            px(100.),
            "destination is where the animation will settle"
        );

        settle_scroll(&mut scroller);
        assert_eq!(scroller.destination_position(), px(100.));
        assert_eq!(scroller.destination_position(), scroller.position());
    }

    #[test]
    fn smooth_wheel_undoes_the_native_delta_then_settles_on_it() {
        let mut scroller = SmoothScroller::new();
        // GPUI's built-in handler applies the delta first: scrolling down
        // by 160px moves offset.y to -160.
        scroller.handle().set_offset(point(px(0.), px(-160.)));
        scroller.wheel(px(-160.));

        assert_eq!(
            scroller.position(),
            px(0.),
            "pre-delta position is restored in the same dispatch"
        );

        settle_scroll(&mut scroller);
        assert_eq!(scroller.position(), px(160.));
    }

    #[test]
    fn smooth_wheel_accumulates_onto_an_animation_in_flight() {
        let mut scroller = SmoothScroller::new();
        scroller.handle().set_offset(point(px(0.), px(-160.)));
        scroller.wheel(px(-160.));
        assert!(scroller.tick());
        assert!(scroller.tick());

        // Another notch while still gliding: GPUI applies it on top of
        // the animated position.
        let animated = scroller.position();
        scroller
            .handle()
            .set_offset(point(px(0.), -(animated + px(160.))));
        scroller.wheel(px(-160.));

        settle_scroll(&mut scroller);
        assert_eq!(scroller.position(), px(320.));
    }

    #[test]
    fn smooth_wheel_up_at_the_top_stays_put() {
        let mut scroller = SmoothScroller::new();
        scroller.handle().set_offset(point(px(0.), px(160.)));
        assert!(!scroller.wheel(px(160.)), "clamped wheel is not consumed");

        assert_eq!(scroller.position(), px(0.));
        assert!(!scroller.tick(), "no animation towards a clamped target");
    }

    #[test]
    fn smooth_external_offset_change_cancels_the_chase() {
        let mut scroller = SmoothScroller::new();
        scroller.scroll_to(px(200.));
        assert!(scroller.tick());

        // A scrollbar drag (or relayout clamp) moves the offset directly.
        scroller.handle().set_offset(point(px(0.), px(-50.)));

        assert!(!scroller.tick(), "animation gives up");
        assert_eq!(scroller.position(), px(50.), "external position stands");
    }

    #[test]
    fn smooth_reduced_motion_snaps_straight_to_the_target() {
        let mut scroller = SmoothScroller::new();
        scroller.set_reduced_motion(true);
        scroller.scroll_to(px(100.));

        assert!(!scroller.tick(), "reduced motion does not animate");
        assert_eq!(scroller.position(), px(100.));
    }
}
