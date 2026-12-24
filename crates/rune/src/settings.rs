//! Settings window (shared secondary window over the launcher
//! state): 230px category nav, 56px header, scrolling detail
//! pane, and a bottom notice banner. Every control dispatches
//! `SettingsAction`s; persistence and scope side effects stay in
//! the state machine.

use std::sync::{Arc, Mutex};

use pirsa::app::{SettingsAction, SettingsCategory};
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::search_scope::IndexPhase;
use pirsa_config::settings::{CornerRadius, FontChoice, ThemeChoice};
use rune::{
    Cx, El, Key, KeyEvent, PopupMenu, ResizeAnchor, ScrollSpec, SharedWindowSpec, TextEdit,
    TextStyle, Tx, WindowHandle, WindowOptions, col, el, row, text, text_input,
};

use super::keyboard::event_key_name;
use super::palette::Palette;
use super::{State, kbd_combo, small};

pub(super) const SETTINGS_WINDOW: (f32, f32) = (980.0, 680.0);

/// Builds the shared settings-window spec. `handle_slot` receives
/// the created window handle (for focus/close from the launcher
/// window's `poll`) and is cleared by `on_close`.
pub(super) fn spec(handle_slot: Arc<Mutex<Option<WindowHandle>>>) -> SharedWindowSpec<State> {
    let on_created_slot = handle_slot.clone();
    SharedWindowSpec::new("settings", "Pirsa Settings", SETTINGS_WINDOW, view)
        .options(WindowOptions::default().windows(|win| win.tool_window(true)))
        .resize_anchor(ResizeAnchor::Center)
        .on_key(settings_on_key)
        .on_created(move |handle| {
            super::center_window(&handle);
            if let Ok(mut slot) = on_created_slot.lock() {
                *slot = Some(handle);
            }
        })
        .on_close(|s: &mut State, _tx: &mut Tx| {
            if let Ok(mut slot) = s.settings_handle.lock() {
                *slot = None;
            }
            s.settings_window_id = None;
            s.pending_close_settings = false;
        })
}

/// Escape closes settings (or cancels a binding recording); while
/// recording, every key belongs to the recorder.
pub(super) fn settings_on_key(s: &mut State, e: &KeyEvent, _tx: &mut Tx) -> bool {
    if let Some(action) = s.launcher.settings_ui().recording() {
        record_key(s, action, e)
    } else if e.key == Key::Escape && !modified(e) {
        s.apply_settings(SettingsAction::Close);
        true
    } else {
        false
    }
}

fn modified(e: &KeyEvent) -> bool {
    e.mods.ctrl || e.mods.alt || e.mods.shift || e.mods.logo || e.mods.cmd
}

fn record_key(s: &mut State, action: BindingAction, e: &KeyEvent) -> bool {
    match e.key {
        Key::Escape if !modified(e) => {
            s.apply_settings(SettingsAction::BindingRecordCancelled);
            true
        }
        Key::Backspace => {
            s.apply_settings(SettingsAction::BindingCleared(action));
            true
        }
        _ => {
            let Some(name) = event_key_name(e) else {
                return false;
            };
            if matches!(
                name.as_ref(),
                "alt" | "control" | "shift" | "super" | "cmd" | "win" | "function"
            ) {
                return false;
            }
            let chord = KeyChord::new(name.as_ref()).with_modifiers(
                e.mods.ctrl,
                e.mods.alt,
                e.mods.shift,
                e.mods.logo,
            );
            s.apply_settings(SettingsAction::BindingRecorded(chord));
            true
        }
    }
}

fn section_title(title: &str, palette: Palette) -> El {
    text(title.to_uppercase())
        .font(small(12.0))
        .color(palette.muted)
}

fn divider(palette: Palette) -> El {
    el().w_full().h(1.0).fill(palette.border)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Default,
    Primary,
    Secondary,
}

