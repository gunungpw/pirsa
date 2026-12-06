//! GPUI Settings window: appearance, keybindings, file search, maintenance.

use gpui_kit::component::Icon;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Effect, Launcher, Message, ScopePreset, SettingsAction, SettingsCategory, Task};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::search_scope::DriveMode;
use pirsa_config::settings::{FontChoice, Settings, ThemeChoice};

use super::{LauncherView, Palette, runtime};

const ICON_SEARCH: &[u8] = include_bytes!("../../assets/material/search.svg");
const ICON_PALETTE: &[u8] = include_bytes!("../../assets/material/palette.svg");
const ICON_KEYBOARD: &[u8] = include_bytes!("../../assets/material/keyboard.svg");
const ICON_FOLDER: &[u8] = include_bytes!("../../assets/material/folder.svg");
const ICON_BUILD: &[u8] = include_bytes!("../../assets/material/build.svg");
const ICON_BACK: &[u8] = include_bytes!("../../assets/material/chevron_left.svg");
const ICON_FORWARD: &[u8] = include_bytes!("../../assets/material/chevron_right.svg");
const ICON_CLOSE: &[u8] = include_bytes!("../../assets/material/close.svg");

#[allow(missing_debug_implementations)]
pub struct SettingsView {
    pub launcher: Launcher,
    capture: FocusHandle,
    trigger_input: Entity<InputState>,
    exclude_input: Entity<InputState>,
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
    pub fn new(settings: Settings, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        Self::with_launcher(Launcher::empty(settings), window, cx)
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

        let font_items = FontChoice::ALL
            .iter()
            .map(|item| item.name().to_owned())
            .collect::<Vec<_>>();
        let font_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(font_items.clone()),
                FontChoice::ALL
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
                FontChoice::ALL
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
                FontChoice::ALL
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
        let nav_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let trigger_input = cx.new(|cx| InputState::new(window, cx).default_value(trigger));
        let exclude_input = cx.new(|cx| InputState::new(window, cx).default_value(exclude));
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
            |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = FontChoice::ALL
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
            |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = FontChoice::ALL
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
            |this, _, event: &SelectEvent<SearchableVec<String>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event
                    && let Some(font) = FontChoice::ALL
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
        if let Some(font) = font {
            super::apply_font(font, cx);
        }
        if close {
            super::shell::request(super::shell::ShellCommand::CloseSettings);
        }

        if request_capture {
            self.focus_capture = true;
        }

        self.run_task(task, window, cx);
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
    }

