//! GPUI Settings window: appearance, keybindings, file search, maintenance.

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use std::rc::Rc;

use pirsa::app::{Launcher, Message, SettingsAction, SettingsCategory, Task, UsageRow};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::search_scope::{IndexPhase, IndexStatus, SearchScope};
use pirsa_config::settings::{CornerRadius, FontChoice, Settings, ThemeChoice};

use super::{
    ICON_CLOSE, ICON_FOLDER, IndexPath, Input, InputEvent, InputState, LauncherView, Palette,
    Scrollbar, SearchableVec, Select, SelectEvent, SelectState, SmoothScroller, TestSupportExt,
    Theme,
};

const ICON_PALETTE: &[u8] = include_bytes!("../../../../assets/material/palette.svg");
const ICON_KEYBOARD: &[u8] = include_bytes!("../../../../assets/material/keyboard.svg");
const ICON_BUILD: &[u8] = include_bytes!("../../../../assets/material/build.svg");

/// Borrowed view of the shared launcher state used for one settings render.
/// Holds references rather than cloning `Settings` and `SearchScope` every
/// frame; views read the same single `Launcher` the shell owns.
struct SettingsSnapshot<'a> {
    settings: &'a Settings,
    scope: &'a SearchScope,
    settings_category: SettingsCategory,
    settings_notice: Option<&'a str>,
    recording: Option<BindingAction>,
    index_status: IndexStatus,
    usage_rows: &'a [UsageRow],
    confirm_reset_usage: bool,
    exclude_draft: &'a str,
    dot_name_draft: &'a str,
}

impl<'a> SettingsSnapshot<'a> {
    fn of(launcher: &'a Launcher) -> Self {
        Self {
            settings: launcher.settings(),
            scope: launcher.scope(),
            settings_category: launcher.settings_ui().category(),
            settings_notice: launcher.settings_ui().notice(),
            recording: launcher.settings_ui().recording(),
            index_status: launcher.file_search().status(),
            usage_rows: launcher.settings_ui().usage_rows(),
            confirm_reset_usage: launcher.settings_ui().confirm_reset(),
            exclude_draft: launcher.settings_ui().exclude_draft(),
            dot_name_draft: launcher.settings_ui().dot_name_draft(),
        }
    }
}

