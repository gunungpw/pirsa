//! GPUI launcher view for Pirsa (Phase 2).
//!
//! The state machine lives in `pirsa::app`; this crate owns only rendering and
//! translating GPUI events into `AppAction` / `SettingsAction`.

use std::borrow::Cow;
use std::sync::OnceLock;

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
const FILE_NAME_WIDTH: f32 = 260.0;
const FILE_TYPE_WIDTH: f32 = 110.0;

/// Runtime for the app's async tasks (debounce, scans, hotkeys).
///
/// GPUI has its own executor, but the state machine's futures use tokio time
/// and task APIs, so they must run inside a Tokio context.
/// Applies the configured theme to GPUI Kit, including its distinct colors.
pub(crate) fn apply_theme(choice: ThemeChoice, cx: &mut App) {
    let (mode, colors) = theme_spec(choice);
    // Preserve the user's font choice: `change` reloads the mode's config,
    // which can reset the family to the registered default.
    let font_family = component::Theme::global(cx).font_family.clone();

    component::Theme::change(mode, None, cx);
    component::Theme::update(cx, |theme| {
        theme.background = colors.background;
        theme.foreground = colors.foreground;
        theme.muted = colors.secondary;
        theme.muted_foreground = colors.muted_foreground;
        theme.border = colors.border;
        theme.accent = colors.accent;
        theme.accent_foreground = colors.background;
        theme.secondary = colors.secondary;
        theme.secondary_foreground = colors.foreground;
        theme.danger = colors.danger;
        theme.warning = colors.warning;
        theme.success = colors.success;
        theme.popover = colors.background;
        theme.popover_foreground = colors.foreground;
        theme.input = colors.border;
        theme.ring = colors.accent;
        theme.selection = colors.accent.alpha(0.25);
        theme.font_family = font_family;
        theme.window_radius = px(10.);
    });
}

/// The color set that gives each theme choice its own identity.
#[derive(Debug, Clone, Copy)]
struct ThemeColors {
    background: Hsla,
    foreground: Hsla,
    muted_foreground: Hsla,
    border: Hsla,
    accent: Hsla,
    secondary: Hsla,
    danger: Hsla,
    warning: Hsla,
    success: Hsla,
}

fn c(hex: u32) -> Hsla {
    Hsla::from(rgb(hex))
}

