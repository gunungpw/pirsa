//! GPUI Settings window: appearance, keybindings, file search, maintenance.

use gpui_kit::component::Icon;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use pirsa::app::{Launcher, Message, SettingsAction, SettingsCategory, Task, UsageRow};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::search_scope::{IndexPhase, IndexStatus, SearchScope};
use pirsa_config::settings::{CornerRadius, Settings, ThemeChoice};

use super::{ICON_CLOSE, ICON_FOLDER, LauncherView, Palette, smooth_scroll::SmoothScroller};

const ICON_PALETTE: &[u8] = include_bytes!("../../../../assets/material/palette.svg");
const ICON_KEYBOARD: &[u8] = include_bytes!("../../../../assets/material/keyboard.svg");
const ICON_BUILD: &[u8] = include_bytes!("../../../../assets/material/build.svg");

/// Owned copy of the launcher state the settings render reads. Built per
/// render from the attached main launcher when present (production), else
/// from the local fallback launcher (tests/previews without attach).
struct SettingsSnapshot {
    settings: Settings,
    scope: SearchScope,
    settings_category: SettingsCategory,
    settings_notice: Option<String>,
    recording: Option<BindingAction>,
    index_status: IndexStatus,
    usage_rows: Vec<UsageRow>,
    confirm_reset_usage: bool,
    exclude_draft: String,
    dot_name_draft: String,
}

impl SettingsSnapshot {
    fn of(launcher: &Launcher) -> Self {
        Self {
            settings: launcher.settings().clone(),
            scope: launcher.scope().clone(),
            settings_category: launcher.settings_ui().category(),
            settings_notice: launcher.settings_ui().notice().map(ToOwned::to_owned),
            recording: launcher.settings_ui().recording(),
            index_status: launcher.file_search().status(),
            usage_rows: launcher.settings_ui().usage_rows().to_vec(),
            confirm_reset_usage: launcher.settings_ui().confirm_reset(),
            exclude_draft: launcher.settings_ui().exclude_draft().to_owned(),
            dot_name_draft: launcher.settings_ui().dot_name_draft().to_owned(),
        }
    }
}

#[allow(missing_debug_implementations)]
pub struct SettingsView {
    pub launcher: Launcher,
    capture: FocusHandle,
    exclude_input: Entity<InputState>,
    dot_input: Entity<InputState>,
    font_select: Entity<SelectState<SearchableVec<String>>>,
    app_name_font_select: Entity<SelectState<SearchableVec<String>>>,
    category_font_select: Entity<SelectState<SearchableVec<String>>>,
    launcher_view: Option<WeakEntity<LauncherView>>,
    _subscriptions: Vec<Subscription>,
    focus_capture: bool,
    page_scroll: SmoothScroller,
    theme_scroll: SmoothScroller,
    include_scroll: SmoothScroller,
    exclude_scroll: SmoothScroller,
    dot_scroll: SmoothScroller,
}

/// Which settings scroll container a wheel event or animation tick
/// belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsScroll {
    Page,
    ThemePreview,
    Include,
    Exclude,
    Dot,
}

impl SettingsView {
    pub fn new(
        settings: Settings,
        scope: SearchScope,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        Self::with_launcher(Launcher::empty_with_scope(settings, scope), window, cx)
    }