#[allow(missing_debug_implementations)]
pub struct SettingsView {
    launcher: super::LauncherState,
    capture: FocusHandle,
    /// Focus handles for custom clickable controls, created once and keyed
    /// by control id. `cx.focus_handle()` mints a new id per call, so
    /// handles must be cached here for keyboard focus to persist across
    /// renders. Behind a `RefCell` so panes can stay `&self` while render
    /// holds a borrow of the shared launcher state.
    focus_handles: std::cell::RefCell<std::collections::HashMap<String, FocusHandle>>,
    exclude_input: Entity<InputState>,
    dot_input: Entity<InputState>,
    font_select: Entity<SelectState<SearchableVec<String>>>,
    app_name_font_select: Entity<SelectState<SearchableVec<String>>>,
    category_font_select: Entity<SelectState<SearchableVec<String>>>,
    /// Only used to notify the main launcher view to repaint; state itself
    /// lives in the shared `launcher` handle.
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
        Self::with_shared_launcher(super::shared_launcher(launcher), window, cx)
    }

    /// Production constructor: both the settings window and the main
    /// launcher view reference the same launcher state.
    // Constructor wiring every settings control in one pass.
    #[allow(clippy::too_many_lines)]
    pub fn with_shared_launcher(
        launcher: super::LauncherState,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let (font, app_name_font, category_font, exclude, dot) = {
            let state = launcher.borrow();
            (
                state.settings().font,
                state.settings().app_name_font,
                state.settings().category_font,
                state.settings_ui().exclude_draft().to_owned(),
                state.settings_ui().dot_name_draft().to_owned(),
            )
        };

        let font_choices = pirsa::app::available_fonts();
        let font_select = make_font_select(font_choices, font, window, cx);
        let app_name_font_select = make_font_select(font_choices, app_name_font, window, cx);
        let category_font_select = make_font_select(font_choices, category_font, window, cx);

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

        let font_subscription = subscribe_font_select(
            &font_select,
            font_choices,
            window,
            cx,
            SettingsAction::FontChanged,
        );
        let app_name_font_subscription = subscribe_font_select(
            &app_name_font_select,
            font_choices,
            window,
            cx,
            SettingsAction::AppNameFontChanged,
        );
        let category_font_subscription = subscribe_font_select(
            &category_font_select,
            font_choices,
            window,
            cx,
            SettingsAction::CategoryFontChanged,
        );

        Self {
            launcher,
            capture,
            focus_handles: std::cell::RefCell::new(std::collections::HashMap::new()),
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

    /// Returns the cached focus handle for a control, creating it on first
    /// use. Handles must outlive a single render for Tab focus to persist.
    fn focus_handle_for(&self, key: &str, cx: &mut Context<'_, Self>) -> FocusHandle {
        if let Some(handle) = self.focus_handles.borrow().get(key) {
            return handle.clone();
        }
        // The tab-stop flag lives on the handle itself: an element's
        // `.tab_index(..)` does not propagate to an explicitly tracked
        // handle, so set both here.
        let handle = cx.focus_handle().tab_stop(true).tab_index(0);
        self.focus_handles
            .borrow_mut()
            .insert(key.to_owned(), handle.clone());
        handle
    }

    /// Key handler that activates `action` on Enter/Space, for focused
    /// custom controls that mirror a click. Stops propagation so the
    /// settings root handler does not also see the key.
    fn activate_on_key(
        action: SettingsAction,
    ) -> impl Fn(&mut Self, &KeyDownEvent, &mut Window, &mut Context<'_, Self>) {
        move |this, event, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                && !event.keystroke.modifiers.modified()
            {
                cx.stop_propagation();
                this.apply_action(action.clone(), window, cx);
            }
        }
    }

    /// Tier II local button (replaces gpui-kit `Button`): a focused,
    /// keyboard-activatable control styled from `Palette` tokens.
    /// Sizing mirrors kit's Medium button (`h_8`, `px_2p5`; compact
    /// `min_w_8`/`px_2`). Click and Enter/Space both apply `action`.
    #[allow(clippy::too_many_arguments)]
    fn settings_button(
        &self,
        id: &str,
        label: &str,
        kind: ButtonKind,
        compact: bool,
        palette: Palette,
        action: SettingsAction,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let handle = self.focus_handle_for(id, cx);
        let (bg, fg, border) = match kind {
            ButtonKind::Primary => (palette.accent, palette.background, palette.accent),
            ButtonKind::Default | ButtonKind::Secondary => {
                (palette.secondary, palette.foreground, palette.border)
            }
        };
        // Hover steps the surface lightness 10% toward the foreground.
        let hover_bg = Hsla {
            l: bg.l + (palette.foreground.l - bg.l) * 0.1,
            ..bg
        };
        div()
            .id(id.to_owned())
            .test_support()
            .track_focus(&handle)
            .tab_index(0)
            .role(Role::Button)
            .aria_label(label.to_owned())
            .focus_visible(|style| style.border_color(palette.accent))
            .on_key_down(cx.listener(Self::activate_on_key(action.clone())))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.apply_action(action.clone(), window, cx);
            }))
            .flex()
            .items_center()
            .justify_center()
            .h_8()
            .px_2p5()
            .when(compact, |this| this.min_w_8().px_2())
            .text_sm()
            .text_color(fg)
            .bg(bg)
            .border_1()
            .border_color(border)
            .rounded(palette.radius_md)
            .cursor_pointer()
            .hover(|style| style.bg(hover_bg))
            .child(label.to_owned())
            .into_any_element()
    }

    /// The shared launcher state handle.
    #[must_use]
    pub fn launcher_state(&self) -> super::LauncherState {
        Rc::clone(&self.launcher)
    }

    /// Focus handle of the settings root (the key-capture element).
    #[must_use]
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.capture
    }

    /// Read-only borrow of the shared launcher state.
    #[must_use]
    pub fn launcher(&self) -> std::cell::Ref<'_, Launcher> {
        self.launcher.borrow()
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
                super::schedule_tick(cx, window, move |this, _window, cx| {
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
        let corner_radius = match &action {
            SettingsAction::CornerRadiusChanged(radius) => Some(*radius),
            _ => None,
        };
        let rebind = matches!(
            action,
            SettingsAction::BindingRecorded(_)
                | SettingsAction::BindingReset(_)
                | SettingsAction::BindingCleared(_)
        );

        let task = self.launcher.borrow_mut().update(Message::Settings(action));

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
        if let Some(radius) = corner_radius {
            super::apply_corner_radius(radius, cx);
        }
        if rebind {
            let settings = self.launcher.borrow().settings().clone();
            super::rebind_all_keys(&settings, cx);
        }
        self.sync_inputs(window, cx);
        self.notify_launcher(cx);
        cx.notify();
    }

    pub fn attach_launcher(&mut self, launcher_view: WeakEntity<LauncherView>) {
        self.launcher_view = Some(launcher_view);
    }

    /// Tells the main launcher view (if present) to repaint after a shared
    /// state update; it reads the same state directly on its next frame.
    fn notify_launcher(&self, cx: &mut Context<'_, Self>) {
        if let Some(view) = self.launcher_view.as_ref().and_then(WeakEntity::upgrade) {
            view.update(cx, |_, cx| cx.notify());
        }
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (exclude_draft, dot_name_draft) = {
            let launcher = self.launcher.borrow();
            let snapshot = SettingsSnapshot::of(&launcher);
            (
                snapshot.exclude_draft.to_owned(),
                snapshot.dot_name_draft.to_owned(),
            )
        };

        if self.exclude_input.read(cx).value() != exclude_draft.as_str() {
            self.exclude_input
                .update(cx, |input, cx| input.set_value(exclude_draft, window, cx));
        }

        if self.dot_input.read(cx).value() != dot_name_draft.as_str() {
            self.dot_input
                .update(cx, |input, cx| input.set_value(dot_name_draft, window, cx));
        }
    }

    fn run_task(&mut self, task: Task, cx: &mut Context<'_, Self>) {
        super::execute_task(self, task, cx);
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        // A confirmed global hotkey change also rebinds the local keys.
        let rebind = matches!(
            message,
            Message::HotkeyChangeFinished { status, .. } if status.available()
        );
        let task = self.launcher.borrow_mut().update(message);
        self.run_task(task, cx);
        if rebind {
            let settings = self.launcher.borrow().settings().clone();
            super::rebind_all_keys(&settings, cx);
        }
        self.notify_launcher(cx);
        cx.notify();
    }

    fn record_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(action) = self.launcher.borrow().settings_ui().recording() else {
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
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut rows = div()
            .id("settings-nav")
            .role(Role::TabList)
            .flex()
            .flex_col()
            .gap_1();

        for category in SettingsCategory::ALL {
            let selected = snapshot.settings_category == *category;
            let category = *category;
            let handle = self.focus_handle_for(&format!("nav-{}", category.label()), cx);
            rows = rows.child(
                div()
                    .id(format!("category-{}", category.label()))
                    .test_support()
                    .track_focus(&handle)
                    .tab_index(0)
                    .role(Role::Tab)
                    .aria_label(category.label())
                    .aria_selected(selected)
                    .focus_visible(|style| style.bg(palette.secondary))
                    .on_key_down(cx.listener(Self::activate_on_key(
                        SettingsAction::CategorySelected(category),
                    )))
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

    fn header(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let close_handle = self.focus_handle_for("settings-close", cx);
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
                    .test_support()
                    .track_focus(&close_handle)
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label("Close settings")
                    .focus_visible(|style| style.bg(palette.secondary))
                    .on_key_down(cx.listener(Self::activate_on_key(SettingsAction::Close)))
                    .p_2()
                    .rounded(palette.radius_md)
                    .hover(|style| style.bg(palette.secondary))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apply_action(SettingsAction::Close, window, cx);
                    }))
                    .child(material_icon(ICON_CLOSE, palette.muted, 16.)),
            )
            .into_any_element()
    }

    fn detail_area(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // File search manages its own scrolling area so its three
        // lists can fill the window equally; other pages scroll
        // as a whole, with a visible scrollbar.
        if snapshot.settings_category == SettingsCategory::FileSearch {
            div()
                .flex_1()
                .min_h_0()
                .p_5()
                .child(self.detail(snapshot, palette, cx))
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
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                            this.on_wheel(SettingsScroll::Page, event, window, cx);
                        }))
                        .child(div().p_5().child(self.detail(snapshot, palette, cx))),
                )
                .child(
                    Scrollbar::vertical(
                        self.scroller(SettingsScroll::Page).handle(),
                        Theme::global(cx),
                    )
                    .thumb(palette.accent),
                )
                .into_any_element()
        }
    }

    fn detail(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        match snapshot.settings_category {
            SettingsCategory::Appearance => self.appearance(snapshot, palette, cx),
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
            WindowCommand::OpenSettings(_) => {}
        }
    }

    fn apply_task_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        self.apply_message(message, cx);
    }
}