/// 32px-tall centered label; Primary is accent-on-background, the rest
/// secondary surface with border.
fn settings_button(
    palette: Palette,
    key: &str,
    label: &str,
    kind: ButtonKind,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (bg, fg, border) = match kind {
        ButtonKind::Primary => (palette.accent, palette.background, palette.accent),
        ButtonKind::Default | ButtonKind::Secondary => {
            (palette.secondary, palette.foreground, palette.border)
        }
    };
    el().key(key.to_owned())
        .label(label.to_owned())
        .h(32.0)
        .px(10.0)
        .radius(palette.radius_md)
        .fill(bg)
        .border(1.0, border)
        .items_center()
        .justify_center()
        .hover_fill(bg.mix(fg, 0.12))
        .press_fill(bg.mix(fg, 0.24))
        .on_press(on_press)
        .child(text(label.to_owned()).font(small(14.0)).color(fg))
}

fn setting_row(palette: Palette, title: &str, description: &str, control: El) -> El {
    row()
        .w_full()
        .items_center()
        .gap(16.0)
        .px(16.0)
        .py(12.0)
        .child(
            col()
                .grow(1.0)
                .gap(4.0)
                .child(
                    text(title.to_owned())
                        .font(small(14.0))
                        .color(palette.foreground),
                )
                .child(
                    text(description.to_owned())
                        .font(small(12.0))
                        .color(palette.muted),
                ),
        )
        .child(control)
}

fn card(palette: Palette) -> El {
    el().w_full()
        .radius(palette.radius_lg)
        .fill(palette.background)
        .border(1.0, palette.border)
}

/// Compact 30x16 switch used by Settings rows and section headers.
fn toggle_switch(
    palette: Palette,
    key: &'static str,
    label: &'static str,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let track = el()
        .key(key)
        .label(label)
        .role("switch")
        .checked(enabled)
        .w(30.0)
        .h(16.0)
        .radius(palette.radius_full)
        .border(1.0, palette.border)
        .fill(if enabled {
            palette.accent
        } else {
            palette.border
        })
        .hover_fill(
            if enabled {
                palette.accent
            } else {
                palette.border
            }
            .mix(palette.foreground, 0.12),
        )
        .press_fill(
            if enabled {
                palette.accent
            } else {
                palette.border
            }
            .mix(palette.foreground, 0.24),
        )
        .items_center()
        .px(2.0)
        .on_press(on_press)
        .child(
            el().w(12.0)
                .h(12.0)
                .radius(palette.radius_full)
                .fill(palette.background),
        );
    if enabled {
        track.justify_end()
    } else {
        track.justify_start()
    }
}

fn nav(s: &State, palette: Palette) -> El {
    let mut rows = col().key("settings-nav").w_full().gap(4.0).padding(8.0);
    for category in SettingsCategory::ALL {
        let category = *category;
        let selected = s.launcher.settings_ui().category() == category;
        let color = if selected {
            palette.foreground
        } else {
            palette.muted
        };
        let fill = if selected {
            palette.border
        } else {
            palette.background
        };
        rows = rows.child(
            el().key(format!("category-{}", category.label()))
                .label(category.label())
                .w_full()
                .items_center()
                .gap(12.0)
                .px(12.0)
                .py(8.0)
                .radius(palette.radius_md)
                .fill(fill)
                .hover_fill(fill.mix(palette.foreground, 0.10))
                .press_fill(fill.mix(palette.foreground, 0.20))
                .on_press(move |s: &mut State| {
                    s.apply_settings(SettingsAction::CategorySelected(category));
                })
                .child(super::icons::icon(
                    super::icons::category_icon(category),
                    color,
                    16.0,
                ))
                .child(text(category.label()).font(small(14.0)).color(color)),
        );
    }

    col()
        .w(230.0)
        .h_full()
        .fill(palette.background)
        .child(rows)
        .child(el().grow(1.0))
        .child(
            el().w_full().px(12.0).py(12.0).child(
                text(format!("Pirsa {}", env!("CARGO_PKG_VERSION")))
                    .font(small(12.0))
                    .color(palette.muted),
            ),
        )
}

