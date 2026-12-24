//! Result-row builders shared by every mode list: the common shell
//! plus one builder per row kind (app, file, Unicode, clipboard).

use std::path::Path;
use std::sync::OnceLock;

use pirsa::app::{AppAction, Message, UnicodeSymbol};
use pirsa_core::model::{AppEntry, LaunchTarget};
use pirsa_store::EntryMeta;
use rune::{Align, Color, El, Family, TextStyle, el, text};

use super::palette::Palette;
use super::{ROW_H, State, hover_press, small};

/// Row shell shared by every result list: 32px row with striped odd
/// rows and the selected accent-bar highlight.
pub(crate) fn result_row(
    palette: Palette,
    position: usize,
    selected: bool,
    key: String,
    label: String,
    on_press: impl Fn(&mut State) + 'static,
    build: impl FnOnce(El) -> El,
) -> El {
    let mut base = el()
        .key(key)
        .label(label)
        .w_full()
        .h(ROW_H)
        .px(16.0)
        .items_center()
        .on_press(on_press);
    if selected {
        base = base
            .fill(palette.border)
            .border_sides([0.0, 0.0, 0.0, 3.0], palette.accent);
        base = hover_press(base, palette.border, palette);
    } else if position % 2 == 1 {
        let rest = palette.secondary.alpha(0.35);
        base = hover_press(base.fill(rest), rest, palette);
    } else {
        base = hover_press(base, Color::TRANSPARENT, palette);
    }
    build(base)
}

pub(crate) fn app_row(s: &State, palette: Palette, position: usize, app: &AppEntry) -> El {
    let selected = position == s.launcher.selected();
    let name_style = TextStyle::new(14.0, 400.0)
        .family(Family::Named(s.launcher.settings().app_name_font.name()));
    let action_key = app.search_key().to_owned();
    result_row(
        palette,
        position,
        selected,
        format!("app-{}", app.search_key()),
        app.name().to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::Activate(action_key.clone())));
        },
        |row| {
            row.child(
                text(app.name().to_owned())
                    .font(name_style)
                    .color(palette.foreground)
                    .grow(1.0)
                    .truncate(),
            )
            .child(
                text(entry_kind(app.target()))
                    .font(small(12.0))
                    .color(palette.muted),
            )
        },
    )
}

pub(crate) fn entry_kind(target: &LaunchTarget) -> &'static str {
    match target {
        LaunchTarget::Shortcut(_) => "Application",
        LaunchTarget::Executable(_) => "Desktop app",
        LaunchTarget::Shell(_) => "Windows app",
    }
}

pub(crate) fn file_row(
    palette: Palette,
    position: usize,
    selected: bool,
    file: &EntryMeta,
    font_size: f32,
) -> El {
    let path = file_parent_label(file.path());
    let extension = file_extension_label(file);
    let size = if file.is_dir {
        "—".to_owned()
    } else {
        format_file_size(file.size)
    };
    let modified = pirsa_platform::local_date(file.mtime);
    let action_path = file.path().to_path_buf();
    let secondary_size = (font_size - 2.0).max(9.0);
    result_row(
        palette,
        position,
        selected,
        format!("file-{}", file.path_key()),
        file.name.clone(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::ActivateFile(action_path.clone())));
        },
        |row| {
            row.gap(12.0)
                .child(file_ext_badge(&extension, file.is_dir, selected, palette))
                .child(
                    text(file.name.clone())
                        .font(small(font_size))
                        .color(palette.foreground)
                        .w(420.0)
                        .truncate(),
                )
                .child(
                    text(path)
                        .font(small(secondary_size))
                        .color(palette.muted)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(size)
                        .font(small(11.5))
                        .color(palette.muted)
                        .w(74.0)
                        .align(Align::End),
                )
                .child(
                    text(modified)
                        .font(small(11.5))
                        .color(palette.muted)
                        .w(96.0)
                        .align(Align::End),
                )
        },
    )
}