    pub fn with_launcher(
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let font = launcher.settings().font;
        let app_name_font = launcher.settings().app_name_font;
        let category_font = launcher.settings().category_font;

        let font_choices = pirsa::app::available_fonts();
        let font_items = font_choices
            .iter()
            .map(|item| item.name().to_owned())
            .collect::<Vec<_>>();
        let font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(font_items.clone()),
                font_choices
                    .iter()
                    .position(|item| *item == font)
                    .map(IndexPath::new),
                window,
                cx,
            )
            .searchable(true)
        });
        let app_name_font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(font_items.clone()),
                font_choices
                    .iter()
                    .position(|item| *item == app_name_font)
                    .map(IndexPath::new),
                window,
                cx,
            )
            .searchable(true)
        });
        let category_font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(font_items),
                font_choices
                    .iter()
                    .position(|item| *item == category_font)
                    .map(IndexPath::new),
                window,
                cx,
            )
            .searchable(true)
        });

        let exclude = launcher.settings_ui().exclude_draft().to_owned();
        let dot = launcher.settings_ui().dot_name_draft().to_owned();

        let exclude_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter a file or folder name…")
                .default_value(exclude)
        });
        let dot_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter an artifact name…")
                .default_value(dot)
        });
        let capture = cx.focus_handle();

        let exclude_subscription = cx.subscribe_in(
            &exclude_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    this.apply_action(SettingsAction::ExcludeDraftChanged(text), window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_action(SettingsAction::ExcludeAdded, window, cx);
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );

        let dot_subscription = cx.subscribe_in(
            &dot_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    this.apply_action(SettingsAction::DotNameDraftChanged(text), window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_action(SettingsAction::DotNameAdded, window, cx);
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );

        let font_subscription = cx.subscribe_in(
            &font_select,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = font_choices
                        .iter()
                        .find(|item| item.name() == name.as_str())
                {
                    this.apply_action(SettingsAction::FontChanged(*font), window, cx);
                }
            },
        );
        let app_name_font_subscription = cx.subscribe_in(
            &app_name_font_select,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = font_choices
                        .iter()
                        .find(|item| item.name() == name.as_str())
                {
                    this.apply_action(SettingsAction::AppNameFontChanged(*font), window, cx);
                }
            },
        );
        let category_font_subscription = cx.subscribe_in(
            &category_font_select,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = font_choices
                        .iter()
                        .find(|item| item.name() == name.as_str())
                {
                    this.apply_action(SettingsAction::CategoryFontChanged(*font), window, cx);
                }
            },
        );

        Self {
            launcher,
            capture,
            exclude_input,
            dot_input,
            font_select,
            app_name_font_select,
            category_font_select,
            launcher_view: None,
            _subscriptions: vec![
                exclude_subscription,
                dot_subscription,
                font_subscription,
                app_name_font_subscription,
                category_font_subscription,
            ],
            focus_capture: false,
            page_scroll: SmoothScroller::new(),
            theme_scroll: SmoothScroller::new(),
            include_scroll: SmoothScroller::new(),
            exclude_scroll: SmoothScroller::new(),
            dot_scroll: SmoothScroller::new(),
        }
    }

    /// The effective launcher state: the attached main launcher in
    /// production, the local fallback launcher in tests/previews.
    fn snapshot(&self, cx: &App) -> SettingsSnapshot {
        match self.launcher_view.as_ref().and_then(WeakEntity::upgrade) {
            Some(view) => SettingsSnapshot::of(&view.read(cx).launcher),
            None => SettingsSnapshot::of(&self.launcher),
        }
    }

    fn scroller(&self, which: SettingsScroll) -> &SmoothScroller {
        match which {
            SettingsScroll::Page => &self.page_scroll,
            SettingsScroll::ThemePreview => &self.theme_scroll,
            SettingsScroll::Include => &self.include_scroll,
            SettingsScroll::Exclude => &self.exclude_scroll,
            SettingsScroll::Dot => &self.dot_scroll,
        }
    }

    fn scroller_mut(&mut self, which: SettingsScroll) -> &mut SmoothScroller {
        match which {
            SettingsScroll::Page => &mut self.page_scroll,
            SettingsScroll::ThemePreview => &mut self.theme_scroll,
            SettingsScroll::Include => &mut self.include_scroll,
            SettingsScroll::Exclude => &mut self.exclude_scroll,
            SettingsScroll::Dot => &mut self.dot_scroll,
        }
    }

    /// Wheel over a settings scroll container: GPUI has already applied
    /// the delta to the offset, so the scroller undoes it and glides to
    /// the destination instead. The next render starts the tick loop.
    fn on_wheel(
        &mut self,
        which: SettingsScroll,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // Keep a consumed wheel over a nested list (theme previews, file
        // search tables) from scrolling the ancestor page as well; at the
        // list's limits the delta chains up to the page instead.
        if self.scroller_mut(which).wheel_event(event, window) {
            cx.stop_propagation();
        }
        cx.notify();
    }

    /// Starts a tick loop for every scroller with an animation in flight.
    /// Called from `render`, which always has a window.
    fn schedule_scroll_ticks(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        for which in [
            SettingsScroll::Page,
            SettingsScroll::ThemePreview,
            SettingsScroll::Include,
            SettingsScroll::Exclude,
            SettingsScroll::Dot,
        ] {
            self.scroller_mut(which)
                .set_reduced_motion(cx.reduce_motion());
            let needs_tick = self.scroller_mut(which).request_tick();
            if needs_tick {
                super::smooth_scroll::schedule_tick(cx, window, move |this, _window, cx| {
                    let running = this.scroller_mut(which).tick();
                    if running {
                        cx.notify();
                    }
                    running
                });
            }
        }
    }

    pub fn apply_action(
        &mut self,
        action: SettingsAction,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let request_capture = matches!(action, SettingsAction::BindingRecordRequested(_));
        let close = matches!(action, SettingsAction::Close);
        let theme = match &action {
            SettingsAction::ThemeChanged(theme) => Some(*theme),
            _ => None,
        };
        let font = match &action {
            SettingsAction::FontChanged(font) => Some(*font),
            _ => None,
        };
        let corner_radius = match &action {
            SettingsAction::CornerRadiusChanged(radius) => Some(*radius),
            _ => None,
        };
        if let Some(main) = self.launcher_view.as_ref().and_then(WeakEntity::upgrade) {
            // Production path: the main launcher owns the state, including
            // the file index the maintenance pane acts on. Forward the
            // action and let its executor run the effects.
            main.update(cx, |view, cx| {
                view.apply_settings_action(action, window, cx);
            });
            if let Some(theme) = theme {
                super::apply_theme(theme, cx);
            }
            if close {
                super::shell::request(super::shell::ShellCommand::CloseSettings);
            }
            if request_capture {
                self.focus_capture = true;
            }
            if let Some(font) = font {
                super::apply_font(font, cx);
            }
            if let Some(radius) = corner_radius {
                super::apply_corner_radius(radius, cx);
            }
            self.sync_inputs(window, cx);
            cx.notify();
            return;
        }

        let task = self.launcher.update(Message::Settings(action));

        if let Some(theme) = theme {
            super::apply_theme(theme, cx);
        }
        if close {
            super::shell::request(super::shell::ShellCommand::CloseSettings);
        }

        if request_capture {
            self.focus_capture = true;
        }

        self.run_task(task, cx);
        if let Some(font) = font {
            super::apply_font(font, cx);
        }
        if let Some(radius) = corner_radius {
            super::apply_corner_radius(radius, cx);
        }
        self.sync_inputs(window, cx);
        self.sync_launcher(cx);
        cx.notify();
    }

    pub fn attach_launcher(&mut self, launcher_view: WeakEntity<LauncherView>) {
        self.launcher_view = Some(launcher_view);
    }

    fn sync_launcher(&self, cx: &mut Context<'_, Self>) {
        let Some(view) = self.launcher_view.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let settings = self.launcher.settings().clone();
        let theme = self.launcher.theme();
        let scope = self.launcher.scope().clone();
        let recording = self.launcher.settings_ui().recording();
        let notice = self.launcher.settings_ui().notice().map(ToOwned::to_owned);
        view.update(cx, |view, cx| {
            view.launcher.apply_settings_triple(settings, theme, scope);
            view.launcher.set_recording(recording);
            view.launcher.set_settings_ui_notice(notice);
            cx.notify();
        });
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let snapshot = self.snapshot(cx);

        if &*self.exclude_input.read(cx).value() != snapshot.exclude_draft.as_str() {
            let value = snapshot.exclude_draft.clone();
            self.exclude_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }

        if &*self.dot_input.read(cx).value() != snapshot.dot_name_draft.as_str() {
            let value = snapshot.dot_name_draft.clone();
            self.dot_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    fn run_task(&mut self, task: Task, cx: &mut Context<'_, Self>) {
        super::execute_task(self, task, cx);
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        let task = self.launcher.update(message);
        self.run_task(task, cx);
        self.sync_launcher(cx);
        cx.notify();
    }

    fn record_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(action) = self.snapshot(cx).recording else {
            return;
        };

        let keystroke = &event.keystroke;
        let plain = !keystroke.modifiers.modified();

        if plain && keystroke.key == "escape" {
            self.apply_action(SettingsAction::BindingRecordCancelled, window, cx);
            return;
        }

        if keystroke.key == "backspace" {
            self.apply_action(SettingsAction::BindingCleared(action), window, cx);
            return;
        }

        if let Some(chord) = chord_from_keystroke(keystroke) {
            self.apply_action(SettingsAction::BindingRecorded(chord), window, cx);
        }
    }

    fn nav(
        snapshot: &SettingsSnapshot,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut rows = div().flex().flex_col().gap_1();

        for category in SettingsCategory::ALL {
            let selected = snapshot.settings_category == *category;
            let category = *category;
            rows = rows.child(
                div()
                    .id(format!("category-{}", category.label()))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(palette.radius_md)
                    .text_color(if selected {
                        palette.foreground
                    } else {
                        palette.muted
                    })
                    .when(selected, |row| row.bg(palette.border))
                    .hover(|style| style.bg(palette.secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(SettingsAction::CategorySelected(category), window, cx);
                    }))
                    .child(material_icon(
                        category_icon(category),
                        if selected {
                            palette.foreground
                        } else {
                            palette.muted
                        },
                        16.,
                    ))
                    .child(div().text_sm().child(category.label())),
            );
        }

        div()
            .w(px(230.))
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.background)
            .child(div().flex_1().p_2().child(rows))
            .child(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(palette.muted)
                    .child(format!("Pirsa {}", env!("CARGO_PKG_VERSION"))),
            )
            .into_any_element()
    }

    fn detail(
        &self,
        snapshot: &SettingsSnapshot,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        match snapshot.settings_category {
            SettingsCategory::Appearance => self.appearance(palette, cx),
            SettingsCategory::Keybindings => self.keybindings(snapshot, palette, cx),
            SettingsCategory::FileSearch => self.file_search(snapshot, palette, cx),
            SettingsCategory::Maintenance => self.maintenance(snapshot, palette, cx),
        }
    }
}