fn header(s: &State, palette: Palette) -> El {
    row()
        .w_full()
        .h(56.0)
        .px(20.0)
        .items_center()
        .gap(12.0)
        .child(
            text(s.launcher.settings_ui().category().label())
                .font(small(18.0))
                .color(palette.foreground),
        )
        .child(el().grow(1.0))
        .child(
            el().key("settings-close")
                .label("Close settings")
                .padding(8.0)
                .radius(palette.radius_md)
                .hover_fill(palette.foreground.alpha(0.10))
                .press_fill(palette.foreground.alpha(0.20))
                .on_press(|s: &mut State| s.apply_settings(SettingsAction::Close))
                .child(super::icons::icon(
                    &super::icons::set().close,
                    palette.muted,
                    16.0,
                )),
        )
}

fn theme_card(choice: ThemeChoice, selected: ThemeChoice, corner_radius: CornerRadius) -> El {
    let colors = Palette::new(choice, corner_radius);
    let is_selected = choice == selected;
    let mut swatches = row().gap(4.0);
    for color in [
        colors.accent,
        colors.success,
        colors.warning,
        colors.danger,
        colors.muted,
        colors.foreground,
    ] {
        swatches = swatches.child(
            el().w(14.0)
                .h(14.0)
                .radius(colors.radius_sm)
                .fill(color)
                .border(1.0, colors.border),
        );
    }

    col()
        .key(format!("theme-preview-{}", choice.key()))
        .label(format!("{} theme", choice.label()))
        .grow(1.0)
        .gap(8.0)
        .padding(8.0)
        .radius(colors.radius_md)
        .fill(colors.background)
        .border(
            1.0,
            if is_selected {
                colors.accent
            } else {
                colors.border
            },
        )
        .hover_fill(colors.background.mix(colors.foreground, 0.10))
        .press_fill(colors.background.mix(colors.foreground, 0.20))
        .hover_border(colors.accent)
        .press_border(colors.accent)
        .on_press(move |s: &mut State| {
            s.apply_settings(SettingsAction::ThemeChanged(choice));
        })
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(choice.label())
                        .font(small(12.0))
                        .color(colors.foreground)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    el().w(8.0)
                        .h(8.0)
                        .radius(colors.radius_full)
                        .fill(if is_selected {
                            colors.accent
                        } else {
                            colors.background
                        }),
                ),
        )
        .child(swatches)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    el().w_full()
                        .h(5.0)
                        .radius(colors.radius_sm)
                        .fill(colors.secondary),
                )
                .child(
                    el().w(56.0)
                        .h(5.0)
                        .radius(colors.radius_sm)
                        .fill(colors.accent.alpha(0.35)),
                ),
        )
}

/// One font dropdown: current font name, popup menu of every
/// available font on press.
fn font_button(
    palette: Palette,
    key: &'static str,
    current: FontChoice,
    pick: fn(FontChoice) -> SettingsAction,
) -> El {
    el().key(key)
        .label(current.name())
        .w(320.0)
        .h(32.0)
        .px(12.0)
        .radius(palette.radius_md)
        .fill(palette.secondary)
        .border(1.0, palette.border)
        .items_center()
        .hover_fill(palette.secondary.mix(palette.foreground, 0.10))
        .press_fill(palette.secondary.mix(palette.foreground, 0.20))
        .hover_border(palette.accent)
        .press_border(palette.accent)
        .on_press(move |_s: &mut State, tx: &mut Tx| {
            let choices = pirsa::app::available_fonts();
            let items: Vec<(String, String)> = choices
                .iter()
                .map(|choice| (choice.name().to_owned(), choice.name().to_owned()))
                .collect();
            let menu = PopupMenu::picker(items, current.name());
            tx.popup_menu(menu, key, move |s: &mut State, picked, tx| {
                if let Some(name) = picked
                    && let Some(choice) = pirsa::app::available_fonts()
                        .iter()
                        .find(|c| c.name() == name)
                {
                    s.apply_settings(pick(*choice));
                    s.apply_font_change(tx);
                }
            });
        })
        .child(
            text(current.name())
                .font(small(14.0))
                .color(palette.foreground)
                .grow(1.0)
                .truncate(),
        )
        .child(text("▾").font(small(12.0)).color(palette.muted))
}

