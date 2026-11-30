//! The launcher window: search field, calculation card, and ranked rows.

use iced::border;
use iced::widget::image::Handle;
use iced::widget::text::Wrapping;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use iced::widget::{Image, Space, button, column, container, mouse_area, row, text, text_input};
use iced::{Alignment, Color, Element, Font, Length};

use pirsa_calc::CalcKind;
use pirsa_core::folders;
use pirsa_core::{AppEntry, FileEntry, LaunchTarget, ResultRow};

use super::style::*;
use super::*;

/// Material Symbols folder glyph, pre-rendered as straight white RGBA with
/// alpha coverage. It is tinted with the active accent at runtime.
const FOLDER_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--folder.rgba");
const FOLDER_ICON_SIZE: u32 = 24;

pub fn view(app: ViewState<'_>) -> Element<'_, Message> {
    let colors = Colors::from_theme(app.theme);
    let font = app.font;
    let body = if app.mode == Mode::Calculator {
        calculator_panel(app, colors, font)
    } else {
        result_list(app, colors, font)
    };

    let content = column![
        search_row(app, colors, font),
        Space::new().height(12),
        section_label(app, colors, font),
        Space::new().height(6),
        body,
        Space::new().height(Length::Fill),
        footer(app, colors, font),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([20, 22])
        .style(root_style)
        .into()
}

fn search_row(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let file_mode =
        app.mode == Mode::Search && folders::folder_term(app.query, &app.scope.trigger).is_some();
    let placeholder = if app.mode == Mode::Calculator {
        "Calculate…".to_owned()
    } else if file_mode {
        "Search files and folders…".to_owned()
    } else {
        "Type to Search".to_owned()
    };
    let field = text_input(&placeholder, app.query)
        .id(INPUT_ID)
        .on_input(Message::QueryChanged)
        .padding([0, 0])
        .size(20)
        .font(font)
        .style(search_input_style)
        .width(Length::Fill);

    let clear: Element<'_, Message> = if app.query.is_empty() {
        Space::new().width(22).into()
    } else {
        button(text("×").size(15).font(font).color(colors.muted))
            .on_press(Message::ClearQuery)
            .width(24)
            .height(24)
            .padding(0)
            .style(ghost_button_style)
            .into()
    };

    row![field, clear]
        .width(Length::Fill)
        .height(54)
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

fn calculator_panel(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    if let Some(calc) = app.calc {
        let glyph = match calc.kind {
            CalcKind::Math => "=",
            CalcKind::Unit => "↔",
        };
        let badge = container(
            text(glyph)
                .size(18)
                .font(bold_font(font))
                .color(colors.on_accent),
        )
        .width(34)
        .height(34)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(calc_badge_style);

        let detail = if calc.detail.is_empty() {
            "Enter copies the result".to_owned()
        } else {
            calc.detail.clone()
        };
        let content = row![
            badge,
            column![
                text(calc.expression.as_str())
                    .size(13)
                    .font(medium_font(font))
                    .color(colors.dim)
                    .wrapping(Wrapping::Word),
                text(calc.primary.as_str())
                    .size(34)
                    .font(medium_font(font))
                    .color(colors.accent)
                    .wrapping(Wrapping::Word),
                text(detail)
                    .size(11)
                    .font(font)
                    .color(colors.dim)
                    .wrapping(Wrapping::Word),
            ]
            .spacing(6)
            .width(Length::Fill),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        return mouse_area(
            container(content)
                .width(Length::Fill)
                .height(result_area_height(app))
                .padding([16, 12])
                .align_y(Alignment::Center)
                .style(calculator_panel_style),
        )
        .on_press(Message::CopyCalc)
        .into();
    }

    if let Some(error) = app.calc_error {
        return container(
            column![
                text("Calculation error")
                    .size(16)
                    .font(medium_font(font))
                    .color(colors.danger),
                text(error)
                    .size(12)
                    .font(font)
                    .color(colors.danger)
                    .wrapping(Wrapping::Word),
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .height(result_area_height(app))
        .padding([16, 12])
        .align_y(Alignment::Center)
        .style(calculator_panel_style)
        .into();
    }

    container(
        column![
            text("Calculator")
                .size(20)
                .font(medium_font(font))
                .color(colors.text),
            text("Numbat is ready. Try 2 + 2, 1 inch to cm, or 100 km/h to mph.")
                .size(12)
                .font(font)
                .color(colors.dim)
                .wrapping(Wrapping::Word),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .height(result_area_height(app))
    .padding([16, 12])
    .align_y(Alignment::Center)
    .style(calculator_panel_style)
    .into()
}

/// The fixed height shared by the result list and the calculator panel.
fn result_area_height(app: ViewState<'_>) -> f32 {
    let limit = app.result_limit;
    limit as f32 * ROW_HEIGHT + (limit.saturating_sub(1)) as f32 * ROW_GAP
}

fn section_label(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let folder_term = folders::folder_term(app.query, &app.scope.trigger);
    let file_mode = folder_term.is_some();
    let query_empty = app.query.trim().is_empty();
    let indexing = app.indexing && app.apps.is_empty() && !file_mode;

    let (title, count) = if app.mode == Mode::Calculator {
        let count = if app.calc_error.is_some() {
            "ERROR"
        } else if app.calc.is_some() {
            "ENTER TO COPY"
        } else {
            "TYPE AN EXPRESSION"
        };

        ("Calculator", count.to_owned())
    } else if file_mode {
        let count = match folder_term {
            Some("") if app.rows.is_empty() => "TYPE TO SEARCH".to_owned(),
            Some("") => format!("{} RECENT", app.rows.len()),
            _ => format!("{} FOUND", app.rows.len()),
        };

        ("Files", count)
    } else if indexing {
        ("Indexing", "SCANNING…".to_owned())
    } else if query_empty {
        ("All apps", format!("{} APPS", app.apps.len()))
    } else {
        ("Results", format!("{} FOUND", app.rows.len()))
    };

    let mut details = row![Space::new().width(Length::Fill)].align_y(Alignment::Center);

    if app.warning.is_some() && app.mode != Mode::Calculator {
        details = details.push(
            text("PARTIAL INDEX")
                .size(9)
                .font(font)
                .color(colors.warning),
        );
        details = details.push(Space::new().width(10));
    }

    details = details.push(text(count).size(9).font(font).color(colors.dim));

    mouse_area(
        row![
            text(title)
                .size(13)
                .font(medium_font(font))
                .color(colors.muted),
            details
        ]
        .width(Length::Fill)
        .height(18)
        .align_y(Alignment::Center),
    )
    .on_press(Message::DragWindow)
    .into()
}

fn result_list(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let limit = app.result_limit;
    let height = result_area_height(app);

    let content: Element<'_, Message> = if app.rows.is_empty() {
        empty_state(app, colors, font)
    } else {
        let rows: Vec<Element<'_, Message>> = app
            .rows
            .iter()
            .take(limit)
            .enumerate()
            .filter_map(|(position, row)| match *row {
                ResultRow::App(index) => Some(result_row(app, index, position, colors, font)),
                ResultRow::File(index) => app
                    .files
                    .get(index)
                    .map(|file| file_row(app, file, position, colors, font)),
            })
            .collect();

        column(rows).spacing(ROW_GAP).into()
    };

    container(content)
        .width(Length::Fill)
        .height(height)
        .align_y(Alignment::Start)
        .into()
}

fn file_row<'a>(
    app: ViewState<'a>,
    file: &'a FileEntry,
    position: usize,
    colors: Colors,
    font: Font,
) -> Element<'a, Message> {
    let selected = position == app.selected;
    let parent = folders::parent_label(file.path());

    let content = row![
        if file.is_dir() {
            folder_icon(colors)
        } else {
            icon_tile(file.name(), colors, font)
        },
        row![
            text(file.name())
                .size(15)
                .font(semibold_font(app.app_name_font))
                .color(colors.text)
                .wrapping(Wrapping::None),
            text(parent)
                .size(11)
                .font(app.category_font)
                .color(colors.dim)
                .wrapping(Wrapping::None),
        ]
        .spacing(9)
        .align_y(Alignment::End)
        .width(Length::Fill),
        container(
            text(if file.is_dir() { "Folder" } else { "File" })
                .size(11)
                .font(font)
                .color(if selected { colors.muted } else { colors.dim })
        )
        .width(72)
        .align_x(Alignment::End),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .spacing(12);

    button(content)
        .on_press(Message::ActivateFile(file.path().to_path_buf()))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([0, 12])
        .style(move |theme, status| result_button_style(theme, status, selected))
        .into()
}

fn result_row(
    app: ViewState<'_>,
    app_index: usize,
    position: usize,
    colors: Colors,
    font: Font,
) -> Element<'_, Message> {
    let Some(entry) = app.apps.get(app_index) else {
        return Space::new().into();
    };

    let selected = position == app.selected;

    // `button` places its content at the top-left, so the row has to claim the
    // full height and center its items itself. Otherwise the selected
    // highlight extends well below the icon and label.
    let content = row![
        icon_element(entry, app.icons.get(entry.search_key()), colors, font),
        row![
            text(entry.name())
                .size(15)
                .font(semibold_font(app.app_name_font))
                .color(colors.text)
                .wrapping(Wrapping::None),
            text(inline_detail(entry))
                .size(11)
                .font(app.category_font)
                .color(colors.dim)
                .wrapping(Wrapping::None),
        ]
        .spacing(9)
        .align_y(Alignment::End)
        .width(Length::Fill),
        container(
            text(entry_kind(entry))
                .size(11)
                .font(font)
                .color(if selected { colors.muted } else { colors.dim })
        )
        .width(72)
        .align_x(Alignment::End),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .spacing(12);

    button(content)
        .on_press(Message::Activate(entry.search_key().to_owned()))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([0, 12])
        .style(move |theme, status| result_button_style(theme, status, selected))
        .into()
}

fn empty_state(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let folder_term = folders::folder_term(app.query, &app.scope.trigger);
    let (title, subtitle) = if let Some(term) = folder_term {
        if term.is_empty() {
            (
                format!("Type a file or folder name after “{}”", app.scope.trigger),
                "File search is separate from app search.".to_owned(),
            )
        } else {
            (
                format!("No files or folders for “{term}”"),
                "Try a different name, or press Esc to close.".to_owned(),
            )
        }
    } else if app.indexing {
        (
            "Indexing Start Menu…".to_owned(),
            "Apps will appear in a moment.".to_owned(),
        )
    } else if app.apps.is_empty() {
        (
            "No apps indexed".to_owned(),
            "Press F5 to scan the Start Menu again.".to_owned(),
        )
    } else {
        (
            format!("No matches for “{}”", app.query.trim()),
            "Try a different name, or press Esc to close.".to_owned(),
        )
    };

    container(
        column![
            text(title)
                .size(15)
                .font(medium_font(font))
                .color(colors.text),
            text(subtitle).size(11).font(font).color(colors.dim),
        ]
        .spacing(7)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .into()
}

fn footer(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let settings = button(text("Settings").size(10).font(font))
        .on_press(Message::OpenSettings)
        .padding([3, 7])
        .style(ghost_button_style);

    let quit = button(text("Quit").size(10).font(font))
        .on_press(Message::Quit)
        .padding([3, 7])
        .style(ghost_button_style);

    if let Some(error) = app.error {
        return row![
            status_dot(colors.danger),
            text(error).size(10).font(font).color(colors.danger),
            Space::new().width(Length::Fill),
            settings,
            Space::new().width(8),
            quit,
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .height(24)
        .into();
    }

    if let Some(warning) = app.warning {
        return row![
            status_dot(colors.warning),
            text(shorten(warning, 72))
                .size(10)
                .font(font)
                .color(colors.warning),
            Space::new().width(Length::Fill),
            settings,
            Space::new().width(8),
            quit,
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .height(24)
        .into();
    }

    let (color, label) = match app.hotkey {
        HotkeyStatus::Ready => (
            colors.success,
            std::borrow::Cow::Borrowed(app.hotkey_choice.label()),
        ),
        HotkeyStatus::Unavailable => (
            colors.danger,
            std::borrow::Cow::Owned(format!("{} unavailable", app.hotkey_choice.label())),
        ),
        HotkeyStatus::Pending => (colors.dim, std::borrow::Cow::Borrowed("Starting…")),
    };

    let primary_action = if app.mode == Mode::Calculator {
        if app.calc.is_some() {
            "Copy"
        } else {
            "Calculate"
        }
    } else {
        "Open"
    };
    let calc_action = if app.mode == Mode::Calculator {
        "Search"
    } else {
        "Calc"
    };

    row![
        status_dot(color),
        text(label).size(10).font(font).color(colors.muted),
        Space::new().width(Length::Fill),
        text(primary_action).size(10.5).font(font).color(colors.dim),
        keycap("↵", colors, font),
        Space::new().width(10),
        text("Hide").size(10.5).font(font).color(colors.dim),
        keycap("Esc", colors, font),
        Space::new().width(10),
        text(calc_action).size(10.5).font(font).color(colors.dim),
        keycap(app.calc_hotkey.key_label(), colors, font),
        Space::new().width(10),
        settings,
        Space::new().width(8),
        quit,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .height(24)
    .into()
}

fn keycap(label: &'static str, colors: Colors, font: Font) -> Element<'static, Message> {
    container(text(label).size(9).font(font).color(colors.muted))
        .height(20)
        .padding([2, 6])
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(keycap_style)
        .into()
}

/// Shortens a one-line status message so it cannot collide with the footer
/// buttons.
fn shorten(text: &str, max_chars: usize) -> String {
    let mut characters = text.chars();
    let shortened: String = characters.by_ref().take(max_chars).collect();

    if characters.next().is_some() {
        format!("{shortened}…")
    } else {
        shortened
    }
}

fn status_dot(color: Color) -> Element<'static, Message> {
    container(Space::new())
        .width(6)
        .height(6)
        .style(move |_theme| container::Style {
            background: Some(color.into()),
            border: border::rounded(3),
            ..container::Style::default()
        })
        .into()
}

/// The real application icon, falling back to the colored initial tile while
/// icons are still loading (or when the shell cannot provide one).
fn icon_element<'a>(
    entry: &'a AppEntry,
    icon: Option<&Handle>,
    colors: Colors,
    font: Font,
) -> Element<'a, Message> {
    match icon {
        Some(handle) => Image::new(handle.clone())
            .width(30)
            .height(30)
            .border_radius(7)
            .into(),
        None => icon_tile(entry.name(), colors, font),
    }
}

/// A folder result uses the Material Symbols folder glyph rather than an
/// initial tile.
fn folder_icon(colors: Colors) -> Element<'static, Message> {
    container(
        Image::new(folder_icon_handle(colors.accent))
            .width(22)
            .height(22),
    )
    .width(30)
    .height(30)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(folder_tile_style)
    .into()
}

fn folder_icon_handle(accent: Color) -> Handle {
    static CACHE: OnceLock<Mutex<HashMap<[u8; 4], Handle>>> = OnceLock::new();

    let accent = accent.into_rgba8();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if let Some(handle) = cache.get(&accent) {
        return handle.clone();
    }

    let mut pixels = FOLDER_ICON.to_vec();

    for pixel in pixels.chunks_mut(4) {
        if pixel[3] > 0 {
            pixel[0] = accent[0];
            pixel[1] = accent[1];
            pixel[2] = accent[2];
        }
    }

    let handle = Handle::from_rgba(FOLDER_ICON_SIZE, FOLDER_ICON_SIZE, pixels);
    cache.insert(accent, handle.clone());
    handle
}

fn icon_tile(name: &str, colors: Colors, font: Font) -> Element<'_, Message> {
    let color = icon_color(name);
    let initial = initial(name);

    container(
        text(initial)
            .size(12.5)
            .font(bold_font(font))
            .color(Color::WHITE),
    )
    .width(30)
    .height(30)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_theme| container::Style {
        background: Some(color.into()),
        border: border::rounded(7).width(1).color(colors.hairline),
        ..container::Style::default()
    })
    .into()
}

fn icon_color(name: &str) -> Color {
    let mut hash = 2_166_136_261_u32;

    for byte in name.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(16_777_619);
    }

    ICON_COLORS[(hash as usize) % ICON_COLORS.len()]
}

fn initial(name: &str) -> String {
    name.chars()
        .find(|character| character.is_alphanumeric())
        .map_or_else(
            || "?".to_owned(),
            |character| character.to_uppercase().to_string(),
        )
}

fn inline_detail(entry: &AppEntry) -> &str {
    let detail = entry.detail();

    detail.strip_prefix("Start Menu · ").unwrap_or(detail)
}

fn entry_kind(entry: &AppEntry) -> &'static str {
    match entry.target() {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}
