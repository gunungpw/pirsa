//! GPUI launcher view for Pirsa (Phase 2).
//!
//! The state machine lives in `pirsa::app`; this crate owns only rendering and
//! translating GPUI events into `AppAction` / `SettingsAction`.

use std::borrow::Cow;
use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::ThemeMode;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use pirsa::app::{AppAction, Effect, FileFilter, Launcher, LauncherMode, Message, Task};
use pirsa_calc::CalcSpanKind;
use pirsa_config::settings::{FontChoice, Settings, ThemeChoice};
use pirsa_config::{BindingAction, KeyChord};
use pirsa_core::{AppEntry, LaunchTarget, ResultRow};

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

const ICON_SETTINGS: &[u8] = include_bytes!("../../../assets/material/settings.svg");
const ICON_QUIT: &[u8] = include_bytes!("../../../assets/material/power_settings_new.svg");
const ICON_CLOSE: &[u8] = include_bytes!("../../../assets/material/close.svg");

const RESULT_ROW_HEIGHT: f32 = 32.0;
const RESULT_ROW_GAP: f32 = 1.0;
const FILE_TYPE_WIDTH: f32 = 110.0;

/// Content size of the launcher in search mode.
const LAUNCHER_WINDOW_SIZE: (f32, f32) = (780.0, 480.0);
/// File search lists long names and paths, so it gets a wider, taller window.
const FILES_WINDOW_SIZE: (f32, f32) = (1024.0, 600.0);
/// The calculator keeps the search width but is taller for its history.
const CALCULATOR_WINDOW_SIZE: (f32, f32) = (780.0, 560.0);

/// How long an empty file search waits before saying nothing matched, so the
/// message does not flash between keystrokes.
const EMPTY_HINT_DELAY: Duration = Duration::from_millis(250);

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
        Activate,
        Hide,
        OpenSettings,
        Quit,
        Refresh,
        ToggleFiles,
        RevealSelected
    ]
);

mod theme;
use theme::{apply_font, apply_theme};
mod rows;
use rows::{app_row, expression_element, file_row, footer_hint, value_with_tag_element};
mod settings;
mod shell;

pub use settings::SettingsView;
pub use shell::run_app;

/// Initializes the GPUI Kit layers and Pirsa's launcher key bindings.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    cx.bind_keys([
        KeyBinding::new("up", NavigateUp, None),
        KeyBinding::new("down", NavigateDown, None),
        KeyBinding::new("escape", Hide, None),
        KeyBinding::new("tab", OpenSettings, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("f5", Refresh, None),
        KeyBinding::new("alt-l", ToggleFiles, None),
        KeyBinding::new("ctrl-enter", RevealSelected, None),
    ]);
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
pub(crate) fn bind_configured_keys(settings: &Settings, cx: &mut App) {
    let Some(chord) = settings.binding(BindingAction::FileSearch) else {
        return;
    };

    let keystroke = gpui_keystroke(chord);

    match KeyBinding::load(&keystroke, Box::new(ToggleFiles), None, false, None, cx) {
        Ok(binding) => cx.bind_keys([binding]),
        Err(error) => pirsa_config::util::log(format!("could not bind {keystroke}: {error}")),
    }
}

#[allow(missing_debug_implementations)]
pub struct LauncherView {
    pub launcher: Launcher,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    focus: FocusHandle,
    focus_input: bool,
    scroll: ScrollHandle,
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

impl LauncherView {
    pub fn new(settings: Settings, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        Self::with_launcher(Launcher::empty(settings), window, cx)
    }

    pub fn with_launcher(
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let query = launcher.query.clone();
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
            if window.is_window_active() || !this.launcher.visible || this.hiding {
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
            scroll: ScrollHandle::new(),
            hiding: false,
            fade_top: false,
            fade_bottom: false,
            hint_query,
            hint_ready: true,
            hint_generation: 0,
        }
    }

    pub(crate) fn start(&mut self, boot: Task, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.run_task(boot, cx);
        self.sync_input(window, cx);
        cx.notify();
    }