impl Render for SettingsView {
    // Single root-layout assembly for the settings window.
    #[allow(clippy::too_many_lines)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.schedule_scroll_ticks(window, cx);

        if self.focus_capture {
            window.focus(&self.capture, cx);
            self.focus_capture = false;
        }

        let palette = Palette::new(cx);
        let launcher = self.launcher.borrow();
        let snapshot = SettingsSnapshot::of(&launcher);
        let recording = snapshot.recording;
        let notice = snapshot.settings_notice.map(ToOwned::to_owned);
        let font_family = snapshot.settings.font.name();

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
                // Tab moves through the focusable controls (GPUI does not
                // bind it automatically); while recording a binding, Tab
                // belongs to the recorder instead.
                if recording.is_none() && event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    return;
                }
                this.record_key(event, window, cx);
            }))
            .size_full()
            .flex()
            .bg(palette.background)
            // Square fill: the system clips/rounds the window corners
            // (see `follow_system_corners`), so painting our own radius
            // would double-clip colors at mismatched arcs.
            .overflow_hidden()
            .font_family(font_family)
            .text_color(palette.foreground)
            .child(self.nav(&snapshot, palette, cx))
            .child(div().w(px(1.)).h_full().bg(palette.border))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.header(&snapshot, palette, cx))
                    .child(div().h(px(1.)).w_full().bg(palette.border))
                    .child(self.detail_area(&snapshot, palette, cx))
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