/// Numeric stepper for the file-search result font size.
fn font_size_stepper(palette: Palette, size: u8) -> El {
    row()
        .items_center()
        .gap(8.0)
        .child(settings_button(
            palette,
            "file-font-size-minus",
            "−",
            ButtonKind::Default,
            move |s: &mut State| {
                s.apply_settings(SettingsAction::FileResultFontSizeChanged(
                    size.saturating_sub(1),
                ));
            },
        ))
        .child(
            el().key("file-font-size-value")
                .w(30.0)
                .items_center()
                .justify_center()
                .child(
                    text(format!("{size}"))
                        .font(small(14.0))
                        .color(palette.foreground),
                ),
        )
        .child(settings_button(
            palette,
            "file-font-size-plus",
            "+",
            ButtonKind::Default,
            move |s: &mut State| {
                s.apply_settings(SettingsAction::FileResultFontSizeChanged(
                    size.saturating_add(1),
                ));
            },
        ))
}

// One cohesive pane (theme grid, corner radius, fonts).
#[allow(clippy::too_many_lines)]
fn appearance_pane(s: &State, palette: Palette) -> El {
    let settings = s.launcher.settings();
    let animations_enabled = settings.animations;

    let mut grid = col()
        .key("theme-preview-grid")
        .w_full()
        .gap(8.0)
        .px(16.0)
        .py(12.0);
    for chunk in ThemeChoice::ALL.chunks(3) {
        let mut row_el = row().w_full().gap(8.0);
        for choice in chunk {
            row_el = row_el.child(theme_card(*choice, settings.theme, settings.corner_radius));
        }
        for _ in chunk.len()..3 {
            row_el = row_el.child(el().grow(1.0));
        }
        grid = grid.child(row_el);
    }

    let mut radius_row = row().w_full().gap(8.0);
    for choice in CornerRadius::ALL {
        let choice = *choice;
        let is_selected = choice == settings.corner_radius;
        radius_row = radius_row.child(
            col()
                .key(format!("corner-radius-{}", choice.key()))
                .label(format!("Corner radius {}", choice.label()))
                .grow(1.0)
                .items_center()
                .gap(8.0)
                .padding(8.0)
                .radius(palette.radius_md)
                .fill(if is_selected {
                    palette.secondary
                } else {
                    palette.background
                })
                .border(
                    1.0,
                    if is_selected {
                        palette.accent
                    } else {
                        palette.border
                    },
                )
                .hover_fill(
                    if is_selected {
                        palette.secondary
                    } else {
                        palette.background
                    }
                    .mix(palette.foreground, 0.10),
                )
                .press_fill(
                    if is_selected {
                        palette.secondary
                    } else {
                        palette.background
                    }
                    .mix(palette.foreground, 0.20),
                )
                .hover_border(palette.accent)
                .press_border(palette.accent)
                .on_press(move |s: &mut State| {
                    s.apply_settings(SettingsAction::CornerRadiusChanged(choice));
                })
                .child(
                    el().w(38.0)
                        .h(24.0)
                        .radius(choice.radius_lg())
                        .fill(if is_selected {
                            palette.accent
                        } else {
                            palette.secondary
                        })
                        .border(1.0, palette.border),
                )
                .child(
                    text(choice.label())
                        .font(small(12.0))
                        .color(palette.foreground),
                ),
        );
    }

    col()
        .w_full()
        .gap(20.0)
        .child(section_title("Theme", palette))
        .child(
            card(palette).child(
                el().key("theme-preview-scroll")
                    .w_full()
                    .h(256.0)
                    .radius(palette.radius_lg)
                    .child(
                        col()
                            .key("theme-scroll")
                            .w_full()
                            .h_full()
                            .scroll(ScrollSpec::default())
                            .child(grid),
                    ),
            ),
        )
        .child(section_title("Corner radius", palette))
        .child(
            card(palette).child(
                col()
                    .w_full()
                    .gap(8.0)
                    .padding(12.0)
                    .child(radius_row)
                    .child(
                        text(
                            "Cards and controls. Window corners follow Windows. \
                             Applies immediately.",
                        )
                        .font(small(12.0))
                        .color(palette.muted),
                    ),
            ),
        )
        .child(section_title("Motion", palette))
        .child(card(palette).child(setting_row(
            palette,
            "Animations",
            "Enable transitions, hover fades, and scroll glides. Disable for instant changes.",
            toggle_switch(
                palette,
                "animations-toggle",
                "Animations",
                settings.animations,
                move |s: &mut State| {
                    s.apply_settings(SettingsAction::AnimationsChanged(!animations_enabled));
                },
            ),
        )))
        .child(section_title("Fonts", palette))
        .child(
            card(palette).child(
                col()
                    .w_full()
                    .child(setting_row(
                        palette,
                        "App font",
                        "Base font used for launcher text.",
                        font_button(
                            palette,
                            "font-select",
                            settings.font,
                            SettingsAction::FontChanged,
                        ),
                    ))
                    .child(divider(palette))
                    .child(setting_row(
                        palette,
                        "App name font",
                        "Font used for application names.",
                        font_button(
                            palette,
                            "app-name-font-select",
                            settings.app_name_font,
                            SettingsAction::AppNameFontChanged,
                        ),
                    ))
                    .child(divider(palette))
                    .child(setting_row(
                        palette,
                        "Category font",
                        "Font used for section labels and categories.",
                        font_button(
                            palette,
                            "category-font-select",
                            settings.category_font,
                            SettingsAction::CategoryFontChanged,
                        ),
                    ))
                    .child(divider(palette))
                    .child(setting_row(
                        palette,
                        "File result font size",
                        "Font size (10–24 px) used in file search results.",
                        font_size_stepper(palette, settings.file_result_font_size),
                    )),
            ),
        )
}

