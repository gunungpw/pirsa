//! The settings window.

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, pick_list, row, scrollable, slider,
    text, text_input,
};
use iced::{Alignment, Element, Font, Length};

use pirsa_config::search_scope::{DriveDetails, DriveKind, DriveMode};
use pirsa_config::settings::ThemeChoice;
use pirsa_config::{BindingAction, KeyChord};

use super::style::*;
use super::*;

pub fn settings_view<'a>(view: SettingsView<'a>) -> Element<'a, SettingsMessage> {
    let SettingsView {
        settings,
        fonts,
        scope,
        drives,
        trigger_draft,
        exclude_draft,
        index_status,
        theme,
        notice,
        usage_rows,
        confirm_reset_usage,
        recording,
        category,
    } = view;

    let colors = Colors::from_theme(theme);
    let font = Font::with_name(settings.font.name());
    let app_name_font = Font::with_name(settings.app_name_font.name());
    let category_font = Font::with_name(settings.category_font.name());

    let font_picker = pick_list(fonts, Some(settings.font), SettingsMessage::FontChanged)
        .text_size(14)
        .padding([8, 10])
        .font(font)
        .width(Length::Fill)
        .style(pick_list_style);

    let app_name_font_picker = pick_list(
        fonts,
        Some(settings.app_name_font),
        SettingsMessage::AppNameFontChanged,
    )
    .text_size(14)
    .padding([8, 10])
    .font(font)
    .width(Length::Fill)
    .style(pick_list_style);

    let category_font_picker = pick_list(
        fonts,
        Some(settings.category_font),
        SettingsMessage::CategoryFontChanged,
    )
    .text_size(14)
    .padding([8, 10])
    .font(font)
    .width(Length::Fill)
    .style(pick_list_style);

    let theme_picker = pick_list(
        ThemeChoice::ALL,
        Some(settings.theme),
        SettingsMessage::ThemeChanged,
    )
    .text_size(14)
    .padding([8, 10])
    .font(font)
    .width(Length::Fill)
    .style(pick_list_style);

    let notice: Element<'a, SettingsMessage> = match notice {
        Some(notice) => column![
            Space::new().height(8),
            text(notice).size(11).font(font).color(colors.danger),
            Space::new().height(8),
        ]
        .into(),
        None => Space::new().height(0).into(),
    };

    let maintenance = settings_pane(
        "Index and launch-history maintenance.",
        maintenance_section_items(index_status, usage_rows, confirm_reset_usage, colors, font),
        colors,
        font,
    );

    let preview = container(
        row![
            text("Terminal")
                .size(15)
                .font(semibold_font(app_name_font))
                .color(colors.text),
            text("Windows app")
                .size(11)
                .font(category_font)
                .color(colors.dim),
        ]
        .spacing(9)
        .align_y(Alignment::End),
    )
    .width(Length::Fill)
    .padding(16)
    .style(preview_style);

    let close = button(
        text("Close")
            .size(12)
            .font(semibold_font(font))
            .color(colors.on_accent),
    )
    .on_press(SettingsMessage::Close)
    .padding([8, 18])
    .style(primary_button_style);

    let appearance = settings_pane(
        "Fonts and colors for the launcher. Custom fonts come from ~/.local/share/fonts.",
        vec![
            settings_field(
                "UI font",
                "Used across the launcher and this window.",
                font_picker.into(),
                colors,
                font,
            ),
            settings_field(
                "App name font",
                "Applied to the app name in each result.",
                app_name_font_picker.into(),
                colors,
                font,
            ),
            settings_field(
                "Category font",
                "Applied to the sample row above.",
                category_font_picker.into(),
                colors,
                font,
            ),
            settings_field(
                "Theme",
                "Colors for the launcher and this window.",
                theme_picker.into(),
                colors,
                font,
            ),
            settings_field(
                "Preview",
                "A sample result row using the current fonts and theme.",
                preview.into(),
                colors,
                font,
            ),
        ],
        colors,
        font,
    );

    let file_search = settings_pane(
        "How file search is triggered and which folders it covers.",
        search_section_items(
            scope,
            trigger_draft,
            drives,
            exclude_draft,
            index_status,
            colors,
            font,
        ),
        colors,
        font,
    );

    let mut binding_rows: Vec<Element<'a, SettingsMessage>> = Vec::new();

    for action in BindingAction::ALL {
        let active = recording == Some(*action);
        let label = if active {
            "Press a combination…".to_owned()
        } else {
            settings
                .binding(*action)
                .map_or_else(|| "Unassigned".to_owned(), KeyChord::label)
        };

        let record = button(text(label).size(11).font(font).color(colors.text))
            .on_press(SettingsMessage::BindingRecordRequested(*action))
            .padding([5, 10])
            .style(ghost_button_style);

        let side: Element<'a, SettingsMessage> = if active {
            button(text("Cancel").size(11).font(font).color(colors.muted))
                .on_press(SettingsMessage::BindingRecordCancelled)
                .padding([5, 10])
                .style(ghost_button_style)
                .into()
        } else if settings.binding(*action).is_some() && !action.is_global() {
            remove_button(font, colors, SettingsMessage::BindingCleared(*action))
        } else {
            Space::new().into()
        };

        binding_rows.push(
            row![
                text(action.label())
                    .size(11)
                    .font(font)
                    .color(colors.dim)
                    .width(Length::Fill),
                record,
                side,
            ]
            .width(Length::Fill)
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    let keybindings = settings_pane(
        "Click a command, then press a key combination. Escape cancels; Backspace clears local bindings.",
        vec![column(binding_rows).spacing(6).into()],
        colors,
        font,
    );

    // First column: the categories. Second column: the settings of the selected
    // category, scrolled because the window has a fixed size.
    let mut nav_items: Vec<Element<'a, SettingsMessage>> = Vec::new();

    for item in SettingsCategory::ALL {
        let is_selected = *item == category;
        let label_font = if is_selected {
            semibold_font(font)
        } else {
            font
        };

        nav_items.push(
            button(
                text(item.label())
                    .size(12)
                    .font(label_font)
                    .width(Length::Fill),
            )
            .on_press(SettingsMessage::CategorySelected(*item))
            .width(Length::Fill)
            .padding([7, 10])
            .style(move |theme, status| settings_nav_style(theme, status, is_selected))
            .into(),
        );
    }

    let nav = container(column(nav_items).spacing(2).width(Length::Fill))
        .width(SETTINGS_NAV_WIDTH)
        .height(Length::Fill)
        .padding(6)
        .style(settings_card_style);

    let detail: Element<'a, SettingsMessage> = match category {
        SettingsCategory::Appearance => appearance,
        SettingsCategory::Keybindings => keybindings,
        SettingsCategory::FileSearch => file_search,
        SettingsCategory::Maintenance => maintenance,
    };

    let body = row![
        nav,
        Space::new().width(14),
        scrollable(detail).width(Length::Fill).height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Start);

    // The window has no title bar, so the header doubles as the drag handle and
    // carries its own dismiss button.
    let header_title = mouse_area(
        column![
            text("Settings")
                .size(24)
                .font(bold_font(font))
                .color(colors.text),
            text("Changes apply immediately.")
                .size(11)
                .font(font)
                .color(colors.dim),
        ]
        .spacing(2)
        .width(Length::Fill),
    )
    .on_press(SettingsMessage::DragWindow);

    let dismiss = button(text("×").size(18).font(font).color(colors.muted))
        .on_press(SettingsMessage::Close)
        .padding([2, 10])
        .style(ghost_button_style);

    let content = column![
        row![header_title, Space::new().width(12), dismiss]
            .width(Length::Fill)
            .align_y(Alignment::Start),
        Space::new().height(16),
        notice,
        body,
        Space::new().height(12),
        row![Space::new().width(Length::Fill), close]
            .width(Length::Fill)
            .align_y(Alignment::Center),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([20, 22])
        .style(settings_root_style)
        .into()
}