fn make_font_select(
    choices: &'static [FontChoice],
    selected: FontChoice,
    window: &mut Window,
    cx: &mut Context<'_, SettingsView>,
) -> Entity<SelectState<SearchableVec<String>>> {
    let items = choices
        .iter()
        .map(|item| item.name().to_owned())
        .collect::<Vec<_>>();

    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            choices
                .iter()
                .position(|item| *item == selected)
                .map(IndexPath::new),
            window,
            cx,
        )
        .searchable(true)
    })
}

fn subscribe_font_select(
    select: &Entity<SelectState<SearchableVec<String>>>,
    choices: &'static [FontChoice],
    window: &mut Window,
    cx: &mut Context<'_, SettingsView>,
    action: fn(FontChoice) -> SettingsAction,
) -> Subscription {
    cx.subscribe_in(
        select,
        window,
        move |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
            if let SelectEvent::Confirm(Some(name)) = event
                && let Some(font) = choices.iter().find(|item| item.name() == name.as_str())
            {
                this.apply_action(action(*font), window, cx);
            }
        },
    )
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

/// Visual kind of [`SettingsView::settings_button`].
#[derive(Clone, Copy)]
enum ButtonKind {
    Default,
    Primary,
    Secondary,
}

pub(crate) fn material_icon(bytes: &[u8], color: Hsla, size: f32) -> AnyElement {
    // Tier II: GPUI core's Svg element directly (kit's Icon was a thin
    // wrapper with the same data/size/color surface).
    svg()
        .data(bytes)
        .flex_shrink_0()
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

    Some(KeyChord::new(&keystroke.key).with_modifiers(
        keystroke.modifiers.control,
        keystroke.modifiers.alt,
        keystroke.modifiers.shift,
        keystroke.modifiers.platform,
    ))
}
