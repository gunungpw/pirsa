//! The launcher window: search field, calculation card, and ranked rows.

use iced::border;
use iced::widget::image::Handle;
use iced::widget::text::Wrapping;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use iced::widget::{
    Image, Space, button, column, container, mouse_area, rich_text, row, span, stack, text,
    text_input,
};
use iced::{Alignment, Color, Element, Font, Length};

use pirsa_calc::CalcSpanKind;
use pirsa_core::folders;
use pirsa_core::{AppEntry, FileEntry, LaunchTarget, ResultRow};

use super::style::*;
use super::*;

/// Material Symbols glyphs, pre-rendered as straight RGBA with alpha coverage.
/// They are tinted with the active accent at runtime.
const SYMBOL_SIZE: u32 = 24;
const FOLDER_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--folder.rgba");
const DOCUMENTS_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--documents.rgba");
const IMAGES_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--images.rgba");
const AUDIO_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--audio_file.rgba");
const MOVIE_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--movie.rgba");
const CODE_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--code_blocks.rgba");
const FONT_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--font_download.rgba");
const ARCHIVE_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--folder_zip.rgba");
const TERMINAL_ICON: &[u8] = include_bytes!("../../../assets/material-symbols--terminal.rgba");

type SymbolCache = HashMap<(&'static [u8], [u8; 4]), Handle>;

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

/// Height of the live result card. The history list fills the rest of the
/// calculator body below it.
const CALC_RESULT_HEIGHT: f32 = 124.0;
const CALC_HISTORY_ROW_HEIGHT: f32 = 38.0;
const CALC_HISTORY_LIMIT: usize = 5;

fn calculator_panel(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let mut content = column![calculator_result(app, colors, font)]
        .spacing(10)
        .width(Length::Fill);

    if !app.calc_history.is_empty() {
        content = content.push(calculator_history(app, colors, font));
    }

    container(content)
        .width(Length::Fill)
        .height(result_area_height(app))
        .align_y(Alignment::Start)
        .into()
}

/// The prominent live result at the top of calculator mode.
///
/// The card is split in half: the expression on the left, an arrow in the
/// middle, and the result on the right, with a hairline divider behind the
/// arrow. Before anything is typed both halves show a dot placeholder.
fn calculator_result(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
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
        .height(CALC_RESULT_HEIGHT)
        .padding([14, 12])
        .align_y(Alignment::Center)
        .style(calculator_panel_style)
        .into();
    }

    let active = app.calc.is_some();
    let (expression, result) = if let Some(calc) = app.calc {
        (
            calc_expression_value(calc, colors, font),
            calc_value_text(calc.primary.as_str(), colors.text, font),
        )
    } else {
        (
            calc_value_text("...", colors.dim, font),
            calc_value_text("...", colors.dim, font),
        )
    };

    let sides = row![
        calc_side("Expression", expression, colors, font),
        container(
            text("→")
                .size(20)
                .font(medium_font(font))
                .color(colors.text),
        )
        .padding([0, 20]),
        calc_side("Result", result, colors, font),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .padding([24, 20]);

    let divider = container(container(Space::new()).width(1).height(Length::Fill).style(
        move |_| container::Style {
            background: Some(colors.row_border.into()),
            ..container::Style::default()
        },
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center);

    let card = stack(vec![divider.into(), sides.into()])
        .width(Length::Fill)
        .height(Length::Fill);

    let card = container(card)
        .width(Length::Fill)
        .height(CALC_RESULT_HEIGHT)
        .style(calc_box_style);

    if active {
        mouse_area(card).on_press(Message::CopyCalc).into()
    } else {
        card.into()
    }
}

/// One side of the result card: a centered value with a small tag below it.
fn calc_side<'a>(
    label: &'static str,
    value: Element<'a, Message>,
    colors: Colors,
    font: Font,
) -> Element<'a, Message> {
    column![
        value,
        container(text(label).size(11).font(font).color(colors.muted))
            .padding([4, 8])
            .style(calc_tag_style),
    ]
    .spacing(12)
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

/// The pretty-printed expression, colored like the Numbat terminal.
fn calc_expression_value<'a>(
    calc: &'a CalcResult,
    colors: Colors,
    font: Font,
) -> Element<'a, Message> {
    if calc.expression_spans.is_empty() {
        return calc_value_text(calc.expression.as_str(), colors.text, font);
    }

    let spans: Vec<text::Span<'a, (), Font>> = calc
        .expression_spans
        .iter()
        .map(|piece| span(piece.text.as_str()).color(calc_span_color(piece.kind, colors)))
        .collect();

    rich_text(spans)
        .size(24)
        .font(medium_font(font))
        .center()
        .wrapping(Wrapping::Word)
        .width(Length::Fill)
        .into()
}