fn keybindings_pane(s: &State, palette: Palette) -> El {
    let settings = s.launcher.settings();
    let recording = s.launcher.settings_ui().recording();
    let mut rows = col().w_full();
    for (index, action) in BindingAction::ALL.iter().enumerate() {
        let action = *action;
        let is_recording = recording == Some(action);
        let bound = settings.binding(action);
        let is_default = bound == action.default_chord().as_ref();

        let keys = if is_recording {
            text("Press a combination…")
                .font(small(14.0))
                .color(palette.muted)
                .grow(1.0)
        } else if let Some(chord) = bound {
            kbd_combo(&chord.label(), palette).grow(1.0)
        } else {
            text("Unassigned")
                .font(small(14.0))
                .color(palette.muted)
                .grow(1.0)
        };

        let mut row_el = el()
            .key(format!("binding-{action:?}"))
            .w_full()
            .px(8.0)
            .py(4.0)
            .items_center()
            .gap(8.0);
        if index % 2 == 1 {
            row_el = row_el.fill(palette.foreground.alpha(0.08));
        }
        // Rows are flex rows; el() defaults to row layout.
        row_el = row_el
            .child(
                text(action.label())
                    .font(small(14.0))
                    .color(palette.foreground)
                    .grow(1.0)
                    .truncate(),
            )
            .child(keys)
            .child(
                el().key(format!("record-{action:?}"))
                    .label(if is_recording {
                        format!("Recording {} binding", action.label())
                    } else {
                        format!("Record binding for {}", action.label())
                    })
                    .px(8.0)
                    .py(3.0)
                    .radius(palette.radius_sm)
                    .fill(palette.background)
                    .border(1.0, palette.border)
                    .hover_fill(palette.secondary)
                    .press_fill(palette.border)
                    .hover_border(palette.accent)
                    .press_border(palette.accent)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.apply_settings(SettingsAction::BindingRecordRequested(action));
                        tx.focus("settings-root", false);
                    })
                    .child(
                        text(if is_recording {
                            "Listening…"
                        } else {
                            "Record"
                        })
                        .font(small(12.0))
                        .color(palette.foreground),
                    ),
            )
            .child(
                el().key(format!("reset-{action:?}"))
                    .label(format!("Reset {} binding to default", action.label()))
                    .px(8.0)
                    .py(3.0)
                    .radius(palette.radius_sm)
                    .fill(palette.background)
                    .border(1.0, palette.border)
                    .hover_fill(palette.secondary)
                    .press_fill(palette.border)
                    .hover_border(palette.accent)
                    .press_border(palette.accent)
                    .on_press(move |s: &mut State| {
                        s.apply_settings(SettingsAction::BindingReset(action));
                    })
                    .items_center()
                    .justify_center()
                    .child(super::icons::icon(
                        &super::icons::set().restart,
                        if is_default {
                            palette.muted
                        } else {
                            palette.foreground
                        },
                        14.0,
                    )),
            );
        rows = rows.child(row_el);
    }
    rows
}