mod appearance;
mod file_search;
mod keybindings;
mod maintenance;

impl super::EffectHost for SettingsView {
    fn focus_for_effect(&mut self) {
        self.focus_capture = true;
    }

    fn window_command(&mut self, command: super::WindowCommand) {
        use super::WindowCommand;

        match command {
            WindowCommand::FocusLauncher => {
                super::shell::request(super::shell::ShellCommand::FocusLauncher);
            }
            // Settings has no launcher window to hide; its close is the
            // settings window itself (legacy CloseWindow/SetWindowMode-off).
            WindowCommand::HideLauncher => {
                super::shell::request(super::shell::ShellCommand::CloseSettings);
            }
            // Already open; opening again is a no-op here.
            WindowCommand::OpenSettings => {}
        }
    }

    fn apply_task_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        self.apply_message(message, cx);
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.schedule_scroll_ticks(window, cx);

        if self.focus_capture {
            window.focus(&self.capture, cx);
            self.focus_capture = false;
        }

        let palette = Palette::new(cx);
        let snapshot = self.snapshot(cx);
        let recording = snapshot.recording;
        let notice = snapshot.settings_notice.clone();

        div()
            .id("settings-root")
            .track_focus(&self.capture)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                // Escape cancels a binding recording, otherwise it closes Settings.
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    let action = if recording.is_some() {
                        SettingsAction::BindingRecordCancelled
                    } else {
                        SettingsAction::Close
                    };
                    this.apply_action(action, window, cx);
                    return;
                }
                this.record_key(event, window, cx);
            }))
            .size_full()
            .flex()
            .bg(palette.background)
            .rounded(palette.window_radius)
            .overflow_hidden()
            .text_color(palette.foreground)
            .child(Self::nav(&snapshot, palette, cx))
            .child(div().w(px(1.)).h_full().bg(palette.border))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(56.))
                            .px_5()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().text_lg().child(snapshot.settings_category.label()))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("settings-close")
                                    .p_2()
                                    .rounded(palette.radius_md)
                                    .hover(|style| style.bg(palette.secondary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_action(SettingsAction::Close, window, cx);
                                    }))
                                    .child(material_icon(ICON_CLOSE, palette.muted, 16.)),
                            ),
                    )
                    .child(div().h(px(1.)).w_full().bg(palette.border))
                    .child(
                        // File search manages its own scrolling area so its three
                        // lists can fill the window equally; other pages scroll
                        // as a whole, with a visible scrollbar.
                        if snapshot.settings_category == SettingsCategory::FileSearch {
                            div()
                                .flex_1()
                                .min_h_0()
                                .p_5()
                                .child(self.detail(&snapshot, palette, cx))
                                .into_any_element()
                        } else {
                            div()
                                .id("settings-scroll")
                                .test_support()
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .relative()
                                .child(
                                    div()
                                        .id("settings-scroll-area")
                                        .absolute()
                                        .inset_0()
                                        .overflow_y_scroll()
                                        .track_scroll(self.scroller(SettingsScroll::Page).handle())
                                        .on_scroll(cx.listener(
                                            |this, event: &ScrollEvent, window, cx| {
                                                this.on_wheel(
                                                    SettingsScroll::Page,
                                                    event,
                                                    window,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .child(
                                            div().p_5().child(self.detail(&snapshot, palette, cx)),
                                        ),
                                )
                                .child(base::Scrollbar::vertical(
                                    self.scroller(SettingsScroll::Page).handle(),
                                ))
                                .into_any_element()
                        },
                    )
                    .when_some(notice, |root, notice| {
                        root.child(
                            div()
                                .id("settings-notice")
                                .test_support()
                                .mx_5()
                                .mb_4()
                                .px_3()
                                .py_2()
                                .rounded(palette.radius_md)
                                .bg(palette.danger.opacity(0.15))
                                .text_color(palette.danger)
                                .child(notice),
                        )
                    }),
            )
    }
}

fn dropdown(id: &'static str, state: &Entity<SelectState<SearchableVec<String>>>) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .child(Select::new(state).w(px(320.)))
        .into_any_element()
}
fn setting_row(
    title: &'static str,
    description: &'static str,
    control: AnyElement,
    palette: Palette,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_4()
        .py_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_1()
                .child(div().text_sm().child(title))
                .child(div().text_xs().text_color(palette.muted).child(description)),
        )
        .child(control)
        .into_any_element()
}