    pub fn open_files(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.apply_action(AppAction::OpenFiles, window, cx);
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
        let (width, height) = match self.launcher.mode {
            LauncherMode::Files => FILES_WINDOW_SIZE,
            LauncherMode::Calculator => CALCULATOR_WINDOW_SIZE,
            LauncherMode::Search => LAUNCHER_WINDOW_SIZE,
        };

        let Some(hwnd) = window_hwnd_raw(window) else {
            let desired = size(px(width), px(height));

            if window.viewport_size() != desired {
                window.resize(desired);
            }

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
        self.launcher.visible = visible;
        self.launcher.focused = visible;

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
        let was_mode = self.launcher.mode;
        let task = self.launcher.update(Message::Ui(action));
        self.scroll_selected_into_view();
        self.run_task(task, cx);
        self.sync_input(window, cx);
        self.refresh_empty_hint(window, cx);

        if was_mode != self.launcher.mode {
            self.resize_for_mode(window, cx);
        }

        cx.notify();
    }

    /// Keeps the keyboard-selected row inside the visible part of the list.
    /// Rows have a fixed height, so the target offset can be computed without
    /// reading child layout.
    fn scroll_selected_into_view(&self) {
        if self.launcher.mode == LauncherMode::Calculator {
            return;
        }

        let viewport = self.scroll.bounds().size.height;
        if viewport <= px(0.) {
            return;
        }

        let stride = px(RESULT_ROW_HEIGHT + RESULT_ROW_GAP);
        let row_top = stride * self.launcher.selected as f32;
        let row_bottom = row_top + px(RESULT_ROW_HEIGHT);
        let current = -self.scroll.offset().y;
        let mut target = current;

        if row_top < current {
            target = row_top;
        } else if row_bottom > current + viewport {
            target = row_bottom - viewport;
        }

        if (target - current).abs() > px(0.5) {
            self.scroll.set_offset(point(px(0.), -target));
        }
    }

    /// Restarts the empty-hint delay whenever the query changes.
    fn refresh_empty_hint(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.launcher.query == self.hint_query {
            return;
        }

        self.hint_query = self.launcher.query.clone();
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

    fn sync_input(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let value = self.input.read(cx).value().to_string();

        if value != self.launcher.query {
            let query = self.launcher.query.clone();
            self.input
                .update(cx, |input, cx| input.set_value(query, window, cx));
        }
    }

    fn run_task(&mut self, task: Task, cx: &mut Context<'_, Self>) {
        for effect in task.into_effects() {
            self.run_effect(effect, cx);
        }
    }

    fn run_effect(&mut self, effect: Effect, cx: &mut Context<'_, Self>) {
        match effect {
            Effect::Exit => cx.quit(),
            Effect::Clipboard(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Effect::FocusInput | Effect::EnsureFocusLater => self.focus_input = true,
            Effect::LoadFont(choice) => load_font(choice, cx),
            Effect::Perform(future) => {
                let handle = runtime().clone();
                cx.spawn(async move |this, cx| {
                    let message = handle.spawn(future).await.expect("app task panicked");
                    this.update(cx, |this, cx| this.apply_message(message, cx))
                        .ok();
                })
                .detach();
            }
            Effect::OpenLauncherWindow { visible, .. } => {
                if visible {
                    shell::request(shell::ShellCommand::FocusLauncher);
                }
            }
            Effect::FocusWindow(_) => {
                shell::request(shell::ShellCommand::FocusLauncher);
            }
            Effect::OpenSettingsWindow { .. } => {
                shell::request(shell::ShellCommand::OpenSettings);
            }
            Effect::CloseWindow(_) => {
                shell::request(shell::ShellCommand::HideLauncher);
            }
            Effect::SetWindowMode(_, visible) => {
                shell::request(if visible {
                    shell::ShellCommand::FocusLauncher
                } else {
                    shell::ShellCommand::HideLauncher
                });
            }
        }
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        let task = self.launcher.update(message);
        self.scroll_selected_into_view();

        for effect in task.into_effects() {
            self.run_effect(effect, cx);
        }

        cx.notify();
    }

    fn palette(cx: &App) -> Palette {
        Palette::new(cx)
    }

    fn search_row(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let clear = (!self.launcher.query.is_empty()).then(|| {
            div()
                .id("clear")
                .test_support()
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(palette.secondary))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(AppAction::ClearQuery, window, cx);
                }))
                .child(settings::material_icon(ICON_CLOSE, palette.muted, 16.))
        });

        let row = div()
            .id("search-row")
            .flex()
            .items_center()
            .gap_2()
            .px_6()
            .py_4()
            .child(
                Input::new(&self.input)
                    .id("search")
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .italic()
                    .text_xl()
                    // The default 32px input is too short for 20px italic
                    // text, which clips the descenders (the "y" in "Type").
                    .h_10()
                    .flex_1(),
            );

        match clear {
            Some(button) => row.child(button).into_any_element(),
            None => row.into_any_element(),
        }
    }

