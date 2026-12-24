//! Settings File search pane: scope lists, drafts, and depth.

use pirsa::app::SettingsAction;
use rune::{El, TextEdit, TextStyle, col, el, row, text, text_input};

use super::super::palette::Palette;
use super::super::{State, small};
use super::controls::{ButtonKind, section_title, settings_button, toggle_switch};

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
        row_el = row_el.child(crate::icons::icon(pixels, palette.muted, 14.0));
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
                .child(crate::icons::icon(
                    &crate::icons::set().delete,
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
pub(super) fn file_search_pane(s: &State, palette: Palette) -> El {
    let scope = s.launcher.scope();

    let include_rows: Vec<El> = scope
        .include
        .iter()
        .map(|path| {
            let path = path.clone();
            removable_row(
                palette,
                path.display().to_string(),
                Some(&crate::icons::set().folder),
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