/// Uppercase extension shown in the row's right-aligned badge; folders
/// get `DIR`, and extensions longer than five letters fall back to
/// `FILE` like extensionless files.
pub(crate) fn file_extension_label(file: &EntryMeta) -> String {
    if file.is_dir {
        return "DIR".to_owned();
    }
    match file.extension().filter(|extension| !extension.is_empty()) {
        Some(extension) if extension.chars().count() <= 5 => extension.to_ascii_uppercase(),
        Some(_) | None => "FILE".to_owned(),
    }
}

pub(crate) fn file_ext_badge(label: &str, is_dir: bool, selected: bool, palette: Palette) -> El {
    let (fg, bg, border) = if is_dir {
        (palette.muted, palette.secondary, palette.border)
    } else if selected {
        (
            palette.foreground,
            palette.accent.alpha(0.20),
            palette.accent.alpha(0.55),
        )
    } else {
        (
            palette.accent.mix(palette.foreground, 0.25),
            palette.accent.alpha(0.12),
            palette.accent.alpha(0.36),
        )
    };
    el().w(46.0).justify_end().child(
        el().px(6.0)
            .py(1.0)
            .radius(palette.radius_sm)
            .fill(bg)
            .border(1.0, border)
            .child(
                text(label.to_owned())
                    .font(TextStyle::new(11.0, 700.0).tracking(0.5))
                    .color(fg),
            ),
    )
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Short relative age for a clipboard entry, like "just now" or "5m ago".
pub(crate) fn clipboard_time_label(copied_at: i64) -> String {
    let elapsed = (pirsa_config::util::now_secs() - copied_at).max(0);
    match elapsed {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", elapsed / 60),
        3600..86_400 => format!("{}h ago", elapsed / 3600),
        _ => format!("{}d ago", elapsed / 86_400),
    }
}

/// Display name for a Unicode symbol: sentence-case the official
/// uppercase Unicode name.
pub(crate) fn sentence_case_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub(crate) fn unicode_row(
    palette: Palette,
    position: usize,
    selected: bool,
    entry_index: usize,
    symbol: UnicodeSymbol,
) -> El {
    result_row(
        palette,
        position,
        selected,
        format!("unicode-{:04X}", symbol.codepoint),
        symbol.name.to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyUnicode(entry_index)));
        },
        |row| {
            row.gap(12.0)
                .child(
                    el().w(32.0).justify_center().child(
                        text(symbol.symbol.to_string())
                            .font(TextStyle::new(18.0, 600.0))
                            .color(palette.foreground),
                    ),
                )
                .child(
                    text(sentence_case_name(symbol.name))
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(symbol.code_label())
                        .font(small(12.0))
                        .color(palette.muted),
                )
        },
    )
}

pub(crate) fn clipboard_row(
    palette: Palette,
    position: usize,
    selected: bool,
    entry_index: usize,
    preview: &str,
    copied_at: i64,
) -> El {
    result_row(
        palette,
        position,
        selected,
        format!("clip-{entry_index}"),
        preview.to_owned(),
        move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyClipboardEntry(entry_index)));
        },
        |row| {
            row.gap(12.0)
                .child(
                    text(preview.to_owned())
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(clipboard_time_label(copied_at))
                        .font(small(12.0))
                        .color(palette.muted),
                )
        },
    )
}

/// Shows the parent directory with the home directory shortened to `~`.
pub(crate) fn file_parent_label(path: &Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let parent = parent.display().to_string();

    if let Some(home) = cached_home_dir()
        && let Some(rest) = parent.get(home.len()..).filter(|_| {
            parent
                .get(..home.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(home))
        })
    {
        let rest = rest.trim_start_matches(['\\', '/']);
        return if rest.is_empty() {
            "~".to_owned()
        } else {
            format!("~\\{rest}")
        };
    }

    parent
}

pub(crate) fn cached_home_dir() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();
    HOME.get_or_init(|| {
        pirsa_config::util::home_dir().map(|path| path.to_string_lossy().into_owned())
    })
    .as_deref()
}
