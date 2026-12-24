//! Settings Appearance pane: themes, corner radius, motion, fonts.

use pirsa::app::SettingsAction;
use pirsa_config::settings::{CornerRadius, FontChoice, ThemeChoice};
use rune::{El, PopupMenu, ScrollSpec, Tx, col, el, row, text};

use super::super::palette::Palette;
use super::super::{State, small};
use super::controls::{
    ButtonKind, card, divider, section_title, setting_row, settings_button, toggle_switch,
};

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
pub(super) fn appearance_pane(s: &State, palette: Palette) -> El {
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