    fn section_label(&self, cx: &App) -> AnyElement {
        let palette = Self::palette(cx);
        let title = if self.launcher.indexing && self.launcher.apps.is_empty() {
            "Indexing…".to_owned()
        } else if self.launcher.query.trim().is_empty() {
            format!("Applications ({})", self.launcher.apps.len())
        } else {
            format!("Results ({})", self.launcher.rows.len())
        };

        div()
            .id("section-label")
            .test_support()
            .flex()
            .items_center()
            .px_4()
            .py_1()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted)
                    .font_family(self.launcher.settings.category_font.name().to_owned())
                    .child(title),
            )
            .into_any_element()
    }

    fn file_filter_bar(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut bar = div().flex().items_center().gap_1().px_4().pb_2();

        for filter in FileFilter::ALL {
            let filter = *filter;
            let selected = self.launcher.file_filter == filter;

            bar = bar.child(
                div()
                    .id(format!("file-filter-{}", filter.label()))
                    .test_support()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .rounded_sm()
                    .bg(if selected {
                        palette.foreground
                    } else {
                        palette.background
                    })
                    .text_color(if selected {
                        palette.background
                    } else {
                        palette.muted
                    })
                    .cursor_pointer()
                    .hover(|style| {
                        if selected {
                            style
                        } else {
                            style.bg(palette.secondary).text_color(palette.foreground)
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(AppAction::FileFilterChanged(filter), window, cx);
                    }))
                    .child(filter.label()),
            );
        }

        bar.into_any_element()
    }

    fn body(&self, _window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.launcher.mode == LauncherMode::Calculator {
            return self.calculator_history(cx);
        }

        if self.launcher.rows.is_empty() {
            return self.empty_state(cx);
        }

        self.result_list(cx)
    }

    fn result_list(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut list = div().flex().flex_col().gap(px(RESULT_ROW_GAP));

        for (position, row) in self
            .launcher
            .rows
            .iter()
            .take(self.launcher.result_limit())
            .enumerate()
        {
            let selected = position == self.launcher.selected;

            let row = match *row {
                ResultRow::App(index) => self.launcher.apps.get(index).map(|app| {
                    app_row(
                        app,
                        position,
                        selected,
                        palette,
                        self.launcher.settings.app_name_font.name().to_owned(),
                        cx,
                    )
                }),
                ResultRow::File(index) => self
                    .launcher
                    .files
                    .get(index)
                    .map(|file| file_row(file, position, selected, palette, cx)),
            };

            if let Some(row) = row {
                list = list.child(row);
            }
        }

        list.into_any_element()
    }

    fn empty_state(&self, cx: &App) -> AnyElement {
        let palette = Self::palette(cx);
        let (title, subtitle) = if self.launcher.mode == LauncherMode::Files {
            if self.launcher.indexing && self.launcher.files.is_empty() {
                (
                    "Indexing files…".to_owned(),
                    "Results will appear in a moment.".to_owned(),
                )
            } else if self.launcher.query.trim().is_empty() {
                (
                    "Search files and folders".to_owned(),
                    "Type a name to search your indexed files.".to_owned(),
                )
            } else if !self.hint_ready {
                // Still within the debounce window: show nothing rather than
                // flashing a no-match message before results arrive.
                return div()
                    .id("empty-files-waiting")
                    .test_support()
                    .h(px(320.))
                    .into_any_element();
            } else {
                (
                    format!("No files match “{}”", self.launcher.query.trim()),
                    "Try a different name or filter.".to_owned(),
                )
            }
        } else if self.launcher.indexing {
            (
                "Indexing Start Menu…".to_owned(),
                "Apps will appear in a moment.".to_owned(),
            )
        } else if self.launcher.apps.is_empty() {
            (
                "No apps indexed".to_owned(),
                "Press F5 to scan the Start Menu again.".to_owned(),
            )
        } else {
            (
                format!("No matches for “{}”", self.launcher.query.trim()),
                "Try a different name, or press Esc to close.".to_owned(),
            )
        };

        let id = if self.launcher.mode == LauncherMode::Files {
            if self.launcher.query.trim().is_empty() {
                "empty-files-idle"
            } else {
                "empty-files-no-match"
            }
        } else {
            "empty-apps"
        };

        div()
            .id(id)
            .test_support()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h(px(320.))
            .gap_2()
            .child(div().text_lg().child(title))
            .child(div().text_sm().text_color(palette.muted).child(subtitle))
            .into_any_element()
    }
    /// Fixed calculator card: expression and result with badges, edge to edge.
    fn calculator_card(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let card_id = if self.launcher.calc.is_some() {
            "calc-result"
        } else {
            "calc-placeholder"
        };

        let mut card = div()
            .id(card_id)
            .test_support()
            .flex()
            .items_center()
            .justify_between()
            .py_4()
            .px_4()
            .bg(palette.secondary)
            .border_1()
            .border_color(palette.border);

        if let Some(calc) = &self.launcher.calc {
            card = card
                .aria_label(calc.primary.clone())
                .child(div().flex_1().child(value_with_tag_element(
                    "Expression",
                    expression_element(calc, palette, window).into_any_element(),
                    palette.warning,
                )))
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(
                    div().flex_1().justify_end().child(value_with_tag_element(
                        "Result",
                        div()
                            .text_2xl()
                            .child(calc.primary.clone())
                            .into_any_element(),
                        palette.foreground,
                    )),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(AppAction::CopyCalc, window, cx);
                }));
        } else {
            card = card
                .child(
                    div().flex_1().child(value_with_tag_element(
                        "Expression",
                        div()
                            .text_2xl()
                            .text_color(palette.muted)
                            .child("...")
                            .into_any_element(),
                        palette.muted,
                    )),
                )
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(
                    div().flex_1().justify_end().child(value_with_tag_element(
                        "Result",
                        div()
                            .text_2xl()
                            .text_color(palette.muted)
                            .child("...")
                            .into_any_element(),
                        palette.muted,
                    )),
                );
        }

        card.into_any_element()
    }

    /// Fixed label above the scrolling history list.
    fn history_header(cx: &App) -> AnyElement {
        let palette = Self::palette(cx);

        div()
            .px_4()
            .pt_2()
            .pb_2()
            .text_sm()
            .text_color(palette.muted)
            .child("History")
            .into_any_element()
    }

    /// Scrollable calculator history with the same row rhythm as the lists.
    fn calculator_history(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut body = div().flex().flex_col();

        if !self.launcher.calculator_history.is_empty() {
            for (index, entry) in self
                .launcher
                .calculator_history
                .iter()
                .take(self.launcher.result_limit())
                .enumerate()
            {
                body = body.child(
                    div()
                        .id(format!("history-{index}"))
                        .test_support()
                        .aria_label(entry.expression.clone())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .h(px(RESULT_ROW_HEIGHT))
                        .px_4()
                        .text_color(palette.foreground)
                        .when(index % 2 == 1, |row| {
                            row.bg(palette.secondary.opacity(0.35))
                        })
                        .hover(|style| style.bg(palette.secondary))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_action(AppAction::CopyCalcHistory(index), window, cx);
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(entry.expression.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_sm()
                                .text_color(palette.muted)
                                .child(entry.primary.clone()),
                        ),
                );
            }
        }

        body.into_any_element()
    }
    fn footer(mode: LauncherMode, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);

        let mut actions = div().flex().items_center().gap_3();

        match mode {
            LauncherMode::Files => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Open",
                        palette.foreground,
                        Some("↩".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-reveal",
                        "Reveal",
                        palette.muted,
                        Some("Ctrl+↩".to_owned()),
                        palette,
                        AppAction::RevealSelected,
                        cx,
                    ));
            }
            LauncherMode::Calculator => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Copy Answer",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::CopyCalc,
                    cx,
                ));
            }
            LauncherMode::Search => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Open",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::ActivateSelected,
                    cx,
                ));
            }
        }

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_2()
            .text_xs()
            .text_color(palette.muted)
            .child(actions)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("footer-settings")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(AppAction::OpenSettings, window, cx);
                            }))
                            .child(settings::material_icon(ICON_SETTINGS, palette.muted, 14.)),
                    )
                    .child(
                        div()
                            .id("footer-quit")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|_, _, _, cx| cx.quit()))
                            .child(settings::material_icon(ICON_QUIT, palette.muted, 14.)),
                    ),
            )
            .into_any_element()
    }
}

fn entry_kind(target: &LaunchTarget) -> &'static str {
    match target {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}

pub(crate) fn load_font(choice: FontChoice, cx: &mut Context<'_, LauncherView>) {
    register_font(choice, cx);
}

pub(crate) fn register_font(choice: FontChoice, cx: &mut App) {
    if !matches!(choice, FontChoice::Custom { .. }) {
        return;
    }

    let files = pirsa_platform::local_fonts().files_for_family(choice.name());

    if files.is_empty() {
        return;
    }

    let _ = cx
        .text_system()
        .add_fonts(files.into_iter().map(Cow::Owned).collect());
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
    warning: Hsla,
}

impl Palette {
    pub(crate) fn new(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            background: theme.background,
            foreground: theme.foreground,
            muted: theme.muted_foreground,
            border: theme.border,
            accent: theme.accent,
            secondary: theme.secondary,
            danger: theme.danger,
            warning: theme.warning,
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Theme;
    use pirsa_config::settings::ThemeChoice;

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
            let theme = Theme::global(cx);
            (theme.background, theme.foreground, theme.accent)
        })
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
    }
}