fn calc_value_text(value: &str, color: Color, font: Font) -> Element<'_, Message> {
    text(value)
        .size(24)
        .font(medium_font(font))
        .color(color)
        .center()
        .wrapping(Wrapping::Word)
        .width(Length::Fill)
        .into()
}

fn calc_span_color(kind: CalcSpanKind, colors: Colors) -> Color {
    match kind {
        CalcSpanKind::Value => colors.warning,
        CalcSpanKind::Unit | CalcSpanKind::Identifier | CalcSpanKind::Keyword => colors.accent,
        CalcSpanKind::Operator | CalcSpanKind::Text => colors.text,
    }
}

/// Previous calculations, newest first. Each row shows the expression and the
/// result it produced; clicking a row copies that result.
fn calculator_history(app: ViewState<'_>, colors: Colors, font: Font) -> Element<'_, Message> {
    let rows: Vec<Element<'_, Message>> = app
        .calc_history
        .iter()
        .take(CALC_HISTORY_LIMIT)
        .enumerate()
        .map(|(index, entry)| calc_history_row(index, entry, colors, font))
        .collect();
    let shown = app.calc_history.len().min(CALC_HISTORY_LIMIT);

    column![
        row![
            text("History")
                .size(13)
                .font(medium_font(font))
                .color(colors.muted),
            Space::new().width(Length::Fill),
            text(format!("{shown} RECENT"))
                .size(9)
                .font(font)
                .color(colors.dim),
        ]
        .height(18)
        .align_y(Alignment::Center),
        column(rows).spacing(ROW_GAP),
    ]
    .spacing(6)
    .width(Length::Fill)
    .into()
}

fn calc_history_row(
    index: usize,
    entry: &CalcResult,
    colors: Colors,
    font: Font,
) -> Element<'_, Message> {
    button(
        row![
            text(entry.expression.as_str())
                .size(14)
                .font(font)
                .color(colors.text)
                .wrapping(Wrapping::None)
                .width(Length::Fill),
            text(entry.primary.as_str())
                .size(14)
                .font(Font::MONOSPACE)
                .color(colors.muted)
                .wrapping(Wrapping::None),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .on_press(Message::CopyCalcHistory(index))
    .width(Length::Fill)
    .height(CALC_HISTORY_ROW_HEIGHT)
    .padding([0, 12])
    .style(|theme, status| result_button_style(theme, status, false))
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

    let content = row![
        if file.is_dir() {
            symbol_icon(FOLDER_ICON, colors)
        } else {
            file_icon(file.name(), colors)
        },
        text(file.name())
            .size(13)
            .font(semibold_font(app.app_name_font))
            .color(colors.text)
            .wrapping(Wrapping::None)
            .width(Length::Fill),
        container(
            text(if file.is_dir() { "Folder" } else { "File" })
                .size(10)
                .font(font)
                .color(if selected { colors.muted } else { colors.dim })
        )
        .width(72)
        .align_x(Alignment::End),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .spacing(10);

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
        text(entry.name())
            .size(13)
            .font(semibold_font(app.app_name_font))
            .color(colors.text)
            .wrapping(Wrapping::None)
            .width(Length::Fill),
        container(
            text(entry_kind(entry))
                .size(10)
                .font(font)
                .color(if selected { colors.muted } else { colors.dim })
        )
        .width(72)
        .align_x(Alignment::End),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center)
    .spacing(10);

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

    let hotkey_color = match app.hotkey {
        HotkeyStatus::Ready => colors.success,
        HotkeyStatus::Unavailable => colors.danger,
        HotkeyStatus::Pending => colors.dim,
    };

    let primary_action = if app.mode == Mode::Calculator {
        if app.calc.is_some() {
            "Copy Answer"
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
        status_dot(hotkey_color),
        Space::new().width(Length::Fill),
        text(primary_action).size(10.5).font(font).color(colors.dim),
        Space::new().width(14),
        text("Hide").size(10.5).font(font).color(colors.dim),
        Space::new().width(14),
        text(calc_action).size(10.5).font(font).color(colors.dim),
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

/// A file result uses a Material Symbols glyph chosen from its extension.
fn file_icon(name: &str, colors: Colors) -> Element<'static, Message> {
    symbol_icon(symbol_for_file(name), colors)
}

fn symbol_for_file(name: &str) -> &'static [u8] {
    let extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" => IMAGES_ICON,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" => AUDIO_ICON,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" => MOVIE_ICON,
        "ttf" | "otf" | "woff" | "woff2" => FONT_ICON,
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" => ARCHIVE_ICON,
        "exe" | "msi" | "bat" | "cmd" | "ps1" => TERMINAL_ICON,
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "java" | "go"
        | "rb" | "php" | "json" | "toml" | "yaml" | "yml" | "html" | "css" | "sql" | "sh" => {
            CODE_ICON
        }
        _ => DOCUMENTS_ICON,
    }
}

/// A glyph inside the shared tinted tile used by file and folder rows.
fn symbol_icon(glyph: &'static [u8], colors: Colors) -> Element<'static, Message> {
    container(
        Image::new(symbol_handle(glyph, colors.accent))
            .width(18)
            .height(18),
    )
    .width(24)
    .height(24)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(folder_tile_style)
    .into()
}

fn symbol_handle(glyph: &'static [u8], accent: Color) -> Handle {
    static CACHE: OnceLock<Mutex<SymbolCache>> = OnceLock::new();

    let accent = accent.into_rgba8();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if let Some(handle) = cache.get(&(glyph, accent)) {
        return handle.clone();
    }

    let mut pixels = glyph.to_vec();

    for pixel in pixels.chunks_mut(4) {
        if pixel[3] > 0 {
            pixel[0] = accent[0];
            pixel[1] = accent[1];
            pixel[2] = accent[2];
        }
    }

    let handle = Handle::from_rgba(SYMBOL_SIZE, SYMBOL_SIZE, pixels);
    cache.insert((glyph, accent), handle.clone());
    handle
}

fn entry_kind(entry: &AppEntry) -> &'static str {
    match entry.target() {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}

#[cfg(test)]
mod symbol_tests {
    use super::*;

    #[test]
    fn file_symbols_follow_the_extension() {
        assert_eq!(symbol_for_file("photo.PNG"), IMAGES_ICON);
        assert_eq!(symbol_for_file("song.mp3"), AUDIO_ICON);
        assert_eq!(symbol_for_file("clip.mp4"), MOVIE_ICON);
        assert_eq!(symbol_for_file("main.rs"), CODE_ICON);
        assert_eq!(symbol_for_file("font.ttf"), FONT_ICON);
        assert_eq!(symbol_for_file("bundle.zip"), ARCHIVE_ICON);
        assert_eq!(symbol_for_file("setup.exe"), TERMINAL_ICON);
        assert_eq!(symbol_for_file("notes.txt"), DOCUMENTS_ICON);
        assert_eq!(symbol_for_file("README"), DOCUMENTS_ICON);
    }
}