    fn run_task(&mut self, task: Task, window: &mut Window, cx: &mut Context<'_, Self>) {
        for effect in task.into_effects() {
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
                Effect::OpenSettingsWindow { .. }
                | Effect::SetWindowMode(_, true)
                | Effect::DragWindow(_) => {}
                Effect::CloseWindow(_) | Effect::SetWindowMode(_, false) => {
                    super::shell::request(super::shell::ShellCommand::CloseSettings);
                }
            }
        }
        let _ = window;
    }

    fn apply_message(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        let task = self.launcher.update(message);

        for effect in task.into_effects() {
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
                Effect::CloseWindow(_) | Effect::SetWindowMode(_, false) => {
                    super::shell::request(super::shell::ShellCommand::CloseSettings);
                }
                Effect::FocusWindow(_) => {
                    super::shell::request(super::shell::ShellCommand::FocusLauncher);
                }
                _ => {}
            }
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

    fn appearance(&self, palette: Palette, _cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_5().flex_1();

        pane = pane.child(section_title("Theme", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(setting_row(
                    "Theme",
                    "Choose the launcher color theme.",
                    Select::new(&self.theme_select)
                        .w(px(240.))
                        .into_any_element(),
                    palette,
                )),
        );

        pane = pane.child(section_title("Fonts", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(setting_row(
                    "App font",
                    "Base font used for launcher text.",
                    Select::new(&self.font_select)
                        .w(px(240.))
                        .into_any_element(),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "App name font",
                    "Font used for application names.",
                    Select::new(&self.app_name_font_select)
                        .w(px(240.))
                        .into_any_element(),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "Category font",
                    "Font used for section labels and categories.",
                    Select::new(&self.category_font_select)
                        .w(px(240.))
                        .into_any_element(),
                    palette,
                )),
        );

        pane.into_any_element()
    }

    fn keybindings(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_2().flex_1();

        for action in BindingAction::ALL {
            let action = *action;
            let recording = self.launcher.recording == Some(action);
            let chord = self
                .launcher
                .settings
                .binding(action)
                .map_or_else(|| "Unassigned".to_owned(), KeyChord::label);

            pane =
                pane.child(
                    div()
                        .id(format!("binding-{action:?}"))
                        .test_support()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(palette.secondary)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(action.label().to_owned())
                                .child(div().text_sm().text_color(palette.muted).child(
                                    if recording {
                                        "Press a combination…".to_owned()
                                    } else {
                                        chord
                                    },
                                )),
                        )
                        .child(
                            Button::new(format!("record-{action:?}"))
                                .label(if recording { "Listening…" } else { "Record" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_action(
                                        SettingsAction::BindingRecordRequested(action),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
        }

        pane.into_any_element()
    }

    fn file_search(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("Scope", palette));
        let mut presets = div().flex().flex_wrap().gap_2();
        for preset in ScopePreset::ALL {
            let preset = *preset;
            let selected = preset_of(&self.launcher.scope.drives) == preset;
            presets = presets.child(
                div()
                    .id(format!("preset-{}", preset.label()))
                    .test_support()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(if selected {
                        palette.accent
                    } else {
                        palette.background
                    })
                    .hover(|style| style.bg(palette.border))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(SettingsAction::ScopePresetChanged(preset), window, cx);
                    }))
                    .child(preset.label()),
            );
        }
        pane = pane.child(presets);

        if !self.launcher.drives.is_empty() {
            pane = pane.child(section_title("Drives", palette));
            let mut drives = div().flex().flex_wrap().gap_1();
            for drive in &self.launcher.drives {
                let letter = drive.info.letter;
                let checked = selected_letters(&self.launcher.scope.drives).contains(&letter);
                drives = drives.child(
                    div()
                        .id(format!("drive-{letter}"))
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(if checked {
                            palette.accent
                        } else {
                            palette.background
                        })
                        .hover(|style| style.bg(palette.border))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_action(
                                SettingsAction::DriveToggled(letter, !checked),
                                window,
                                cx,
                            );
                        }))
                        .child(drive.summary()),
                );
            }
            pane = pane.child(drives);
        }

        pane = pane.child(section_title("Included folders", palette));
        pane = pane.child(
            Button::new("add-folder")
                .label("Add folder…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::AddFolderRequested, window, cx);
                })),
        );
        let mut includes = div().flex().flex_col().gap_1();
        for path in &self.launcher.scope.include {
            let path = path.clone();
            includes = includes.child(
                div()
                    .id(format!("include-{}", path.display()))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(palette.secondary)
                    .child(path.display().to_string())
                    .child(
                        Button::new(format!("remove-include-{}", path.display()))
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_action(
                                    SettingsAction::IncludeRemoved(path.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        }
        pane = pane.child(includes);

        pane = pane.child(section_title("Excluded names", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Input::new(&self.exclude_input)
                        .id("exclude-input")
                        .w(px(280.)),
                )
                .child(
                    Button::new("exclude-add")
                        .label("Add")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::ExcludeAdded, window, cx);
                        })),
                ),
        );
        let mut excludes = div().flex().flex_wrap().gap_1();
        for rule in &self.launcher.scope.exclude {
            let rule = rule.clone();
            excludes = excludes.child(
                div()
                    .id(format!("exclude-{rule}"))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(palette.secondary)
                    .child(rule.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(SettingsAction::ExcludeRemoved(rule.clone()), window, cx);
                    })),
            );
        }
        pane = pane.child(excludes);

        pane = pane.child(section_title("Depth", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Button::new("depth-minus").label("−").on_click(cx.listener(
                    |this, _, window, cx| {
                        let depth = this.launcher.scope.depth.saturating_sub(1);
                        this.apply_action(SettingsAction::DepthChanged(depth as u8), window, cx);
                    },
                )))
                .child(div().child(self.launcher.scope.depth.to_string()))
                .child(Button::new("depth-plus").label("+").on_click(cx.listener(
                    |this, _, window, cx| {
                        let depth = this.launcher.scope.depth.saturating_add(1);
                        this.apply_action(SettingsAction::DepthChanged(depth as u8), window, cx);
                    },
                )))
                .child(
                    Button::new("hidden-toggle")
                        .label(if self.launcher.scope.include_hidden {
                            "Hidden: on"
                        } else {
                            "Hidden: off"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            let hidden = !this.launcher.scope.include_hidden;
                            this.apply_action(SettingsAction::HiddenToggled(hidden), window, cx);
                        })),
                ),
        );

        pane = pane.child(section_title("File-search trigger", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Input::new(&self.trigger_input)
                        .id("trigger-input")
                        .w(px(120.)),
                )
                .child(
                    Button::new("trigger-apply")
                        .label("Apply")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::TriggerCommitted, window, cx);
                        })),
                ),
        );

        pane.into_any_element()
    }

    fn maintenance(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("File index", palette));
        let status = if self.launcher.index_status.building {
            "Building…".to_owned()
        } else if self.launcher.index_status.ready {
            format!("{} entries", self.launcher.index_status.entries)
        } else {
            "Not built".to_owned()
        };
        pane = pane.child(div().child(status));
        pane = pane.child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("refresh-usage")
                        .label("Refresh usage")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::RefreshUsage, window, cx);
                        })),
                )
                .child(
                    Button::new("rebuild-index")
                        .label("Rebuild index")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::RebuildIndex, window, cx);
                        })),
                ),
        );

        pane = pane.child(section_title("Most used", palette));
        let mut usage = div().flex().flex_col().gap_1();
        if self.launcher.usage_rows.is_empty() {
            usage = usage.child(
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("No usage yet."),
            );
        } else {
            for row in &self.launcher.usage_rows {
                usage = usage.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(palette.secondary)
                        .child(row.label.clone())
                        .child(format!("{} launches", row.launches)),
                );
            }
        }
        pane = pane.child(usage);

        if self.launcher.confirm_reset_usage {
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("Reset all launch history?")
                    .child(
                        Button::new("reset-confirm")
                            .label("Reset")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(SettingsAction::ResetUsageConfirmed, window, cx);
                            })),
                    )
                    .child(
                        Button::new("reset-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(SettingsAction::ResetUsageCancelled, window, cx);
                            })),
                    ),
            );
        } else {
            pane = pane.child(Button::new("reset-usage").label("Reset history…").on_click(
                cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::ResetUsageRequested, window, cx);
                }),
            ));
        }

        pane.into_any_element()
    }
}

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
                            ),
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

fn material_icon(bytes: &[u8], color: Hsla, size: f32) -> AnyElement {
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

fn preset_of(mode: &DriveMode) -> ScopePreset {
    match mode {
        DriveMode::Profile => ScopePreset::Profile,
        DriveMode::Fixed => ScopePreset::Fixed,
        DriveMode::All => ScopePreset::All,
        DriveMode::Selected(_) => ScopePreset::Selected,
    }
}

fn selected_letters(mode: &DriveMode) -> Vec<char> {
    match mode {
        DriveMode::Selected(letters) => letters.clone(),
        _ => Vec::new(),
    }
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