fn divider(palette: Palette) -> AnyElement {
    div()
        .h(px(1.))
        .w_full()
        .bg(palette.border)
        .into_any_element()
}

pub(crate) fn material_icon(bytes: &[u8], color: Hsla, size: f32) -> AnyElement {
    Icon::empty()
        .data(bytes)
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn category_icon(category: SettingsCategory) -> &'static [u8] {
    match category {
        SettingsCategory::Appearance => ICON_PALETTE,
        SettingsCategory::Keybindings => ICON_KEYBOARD,
        SettingsCategory::FileSearch => ICON_FOLDER,
        SettingsCategory::Maintenance => ICON_BUILD,
    }
}

fn section_title(title: &'static str, palette: Palette) -> AnyElement {
    div()
        .text_xs()
        .text_color(palette.muted)
        .child(title.to_uppercase())
        .into_any_element()
}

fn chord_from_keystroke(keystroke: &Keystroke) -> Option<KeyChord> {
    let key = keystroke.key.to_ascii_lowercase();

    if matches!(
        key.as_str(),
        "alt" | "control" | "shift" | "super" | "cmd" | "win" | "function"
    ) {
        return None;
    }

    let mut chord = KeyChord::new(&keystroke.key);
    if keystroke.modifiers.control {
        chord = chord.with_ctrl();
    }
    if keystroke.modifiers.alt {
        chord = chord.with_alt();
    }
    if keystroke.modifiers.shift {
        chord = chord.with_shift();
    }
    if keystroke.modifiers.platform {
        chord = chord.with_logo();
    }
    Some(chord)
}