fn removable_row(
    palette: Palette,
    label_text: String,
    leading: Option<&'static rune::Pixels>,
    on_remove: impl Fn(&mut State) + 'static,
) -> El {
    let mut row_el = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], palette.border);
    if let Some(pixels) = leading {
        row_el = row_el.child(super::icons::icon(pixels, palette.muted, 14.0));
    }
    row_el
        .child(
            text(label_text.clone())
                .font(small(14.0))
                .color(palette.foreground)
                .grow(1.0)
                .truncate(),
        )
        .child(
            el().key(format!("remove-{label_text}"))
                .label(format!("Remove {label_text}"))
                .padding(4.0)
                .items_center()
                .radius(palette.radius_md)
                .hover_fill(palette.foreground.alpha(0.10))
                .press_fill(palette.foreground.alpha(0.20))
                .on_press(on_remove)
                .child(super::icons::icon(
                    &super::icons::set().delete,
                    palette.muted,
                    14.0,
                )),
        )
}

fn scope_table(palette: Palette, id: &str, empty: &str, mut rows: Vec<El>) -> El {
    let body = if rows.is_empty() {
        el().w_full().px(12.0).py(8.0).child(
            text(empty.to_owned())
                .font(small(14.0))
                .color(palette.muted),
        )
    } else {
        let mut col_el = col().w_full();
        for row_el in rows.drain(..) {
            col_el = col_el.child(row_el);
        }
        col_el
    };
    el().key(id.to_owned())
        .w_full()
        .radius(palette.radius_md)
        .border(1.0, palette.border)
        .fill(palette.secondary)
        .child(body)
}

fn scope_section(title: El, controls: El, table: El) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(title)
        .child(controls)
        .child(table)
}

fn draft_input(
    palette: Palette,
    key: &'static str,
    label: &'static str,
    value: &TextEdit,
    on_edit: fn(&mut State) -> &mut TextEdit,
) -> El {
    let _ = palette;
    text_input(value, TextStyle::new(14.0, 400.0).lh(22.0))
        .key(key)
        .label(label)
        .grow(1.0)
        .single_line()
        .on_edit(on_edit)
}