fn theme_spec(choice: ThemeChoice) -> (ThemeMode, ThemeColors) {
    use ThemeChoice::{
        CatppuccinLatte, CatppuccinMocha, Dark, Dracula, GruvboxDark, GruvboxLight, Light, Nord,
        SolarizedLight, TokyoNight, TokyoNightLight,
    };

    let colors = match choice {
        Light => ThemeColors {
            background: c(0x00ff_ffff),
            foreground: c(0x001f_2937),
            muted_foreground: c(0x006b_7280),
            border: c(0x00e5_e7eb),
            accent: c(0x0025_63eb),
            secondary: c(0x00f3_f4f6),
            danger: c(0x00dc_2626),
            warning: c(0x00d9_7706),
            success: c(0x0005_9669),
        },
        Dark => ThemeColors {
            background: c(0x0018_181b),
            foreground: c(0x00f4_f4f5),
            muted_foreground: c(0x00a1_a1aa),
            border: c(0x003f_3f46),
            accent: c(0x0060_a5fa),
            secondary: c(0x0027_272a),
            danger: c(0x00ef_4444),
            warning: c(0x00f5_9e0b),
            success: c(0x0010_b981),
        },
        Nord => ThemeColors {
            background: c(0x002e_3440),
            foreground: c(0x00d8_dee9),
            muted_foreground: c(0x0088_c0d0),
            border: c(0x004c_566a),
            accent: c(0x0088_c0d0),
            secondary: c(0x003b_4252),
            danger: c(0x00bf_616a),
            warning: c(0x00eb_cb8b),
            success: c(0x00a3_be8c),
        },
        Dracula => ThemeColors {
            background: c(0x0028_2a36),
            foreground: c(0x00f8_f8f2),
            muted_foreground: c(0x0062_72a4),
            border: c(0x0044_475a),
            accent: c(0x00bd_93f9),
            secondary: c(0x0034_3746),
            danger: c(0x00ff_5555),
            warning: c(0x00f1_fa8c),
            success: c(0x0050_fa7b),
        },
        GruvboxDark => ThemeColors {
            background: c(0x0028_2828),
            foreground: c(0x00eb_dbb2),
            muted_foreground: c(0x0092_8374),
            border: c(0x0050_4945),
            accent: c(0x00fe_8019),
            secondary: c(0x003c_3836),
            danger: c(0x00fb_4934),
            warning: c(0x00fa_bd2f),
            success: c(0x00b8_bb26),
        },
        CatppuccinMocha => ThemeColors {
            background: c(0x001e_1e2e),
            foreground: c(0x00cd_d6f4),
            muted_foreground: c(0x006c_7086),
            border: c(0x0031_3244),
            accent: c(0x00cb_a6f7),
            secondary: c(0x0031_3244),
            danger: c(0x00f3_8ba8),
            warning: c(0x00f9_e2af),
            success: c(0x00a6_e3a1),
        },
        TokyoNight => ThemeColors {
            background: c(0x001a_1b26),
            foreground: c(0x00c0_caf5),
            muted_foreground: c(0x0056_5f89),
            border: c(0x0029_2e42),
            accent: c(0x007a_a2f7),
            secondary: c(0x0024_283b),
            danger: c(0x00f7_768e),
            warning: c(0x00e0_af68),
            success: c(0x009e_ce6a),
        },
        SolarizedLight => ThemeColors {
            background: c(0x00fd_f6e3),
            foreground: c(0x0065_7b83),
            muted_foreground: c(0x0093_a1a1),
            border: c(0x00d3_d7cf),
            accent: c(0x0026_8bd2),
            secondary: c(0x00ee_e8d5),
            danger: c(0x00dc_322f),
            warning: c(0x00b5_8900),
            success: c(0x0085_9900),
        },
        GruvboxLight => ThemeColors {
            background: c(0x00fb_f1c7),
            foreground: c(0x003c_3836),
            muted_foreground: c(0x0092_8374),
            border: c(0x00d5_c4a1),
            accent: c(0x00af_3a03),
            secondary: c(0x00eb_dbb2),
            danger: c(0x00cc_241d),
            warning: c(0x00d7_9921),
            success: c(0x0079_840f),
        },
        CatppuccinLatte => ThemeColors {
            background: c(0x00ef_f1f5),
            foreground: c(0x004c_4f69),
            muted_foreground: c(0x008c_8fa1),
            border: c(0x00cc_d0da),
            accent: c(0x0088_39ef),
            secondary: c(0x00e6_e9ef),
            danger: c(0x00d2_0f39),
            warning: c(0x00df_8e1d),
            success: c(0x0040_a02b),
        },
        TokyoNightLight => ThemeColors {
            background: c(0x00ea_eaf0),
            foreground: c(0x0034_3b58),
            muted_foreground: c(0x006f_7692),
            border: c(0x00c0_c5d5),
            accent: c(0x0034_548a),
            secondary: c(0x00dc_e0ee),
            danger: c(0x00c5_3b53),
            warning: c(0x00a4_761c),
            success: c(0x0040_8564),
        },
    };

    let mode = match choice {
        Light | SolarizedLight | GruvboxLight | CatppuccinLatte | TokyoNightLight => {
            ThemeMode::Light
        }
        _ => ThemeMode::Dark,
    };

    (mode, colors)
}