/// File-search configuration: trigger, scope, drives, extra folders,
/// exclusions, depth, hidden entries, and the index state.
fn search_section_items<'a>(
    scope: &'a SearchScope,
    trigger_draft: &'a str,
    drives: &'a [DriveDetails],
    exclude_draft: &'a str,
    index_status: IndexStatus,
    colors: Colors,
    font: Font,
) -> Vec<Element<'a, SettingsMessage>> {
    let trigger_input = text_input("e.g. : or >", trigger_draft)
        .on_input(SettingsMessage::TriggerDraftChanged)
        .on_submit(SettingsMessage::TriggerCommitted)
        .padding([7, 9])
        .size(12)
        .font(font)
        .style(field_input_style)
        .width(Length::Fill);

    let set_trigger = button(text("Set").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::TriggerCommitted)
        .padding([3, 10])
        .style(ghost_button_style);
    let preset_picker = pick_list(
        ScopePreset::ALL,
        Some(ScopePreset::of(&scope.drives)),
        SettingsMessage::ScopePresetChanged,
    )
    .text_size(14)
    .padding([8, 10])
    .font(font)
    .width(Length::Fill)
    .style(pick_list_style);

    let mut drive_rows: Vec<Element<'a, SettingsMessage>> = Vec::new();

    for drive in drives {
        let letter = drive.info.letter;
        let selected = drive_selected(&scope.drives, drive);

        drive_rows.push(
            checkbox(selected)
                .label(drive.summary())
                .on_toggle(move |checked| SettingsMessage::DriveToggled(letter, checked))
                .text_size(12)
                .font(font)
                .into(),
        );
    }

    if drive_rows.is_empty() {
        drive_rows.push(
            text("No searchable drives were found.")
                .size(11)
                .font(font)
                .color(colors.dim)
                .into(),
        );
    }

    let mut include_rows: Vec<Element<'a, SettingsMessage>> = Vec::new();

    for path in &scope.include {
        include_rows.push(
            row![
                text(path.display().to_string())
                    .size(11)
                    .font(font)
                    .color(colors.muted)
                    .width(Length::Fill),
                remove_button(font, colors, SettingsMessage::IncludeRemoved(path.clone())),
            ]
            .width(Length::Fill)
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    let add_folder = button(text("Add folder…").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::AddFolderRequested)
        .padding([3, 8])
        .style(ghost_button_style);

    let exclude_input = text_input("Add an exclusion…", exclude_draft)
        .on_input(SettingsMessage::ExcludeDraftChanged)
        .on_submit(SettingsMessage::ExcludeAdded)
        .padding([7, 9])
        .size(12)
        .font(font)
        .style(field_input_style)
        .width(Length::Fill);

    let add_exclude = button(text("Add").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::ExcludeAdded)
        .padding([3, 10])
        .style(ghost_button_style);

    let mut rule_rows: Vec<Element<'a, SettingsMessage>> = Vec::new();

    for rule in &scope.exclude {
        rule_rows.push(
            row![
                text(rule.clone())
                    .size(11)
                    .font(font)
                    .color(colors.muted)
                    .width(Length::Fill),
                remove_button(font, colors, SettingsMessage::ExcludeRemoved(rule.clone())),
            ]
            .width(Length::Fill)
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    let depth = slider(1.0_f32..=12.0_f32, scope.depth as f32, |value: f32| {
        SettingsMessage::DepthChanged(value.round() as u8)
    })
    .step(1.0_f32)
    .on_release(SettingsMessage::ScopeCommitted)
    .width(Length::Fill);

    let hidden = checkbox(scope.include_hidden)
        .label("Include hidden files and folders")
        .on_toggle(SettingsMessage::HiddenToggled)
        .text_size(12)
        .font(font);

    let status_text = index_status_text(index_status);

    let rebuild = button(text("Rebuild").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::RebuildIndex)
        .padding([3, 10])
        .style(ghost_button_style);

    let items: Vec<Element<'a, SettingsMessage>> = vec![
        settings_field(
            "Trigger",
            "Start a query with this to search files and folders. Press Set; 1–8 characters, no spaces or =.",
            row![trigger_input, set_trigger]
                .width(Length::Fill)
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
            colors,
            font,
        ),
        settings_field(
            "Scope",
            "Which drives the file index searches.",
            preset_picker.into(),
            colors,
            font,
        ),
        settings_subgroup(
            "Drives",
            vec![column(drive_rows).spacing(4).into()],
            colors,
            font,
        ),
        settings_subgroup(
            "Extra folders",
            vec![column(include_rows).spacing(2).into(), add_folder.into()],
            colors,
            font,
        ),
        settings_subgroup(
            "Excluded names or paths",
            vec![
                row![exclude_input, add_exclude]
                    .width(Length::Fill)
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .into(),
                column(rule_rows).spacing(2).into(),
            ],
            colors,
            font,
        ),
        settings_field(
            "Search depth",
            "How many folder levels the index descends.",
            depth.into(),
            colors,
            font,
        ),
        hidden.into(),
        row![
            text(status_text)
                .size(10)
                .font(font)
                .color(colors.dim)
                .width(Length::Fill),
            rebuild,
        ]
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into(),
    ];

    items
}

/// Maintenance actions that used to live in the separate CLI binary.
fn maintenance_section_items<'a>(
    index_status: IndexStatus,
    usage_rows: &'a [UsageRow],
    confirm_reset_usage: bool,
    colors: Colors,
    font: Font,
) -> Vec<Element<'a, SettingsMessage>> {
    let status_text = index_status_text(index_status);
    let rebuild = button(text("Rebuild").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::RebuildIndex)
        .padding([3, 10])
        .style(ghost_button_style);

    let index_group = settings_subgroup(
        "Index",
        vec![
            row![
                text(status_text)
                    .size(10)
                    .font(font)
                    .color(colors.dim)
                    .width(Length::Fill),
                rebuild,
            ]
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .into(),
        ],
        colors,
        font,
    );

    let reset: Element<'a, SettingsMessage> = if confirm_reset_usage {
        let cancel = button(text("Cancel").size(11).font(font).color(colors.muted))
            .on_press(SettingsMessage::ResetUsageCancelled)
            .padding([3, 10])
            .style(ghost_button_style);
        let confirm = button(
            text("Reset")
                .size(11)
                .font(semibold_font(font))
                .color(colors.on_accent),
        )
        .on_press(SettingsMessage::ResetUsageConfirmed)
        .padding([3, 10])
        .style(primary_button_style);

        row![
            text("Clear all launch history?")
                .size(11)
                .font(font)
                .color(colors.warning)
                .width(Length::Fill),
            cancel,
            confirm,
        ]
        .width(Length::Fill)
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    } else {
        button(
            text("Reset history…")
                .size(11)
                .font(font)
                .color(colors.muted),
        )
        .on_press(SettingsMessage::ResetUsageRequested)
        .padding([3, 10])
        .style(ghost_button_style)
        .into()
    };

    let refresh = button(text("Refresh").size(11).font(font).color(colors.muted))
        .on_press(SettingsMessage::RefreshUsage)
        .padding([3, 10])
        .style(ghost_button_style);

    let mut usage_items: Vec<Element<'a, SettingsMessage>> = Vec::new();

    if usage_rows.is_empty() {
        usage_items.push(
            text("No launch history yet.")
                .size(10)
                .font(font)
                .color(colors.dim)
                .into(),
        );
    } else {
        for row in usage_rows {
            usage_items.push(
                row![
                    text(row.label.clone())
                        .size(11)
                        .font(font)
                        .color(colors.muted)
                        .width(Length::Fill),
                    text(format!("{} launches", row.launches))
                        .size(10)
                        .font(font)
                        .color(colors.dim),
                ]
                .width(Length::Fill)
                .align_y(Alignment::Center)
                .into(),
            );
        }
    }

    let history_group = settings_subgroup(
        "Launch history",
        vec![
            text("Clears frecency for apps and files. This cannot be undone.")
                .size(10)
                .font(font)
                .color(colors.dim)
                .into(),
            reset,
            row![
                text("Most used")
                    .size(11)
                    .font(font)
                    .color(colors.muted)
                    .width(Length::Fill),
                refresh,
            ]
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .into(),
            column(usage_items).spacing(2).into(),
        ],
        colors,
        font,
    );

    vec![index_group, history_group]
}