// One cohesive pane builder (roots list, exclusions, depth, toggles).
#[allow(clippy::too_many_lines)]
fn file_search_pane(s: &State, palette: Palette) -> El {
    let scope = s.launcher.scope();

    let include_rows: Vec<El> = scope
        .include
        .iter()
        .map(|path| {
            let path = path.clone();
            removable_row(
                palette,
                path.display().to_string(),
                Some(&super::icons::set().folder),
                move |s: &mut State| {
                    s.apply_settings(SettingsAction::IncludeRemoved(path.clone()));
                },
            )
        })
        .collect();
    let exclude_rows: Vec<El> = scope
        .exclude
        .iter()
        .map(|rule| {
            let rule = rule.clone();
            removable_row(palette, rule.clone(), None, move |s: &mut State| {
                s.apply_settings(SettingsAction::ExcludeRemoved(rule.clone()));
            })
        })
        .collect();
    let dot_rows: Vec<El> = scope
        .dot_names
        .iter()
        .map(|name| {
            let name = name.clone();
            removable_row(palette, name.clone(), None, move |s: &mut State| {
                s.apply_settings(SettingsAction::DotNameRemoved(name.clone()));
            })
        })
        .collect();

    let depth = scope.depth;
    let enabled = scope.skip_dotfiles;

    col()
        .w_full()
        .gap(12.0)
        .child(scope_section(
            section_title("Included folders", palette),
            row().child(settings_button(
                palette,
                "add-folder",
                "+ Add folder…",
                ButtonKind::Primary,
                |s: &mut State| s.apply_settings(SettingsAction::AddFolderRequested),
            )),
            scope_table(palette, "include-list", "No folders added.", include_rows),
        ))
        .child(scope_section(
            section_title("Excluded names", palette),
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(draft_input(
                    palette,
                    "exclude-input",
                    "Excluded name",
                    s.exclude_input.edit(),
                    |s: &mut State| s.exclude_input.on_edit(),
                ))
                .child(settings_button(
                    palette,
                    "exclude-add",
                    "Add",
                    ButtonKind::Secondary,
                    |s: &mut State| s.apply_settings(SettingsAction::ExcludeAdded),
                )),
            scope_table(palette, "exclude-list", "No excluded names.", exclude_rows),
        ))
        .child(scope_section(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(section_title("Dot and tool artifacts", palette))
                .child(el().grow(1.0))
                .child(
                    text("Skip listed names")
                        .font(small(12.0))
                        .color(palette.muted),
                )
                .child(toggle_switch(
                    palette,
                    "dotfiles-toggle",
                    "Skip listed names",
                    enabled,
                    move |s: &mut State| {
                        s.apply_settings(SettingsAction::DotFilesToggled(!enabled));
                    },
                )),
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(draft_input(
                    palette,
                    "dot-input",
                    "Artifact name",
                    s.dot_input.edit(),
                    |s: &mut State| s.dot_input.on_edit(),
                ))
                .child(settings_button(
                    palette,
                    "dot-add",
                    "Add",
                    ButtonKind::Secondary,
                    |s: &mut State| s.apply_settings(SettingsAction::DotNameAdded),
                )),
            scope_table(palette, "dot-list", "No artifact names.", dot_rows),
        ))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text("Depth").font(small(14.0)).color(palette.foreground))
                .child(settings_button(
                    palette,
                    "depth-minus",
                    "−",
                    ButtonKind::Default,
                    move |s: &mut State| {
                        s.apply_settings(SettingsAction::DepthChanged(depth.saturating_sub(1)));
                    },
                ))
                .child(
                    text(depth.to_string())
                        .font(small(14.0))
                        .color(palette.foreground)
                        .w(20.0),
                )
                .child(settings_button(
                    palette,
                    "depth-plus",
                    "+",
                    ButtonKind::Default,
                    move |s: &mut State| {
                        s.apply_settings(SettingsAction::DepthChanged(depth.saturating_add(1)));
                    },
                )),
        )
}

