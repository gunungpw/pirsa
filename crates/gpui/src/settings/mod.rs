//! GPUI Settings window: appearance, keybindings, file search, maintenance.

use gpui_kit::component::Icon;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use pirsa::app::{Effect, Launcher, Message, SettingsAction, SettingsCategory, Task};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::settings::{Settings, ThemeChoice};

use super::{LauncherView, Palette, runtime};

const ICON_SEARCH: &[u8] = include_bytes!("../../../../assets/material/search.svg");
const ICON_PALETTE: &[u8] = include_bytes!("../../../../assets/material/palette.svg");
const ICON_KEYBOARD: &[u8] = include_bytes!("../../../../assets/material/keyboard.svg");
const ICON_FOLDER: &[u8] = include_bytes!("../../../../assets/material/folder.svg");
const ICON_BUILD: &[u8] = include_bytes!("../../../../assets/material/build.svg");
const ICON_BACK: &[u8] = include_bytes!("../../../../assets/material/chevron_left.svg");
const ICON_FORWARD: &[u8] = include_bytes!("../../../../assets/material/chevron_right.svg");
const ICON_CLOSE: &[u8] = include_bytes!("../../../../assets/material/close.svg");

#[allow(missing_debug_implementations)]
pub struct SettingsView {
    pub launcher: Launcher,
    capture: FocusHandle,
    trigger_input: Entity<InputState>,
    exclude_input: Entity<InputState>,
    dot_input: Entity<InputState>,
    nav_input: Entity<InputState>,
    nav_query: String,
    theme_select: Entity<SelectState<SearchableVec<String>>>,
    font_select: Entity<SelectState<SearchableVec<String>>>,
    app_name_font_select: Entity<SelectState<SearchableVec<String>>>,
    category_font_select: Entity<SelectState<SearchableVec<String>>>,
    launcher_view: Option<WeakEntity<LauncherView>>,
    _subscriptions: Vec<Subscription>,
    focus_capture: bool,
}