fn index_status_text(index_status: IndexStatus) -> String {
    if index_status.building {
        format!("Indexing… {} entries so far", index_status.entries)
    } else if index_status.ready {
        format!("{} entries indexed", index_status.entries)
    } else {
        "Index not built yet".to_owned()
    }
}

fn drive_selected(mode: &DriveMode, drive: &DriveDetails) -> bool {
    match mode {
        DriveMode::Profile => false,
        DriveMode::All => true,
        DriveMode::Fixed => drive.info.kind == DriveKind::Fixed,
        DriveMode::Selected(letters) => letters.contains(&drive.info.letter),
    }
}

fn remove_button<'a>(
    font: Font,
    colors: Colors,
    message: SettingsMessage,
) -> Element<'a, SettingsMessage> {
    button(text("×").size(13).font(font).color(colors.muted))
        .on_press(message)
        .padding([0, 6])
        .style(ghost_button_style)
        .into()
}

fn settings_field<'a>(
    label: &'a str,
    hint: &'a str,
    control: Element<'a, SettingsMessage>,
    colors: Colors,
    font: Font,
) -> Element<'a, SettingsMessage> {
    let mut rows = column![text(label).size(11).font(font).color(colors.muted)]
        .spacing(3)
        .width(Length::Fill);

    if !hint.is_empty() {
        rows = rows.push(text(hint).size(10).font(font).color(colors.dim));
    }

    rows.push(Space::new().height(3))
        .push(control)
        .width(Length::Fill)
        .into()
}

/// A labelled group inside a category, used for the list-style controls in the
/// folder-search section.
fn settings_subgroup<'a>(
    label: &'a str,
    items: Vec<Element<'a, SettingsMessage>>,
    colors: Colors,
    font: Font,
) -> Element<'a, SettingsMessage> {
    let mut rows = column![text(label).size(11).font(font).color(colors.muted)]
        .spacing(4)
        .width(Length::Fill);

    for item in items {
        rows = rows.push(item);
    }

    rows.into()
}

/// The card that holds the settings of the selected category.
fn settings_pane<'a>(
    description: &'a str,
    items: Vec<Element<'a, SettingsMessage>>,
    colors: Colors,
    font: Font,
) -> Element<'a, SettingsMessage> {
    let mut rows = column![
        text(description).size(11).font(font).color(colors.dim),
        Space::new().height(14),
    ]
    .width(Length::Fill);

    for (position, item) in items.into_iter().enumerate() {
        if position > 0 {
            rows = rows.push(Space::new().height(12));
        }

        rows = rows.push(item);
    }

    container(rows)
        .width(Length::Fill)
        .padding(14)
        .style(settings_card_style)
        .into()
}