// One cohesive pane (index status, usage, history clears).
#[allow(clippy::too_many_lines)]
fn maintenance_pane(s: &State, palette: Palette) -> El {
    let ui = s.launcher.settings_ui();
    let status = match s.launcher.file_search().status().phase {
        IndexPhase::Building => "Building…".to_owned(),
        IndexPhase::Ready => format!("{} entries", s.launcher.file_search().status().entries),
        IndexPhase::Failed => "Build failed".to_owned(),
        IndexPhase::Idle => "Not built".to_owned(),
    };

    let mut pane = col()
        .w_full()
        .gap(16.0)
        .child(section_title("File index", palette))
        .child(text(status).font(small(14.0)).color(palette.foreground))
        .child(
            row()
                .gap(8.0)
                .child(settings_button(
                    palette,
                    "refresh-usage",
                    "Refresh usage",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::RefreshUsage),
                ))
                .child(settings_button(
                    palette,
                    "rebuild-index",
                    "Rebuild index",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::RebuildIndex),
                )),
        )
        .child(section_title("Most used", palette));

    if ui.usage_rows().is_empty() {
        pane = pane.child(text("No usage yet.").font(small(14.0)).color(palette.muted));
    } else {
        let mut usage = col().w_full().gap(4.0);
        for row_data in ui.usage_rows() {
            usage = usage.child(
                row()
                    .w_full()
                    .items_center()
                    .px(8.0)
                    .py(4.0)
                    .radius(palette.radius_sm)
                    .fill(palette.secondary)
                    .child(
                        text(row_data.label.clone())
                            .font(small(14.0))
                            .color(palette.foreground)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(format!("{} launches", row_data.launches))
                            .font(small(14.0))
                            .color(palette.foreground),
                    ),
            );
        }
        pane = pane.child(usage);
    }

    if ui.confirm_reset() {
        pane = pane.child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text("Reset all launch history?")
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0),
                )
                .child(settings_button(
                    palette,
                    "reset-confirm",
                    "Reset",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::ResetUsageConfirmed),
                ))
                .child(settings_button(
                    palette,
                    "reset-cancel",
                    "Cancel",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::ResetUsageCancelled),
                )),
        );
    } else {
        pane = pane.child(settings_button(
            palette,
            "reset-usage",
            "Reset history…",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ResetUsageRequested),
        ));
    }

    let paused = s.launcher.settings().clipboard_paused;
    pane.child(section_title("Calculator history", palette))
        .child(settings_button(
            palette,
            "clear-calc-history",
            "Clear calculator history",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ClearCalculatorHistory),
        ))
        .child(section_title("Clipboard history", palette))
        .child(settings_button(
            palette,
            "clear-clipboard-history",
            "Clear clipboard history",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ClearClipboardHistory),
        ))
        .child(settings_button(
            palette,
            "clipboard-capture-toggle",
            if paused {
                "Resume clipboard capture"
            } else {
                "Pause clipboard capture"
            },
            ButtonKind::Default,
            move |s: &mut State| {
                s.apply_settings(SettingsAction::ClipboardCapturePausedChanged(!paused));
            },
        ))
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    super::apply_motion_preference(s, cx);
    let palette = Palette::new(s.launcher.theme(), s.launcher.settings().corner_radius);
    let ui = s.launcher.settings_ui();
    let category = ui.category();

    let detail = match category {
        SettingsCategory::Appearance => appearance_pane(s, palette),
        SettingsCategory::Keybindings => keybindings_pane(s, palette),
        SettingsCategory::FileSearch => file_search_pane(s, palette),
        SettingsCategory::Maintenance => maintenance_pane(s, palette),
    };

    let mut right = col()
        .grow(1.0)
        .h_full()
        .child(header(s, palette))
        .child(divider(palette))
        .child(
            col()
                .key("settings-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(col().w_full().padding(20.0).child(detail)),
        );

    if let Some(notice) = ui.notice() {
        right = right.child(
            el().w_full().px(20.0).pb(16.0).child(
                el().w_full()
                    .px(12.0)
                    .py(8.0)
                    .radius(palette.radius_md)
                    .fill(palette.danger.alpha(0.15))
                    .child(
                        text(notice.to_owned())
                            .font(small(14.0))
                            .color(palette.danger),
                    ),
            ),
        );
    }

    row()
        .key("settings-root")
        .role("application")
        .w_full()
        .h_full()
        .fill(palette.background)
        .focusable(true)
        .on_key_preview(settings_on_key)
        .child(nav(s, palette))
        .child(el().w(1.0).h_full().fill(palette.border))
        .child(right)
}