impl SettingsView {
    pub fn new(
        settings: Settings,
        scope: pirsa_config::SearchScope,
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
        let theme = launcher.theme;
        let font = launcher.settings.font;
        let app_name_font = launcher.settings.app_name_font;
        let category_font = launcher.settings.category_font;

        let theme_items = ThemeChoice::ALL
            .iter()
            .map(|item| item.label().to_owned())
            .collect::<Vec<_>>();
        let theme_index = ThemeChoice::ALL.iter().position(|item| *item == theme);
        let theme_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(theme_items),
                theme_index.map(IndexPath::new),
                window,
                cx,
            )
        });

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

        let trigger = launcher.trigger_draft.clone();
        let exclude = launcher.exclude_draft.clone();
        let dot = launcher.dot_name_draft.clone();
        let nav_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let trigger_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(":")
                .default_value(trigger)
        });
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

        let trigger_subscription = cx.subscribe_in(
            &trigger_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    this.apply_action(SettingsAction::TriggerDraftChanged(text), window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_action(SettingsAction::TriggerCommitted, window, cx);
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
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

        let nav_subscription =
            cx.subscribe_in(&nav_input, window, |this, state, event, _window, cx| {
                if let InputEvent::Change = event {
                    this.nav_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            });

        let theme_subscription = cx.subscribe_in(
            &theme_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(label)) = event
                    && let Some(theme) = ThemeChoice::ALL
                        .iter()
                        .find(|item| item.label() == label.as_str())
                {
                    this.apply_action(SettingsAction::ThemeChanged(*theme), window, cx);
                }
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
            trigger_input,
            exclude_input,
            dot_input,
            nav_input,
            nav_query: String::new(),
            theme_select,
            font_select,
            app_name_font_select,
            category_font_select,
            launcher_view: None,
            _subscriptions: vec![
                trigger_subscription,
                exclude_subscription,
                dot_subscription,
                nav_subscription,
                theme_subscription,
                font_subscription,
                app_name_font_subscription,
                category_font_subscription,
            ],
            focus_capture: false,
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
        let settings = self.launcher.settings.clone();
        let theme = self.launcher.theme;
        let scope = self.launcher.scope.clone();
        let recording = self.launcher.recording;
        let notice = self.launcher.settings_notice.clone();
        view.update(cx, |view, cx| {
            view.launcher.settings = settings;
            view.launcher.theme = theme;
            view.launcher.scope = scope;
            view.launcher.recording = recording;
            view.launcher.settings_notice = notice;
            cx.notify();
        });
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let trigger = self.trigger_input.read(cx).value().to_string();
        if trigger != self.launcher.trigger_draft {
            let value = self.launcher.trigger_draft.clone();
            self.trigger_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }

        let exclude = self.exclude_input.read(cx).value().to_string();
        if exclude != self.launcher.exclude_draft {
            let value = self.launcher.exclude_draft.clone();
            self.exclude_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }

        let dot = self.dot_input.read(cx).value().to_string();
        if dot != self.launcher.dot_name_draft {
            let value = self.launcher.dot_name_draft.clone();
            self.dot_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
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
            Effect::FocusInput | Effect::EnsureFocusLater => self.focus_capture = true,
            Effect::LoadFont(choice) => super::register_font(choice, cx),
            Effect::Perform(future) => {
                let handle = runtime().clone();
                cx.spawn(async move |this, cx| {
                    let message = handle.spawn(future).await.expect("app task panicked");
                    this.update(cx, |this, cx| this.apply_message(message, cx))
                        .ok();
                })
                .detach();
            }
            Effect::OpenLauncherWindow { .. } | Effect::FocusWindow(_) => {
                super::shell::request(super::shell::ShellCommand::FocusLauncher);
            }
            Effect::OpenSettingsWindow { .. } | Effect::SetWindowMode(_, true) => {}
            Effect::CloseWindow(_) | Effect::SetWindowMode(_, false) => {
                super::shell::request(super::shell::ShellCommand::CloseSettings);
            }
        }
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        let task = self.launcher.update(message);

        for effect in task.into_effects() {
            self.run_effect(effect, cx);
        }

        self.sync_launcher(cx);
        cx.notify();
    }

    fn record_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(action) = self.launcher.recording else {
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

    fn nav(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let query = self.nav_query.trim().to_lowercase();
        let mut rows = div().flex().flex_col().gap_1();

        for category in SettingsCategory::ALL {
            if !query.is_empty() && !category.label().to_lowercase().contains(&query) {
                continue;
            }

            let selected = self.launcher.settings_category == *category;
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
                    .rounded_md()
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
            .child(
                div().p_3().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(palette.secondary)
                        .child(material_icon(ICON_SEARCH, palette.muted, 16.))
                        .child(
                            Input::new(&self.nav_input)
                                .id("settings-search")
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .flex_1(),
                        ),
                ),
            )
            .child(div().h(px(1.)).w_full().bg(palette.border))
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

    fn detail(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        match self.launcher.settings_category {
            SettingsCategory::Appearance => self.appearance(palette, cx),
            SettingsCategory::Keybindings => self.keybindings(palette, cx),
            SettingsCategory::FileSearch => self.file_search(palette, cx),
            SettingsCategory::Maintenance => self.maintenance(palette, cx),
        }
    }
}

mod appearance;
mod file_search;
mod keybindings;
mod maintenance;

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.focus_capture {
            window.focus(&self.capture, cx);
            self.focus_capture = false;
        }

        let palette = Palette::new(cx);
        let notice = self.launcher.settings_notice.clone();

        div()
            .id("settings-root")
            .track_focus(&self.capture)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Escape cancels a binding recording, otherwise it closes Settings.
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    let action = if this.launcher.recording.is_some() {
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
            .text_color(palette.foreground)
            .child(self.nav(palette, cx))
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
                            .child(material_icon(ICON_BACK, palette.muted, 18.))
                            .child(material_icon(ICON_FORWARD, palette.muted, 18.))
                            .child(
                                div()
                                    .text_lg()
                                    .child(self.launcher.settings_category.label()),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("settings-close")
                                    .p_2()
                                    .rounded_md()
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
                        // lists can fill the window equally; other pages scroll.
                        if self.launcher.settings_category == SettingsCategory::FileSearch {
                            div()
                                .flex_1()
                                .min_h_0()
                                .p_5()
                                .child(self.detail(palette, cx))
                                .into_any_element()
                        } else {
                            div()
                                .id("settings-scroll")
                                .flex_1()
                                .overflow_y_scroll()
                                .p_5()
                                .child(
                                    div()
                                        .p_4()
                                        .rounded_lg()
                                        .bg(palette.secondary)
                                        .border_1()
                                        .border_color(palette.border)
                                        .child(self.detail(palette, cx)),
                                )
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
                                .rounded_md()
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
        .child(Select::new(state).w(px(240.)).text_right())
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

    Some(KeyChord::new(
        &keystroke.key,
        keystroke.modifiers.control,
        keystroke.modifiers.alt,
        keystroke.modifiers.shift,
        keystroke.modifiers.platform,
    ))
}