/// Applies the selected body font to GPUI Kit.
pub(crate) fn apply_font(choice: FontChoice, cx: &mut App) {
    component::Theme::update(cx, |theme| {
        theme.font_family = choice.name().into();
    });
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

    pub fn open_calculator(&mut self, cx: &mut Context<'_, Self>) {
        let task = self.launcher.update(Message::Ui(AppAction::OpenCalculator));

        for effect in task.into_effects() {
            if matches!(effect, Effect::FocusInput | Effect::EnsureFocusLater) {
                self.focus_input = true;
            }
        }

        cx.notify();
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
        let task = self.launcher.update(Message::Ui(action));
        self.scroll_selected_into_view();
        self.run_task(task, cx);
        self.sync_input(window, cx);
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
                    .flex_1(),
            );

        match clear {
            Some(button) => row.child(button).into_any_element(),
            None => row.into_any_element(),
        }
    }

    fn section_label(&self, cx: &App) -> AnyElement {
        let palette = Self::palette(cx);
        let (title, count) = if self.launcher.mode == LauncherMode::Calculator {
            let count = if self.launcher.calc_error.is_some() {
                "ERROR"
            } else if self.launcher.calc.is_some() {
                "ENTER TO COPY"
            } else {
                "TYPE AN EXPRESSION"
            };
            ("Calculator".to_owned(), Some(count.to_owned()))
        } else if self.launcher.indexing && self.launcher.apps.is_empty() {
            ("Indexing…".to_owned(), None)
        } else if self.launcher.query.trim().is_empty() {
            (format!("Applications ({})", self.launcher.apps.len()), None)
        } else {
            (format!("Results ({})", self.launcher.rows.len()), None)
        };

        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .py_1()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted)
                    .font_family(self.launcher.settings.category_font.name().to_owned())
                    .child(title),
            );

        match count {
            Some(count) => row
                .child(div().text_xs().text_color(palette.muted).child(count))
                .into_any_element(),
            None => row.into_any_element(),
        }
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

        div()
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
        let card_id = if self.launcher.calc_error.is_some() {
            "calc-error"
        } else if self.launcher.calc.is_some() {
            "calc-result"
        } else {
            "calc-placeholder"
        };

        let mut card = div()
            .id(card_id)
            .test_support()
            .flex()
            .items_center()
            .justify_center()
            .gap_12()
            .py_6()
            .px_4()
            .bg(palette.secondary)
            .border_1()
            .border_color(palette.border);

        if let Some(error) = &self.launcher.calc_error {
            card = card
                .aria_label("Calculation error")
                .text_color(palette.danger)
                .child(div().child("Calculation error"))
                .child(div().text_sm().child(error.clone()));
        } else if let Some(calc) = &self.launcher.calc {
            card = card
                .aria_label(calc.primary.clone())
                .child(value_with_tag_element(
                    "Expression",
                    expression_element(calc, palette, window).into_any_element(),
                    palette.warning,
                ))
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(value_with_tag_element(
                    "Result",
                    div()
                        .text_2xl()
                        .child(calc.primary.clone())
                        .into_any_element(),
                    palette.foreground,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(AppAction::CopyCalc, window, cx);
                }));
        } else {
            card = card
                .child(value_with_tag_element(
                    "Expression",
                    div()
                        .text_2xl()
                        .text_color(palette.muted)
                        .child("...")
                        .into_any_element(),
                    palette.muted,
                ))
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(value_with_tag_element(
                    "Result",
                    div()
                        .text_2xl()
                        .text_color(palette.muted)
                        .child("...")
                        .into_any_element(),
                    palette.muted,
                ));
        }

        card.into_any_element()
    }

    /// Fixed label above the scrolling history list.
    fn history_header(cx: &App) -> AnyElement {
        let palette = Self::palette(cx);

        div()
            .px_4()
            .pt_4()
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
    fn footer(&self, mode: LauncherMode, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let settings = &self.launcher.settings;
        let calc_shortcut = settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label);
        let file_shortcut = settings
            .binding(BindingAction::FileSearch)
            .map(KeyChord::label);

        let mut actions = div().flex().items_center().gap_3();

        match mode {
            LauncherMode::Files => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Open",
                        palette.foreground,
                        Some("Enter".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-reveal",
                        "Reveal",
                        palette.muted,
                        Some("Ctrl+Enter".to_owned()),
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
                    Some("Enter".to_owned()),
                    palette,
                    AppAction::CopyCalc,
                    cx,
                ));
            }
            LauncherMode::Search => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Open",
                        palette.foreground,
                        Some("Enter".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-hide",
                        "Hide",
                        palette.muted,
                        Some("Esc".to_owned()),
                        palette,
                        AppAction::Hide,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-calc",
                        "Calc",
                        palette.muted,
                        calc_shortcut,
                        palette,
                        AppAction::ToggleCalculator,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-files",
                        "Files",
                        palette.muted,
                        file_shortcut,
                        palette,
                        AppAction::ToggleFiles,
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

fn footer_hint(
    id: &'static str,
    label: &'static str,
    color: Hsla,
    shortcut: Option<String>,
    palette: Palette,
    action: AppAction,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(palette.secondary))
        .when_some(shortcut, |row, key| row.child(Kbd::label(key)))
        .child(div().text_color(color).child(label))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(action.clone(), window, cx);
        }))
        .into_any_element()
}
impl Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.focus_input {
            let focus = self.input.read(cx).focus_handle(cx).clone();
            window.focus(&focus, cx);
            self.focus_input = false;
        }

        let palette = Self::palette(cx);

        div()
            .id("launcher-root")
            .key_context("Pirsa")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NavigateUp, window, cx| {
                this.apply_action(AppAction::Navigate(-1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavigateDown, window, cx| {
                this.apply_action(AppAction::Navigate(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Activate, window, cx| {
                this.apply_action(AppAction::ActivateSelected, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Hide, window, cx| {
                this.apply_action(AppAction::Hide, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.apply_action(AppAction::OpenSettings, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| {
                this.apply_action(AppAction::Refresh, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| {
                this.apply_action(AppAction::ToggleFiles, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealSelected, window, cx| {
                this.apply_action(AppAction::RevealSelected, window, cx);
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.background)
            .text_color(palette.foreground)
            .child(self.search_row(cx))
            .child(div().h(px(1.)).w_full().bg(palette.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .py_3()
                    .when(self.launcher.mode != LauncherMode::Files, |body| {
                        body.child(self.section_label(cx))
                    })
                    .when(self.launcher.mode == LauncherMode::Files, |body| {
                        body.child(self.file_filter_bar(cx))
                    })
                    .when(self.launcher.mode == LauncherMode::Calculator, |body| {
                        body.child(self.calculator_card(window, cx))
                            .child(Self::history_header(cx))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("results-scroll")
                                    .absolute()
                                    .inset_0()
                                    .overflow_y_scroll()
                                    .scrollbar_width(px(8.))
                                    .track_scroll(&self.scroll)
                                    .child(self.body(window, cx)),
                            )
                            .child(
                                base::Scrollbar::vertical(&self.scroll)
                                    .mode(base::ScrollbarMode::Always)
                                    .styles(|styles| {
                                        styles
                                            .track(|style| style.bg(palette.background))
                                            .thumb(|style| style.bg(palette.border))
                                    }),
                            ),
                    ),
            )
            .child(div().h(px(1.)).w_full().bg(palette.border))
            .child(self.footer(self.launcher.mode, cx))
    }
}

fn app_row(
    app: &AppEntry,
    position: usize,
    selected: bool,
    palette: Palette,
    name_font: String,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    let key = app.search_key().to_owned();

    div()
        .id(format!("result-{position}"))
        .test_support()
        .aria_label(app.name().to_owned())
        .flex()
        .items_center()
        .justify_between()
        .h(px(RESULT_ROW_HEIGHT))
        .px_4()
        .text_color(palette.foreground)
        .when(position % 2 == 1, |row| {
            row.bg(palette.secondary.opacity(0.35))
        })
        .when(selected, |row| {
            row.bg(palette.border)
                .border_l(px(3.))
                .border_color(palette.accent)
        })
        .hover(|style| style.bg(palette.secondary))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(AppAction::Activate(key.clone()), window, cx);
        }))
        .child(
            div()
                .text_sm()
                .font_family(name_font)
                .child(app.name().to_owned()),
        )
        .child(
            div()
                .text_sm()
                .text_color(palette.muted)
                .child(entry_kind(app.target())),
        )
        .into_any_element()
}

fn file_row(
    file: &pirsa_core::FileEntry,
    position: usize,
    selected: bool,
    palette: Palette,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    let path = file.path().to_path_buf();
    let parent = file_parent_label(file.path());
    let kind = file.kind_label();

    div()
        .id(format!("file-{position}"))
        .test_support()
        .aria_label(file.name().to_owned())
        .flex()
        .items_center()
        .gap_3()
        .h(px(RESULT_ROW_HEIGHT))
        .px_4()
        .text_color(palette.foreground)
        .when(position % 2 == 1, |row| {
            row.bg(palette.secondary.opacity(0.35))
        })
        .when(selected, |row| {
            row.bg(palette.border)
                .border_l(px(3.))
                .border_color(palette.accent)
        })
        .hover(|style| style.bg(palette.secondary))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(AppAction::ActivateFile(path.clone()), window, cx);
        }))
        .child(
            div()
                .w(px(FILE_NAME_WIDTH))
                .flex_shrink_0()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(file.name().to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(palette.muted)
                .child(parent),
        )
        .child(
            div()
                .w(px(FILE_TYPE_WIDTH))
                .flex_shrink_0()
                .truncate()
                .text_xs()
                .text_right()
                .text_color(palette.muted)
                .child(kind),
        )
        .into_any_element()
}

fn home_dir() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();

    HOME.get_or_init(|| {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|value| value.to_string_lossy().into_owned())
    })
    .as_deref()
}

/// Shows the parent folder with the home directory shortened to `~`.
fn file_parent_label(path: &std::path::Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let parent = parent.display().to_string();

    if let Some(home) = home_dir()
        && let Some(rest) = parent.strip_prefix(home)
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
fn expression_element(
    calc: &pirsa_calc::CalcResult,
    palette: Palette,
    window: &Window,
) -> AnyElement {
    if calc.expression_spans.is_empty() {
        return div()
            .text_xl()
            .text_color(palette.foreground)
            .child(calc.expression.clone())
            .into_any_element();
    }

    let base = window.text_style();
    let runs = calc
        .expression_spans
        .iter()
        .map(|span| TextRun {
            len: span.text.len(),
            font: base.font(),
            color: match span.kind {
                CalcSpanKind::Value => palette.warning,
                CalcSpanKind::Unit | CalcSpanKind::Identifier | CalcSpanKind::Keyword => {
                    palette.accent
                }
                CalcSpanKind::Operator | CalcSpanKind::Text => palette.foreground,
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();

    div()
        .text_xl()
        .child(StyledText::new(calc.expression.clone()).with_runs(runs))
        .into_any_element()
}

fn value_with_tag_element(tag: &'static str, value: AnyElement, tag_color: Hsla) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .child(value)
        .child(
            div()
                .id(format!("calc-tag-{tag}"))
                .test_support()
                .aria_label(tag)
                .text_xs()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(tag_color.opacity(0.15))
                .text_color(tag_color)
                .child(tag),
        )
        .into_any_element()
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
