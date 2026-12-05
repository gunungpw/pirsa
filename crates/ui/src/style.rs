//! Widget styles, all derived from the active iced theme.

use iced::widget::{button, container, pick_list, text_input};
use iced::{Background, Border, Color, Theme, border};

use super::*;

pub(super) fn field_input_style(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let colors = Colors::from_theme(theme);

    text_input::Style {
        background: Background::Color(colors.surface),
        border: border::rounded(8).width(1).color(colors.hairline),
        icon: colors.muted,
        placeholder: colors.dim,
        value: colors.text,
        selection: colors.accent_soft,
    }
}

pub(super) fn settings_nav_style(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    use button::Status;

    let colors = Colors::from_theme(theme);

    let background = if selected {
        colors.accent_soft
    } else {
        match status {
            Status::Hovered => colors.hovered,
            Status::Pressed => colors.pressed,
            _ => Color::TRANSPARENT,
        }
    };

    button::Style {
        background: Some(Background::Color(background)),
        text_color: if selected {
            colors.accent
        } else {
            colors.muted
        },
        border: border::rounded(7),
        shadow: iced::Shadow::default(),
        snap: true,
    }
}

pub(super) fn root_style(theme: &Theme) -> container::Style {
    window_style(theme)
}

pub(super) fn settings_root_style(theme: &Theme) -> container::Style {
    window_style(theme)
}

fn window_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.background)),
        text_color: Some(colors.text),
        border: border::rounded(10).width(1).color(colors.hairline),
        ..container::Style::default()
    }
}

pub(super) fn calculator_panel_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.surface)),
        text_color: Some(colors.text),
        border: border::rounded(8).width(1).color(colors.hairline),
        ..container::Style::default()
    }
}

pub(super) fn settings_card_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.surface)),
        text_color: Some(colors.text),
        border: border::rounded(10).width(1).color(colors.hairline),
        ..container::Style::default()
    }
}

pub(super) fn preview_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.surface)),
        border: border::rounded(10).width(1).color(colors.hairline),
        ..container::Style::default()
    }
}

/// Elevated panel behind the calculator's expression/result split.
pub(super) fn calc_box_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.pressed)),
        text_color: Some(colors.text),
        border: border::rounded(8),
        ..container::Style::default()
    }
}

/// Small pill under a calculator value, such as `Expression` or `Result`.
pub(super) fn calc_tag_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.selected)),
        text_color: Some(colors.muted),
        border: border::rounded(4),
        ..container::Style::default()
    }
}

pub(super) fn folder_tile_style(theme: &Theme) -> container::Style {
    let colors = Colors::from_theme(theme);

    container::Style {
        background: Some(Background::Color(colors.accent_soft)),
        border: border::rounded(7).width(1).color(colors.hairline),
        ..container::Style::default()
    }
}

pub(super) fn search_input_style(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let colors = Colors::from_theme(theme);

    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: colors.muted,
        placeholder: colors.dim,
        value: colors.text,
        selection: colors.accent_soft,
    }
}

pub(super) fn pick_list_style(theme: &Theme, _status: pick_list::Status) -> pick_list::Style {
    let colors = Colors::from_theme(theme);

    pick_list::Style {
        text_color: colors.text,
        placeholder_color: colors.dim,
        handle_color: colors.muted,
        background: Background::Color(colors.surface),
        border: border::rounded(8).width(1).color(colors.hairline),
    }
}

pub(super) fn result_button_style(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    use button::Status;

    let colors = Colors::from_theme(theme);

    let background = if selected {
        match status {
            Status::Hovered | Status::Pressed => colors.pressed,
            _ => colors.selected,
        }
    } else {
        match status {
            Status::Hovered => colors.hovered,
            Status::Pressed => colors.pressed,
            _ => Color::TRANSPARENT,
        }
    };

    button::Style {
        background: Some(Background::Color(background)),
        text_color: colors.text,
        border: border::rounded(8)
            .width(if selected { 1.0 } else { 0.0 })
            .color(if selected {
                colors.row_border
            } else {
                Color::TRANSPARENT
            }),
        shadow: iced::Shadow::default(),
        snap: true,
    }
}

pub(super) fn ghost_button_style(theme: &Theme, status: button::Status) -> button::Style {
    let colors = Colors::from_theme(theme);

    button::Style {
        background: match status {
            button::Status::Hovered | button::Status::Pressed => {
                Some(Background::Color(colors.hovered))
            }
            _ => None,
        },
        text_color: colors.muted,
        border: border::rounded(5),
        shadow: iced::Shadow::default(),
        snap: true,
    }
}

pub(super) fn primary_button_style(theme: &Theme, status: button::Status) -> button::Style {
    let colors = Colors::from_theme(theme);
    let background = match status {
        button::Status::Hovered => blend(colors.accent, colors.on_accent, 0.12),
        button::Status::Pressed => blend(colors.accent, colors.on_accent, 0.22),
        _ => colors.accent,
    };

    button::Style {
        background: Some(Background::Color(background)),
        text_color: colors.on_accent,
        border: border::rounded(8),
        shadow: iced::Shadow::default(),
        snap: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_and_settings_use_the_same_solid_window_style() {
        let theme = Theme::Dark;
        let launcher = root_style(&theme);
        let settings = settings_root_style(&theme);

        assert!(matches!(launcher.background, Some(Background::Color(_))));
        assert_eq!(launcher.background, settings.background);
        assert_eq!(launcher.border.radius, settings.border.radius);
        assert!(matches!(
            calculator_panel_style(&theme).background,
            Some(Background::Color(_))
        ));
        assert!(matches!(
            calc_box_style(&theme).background,
            Some(Background::Color(_))
        ));
        assert!(matches!(
            calc_tag_style(&theme).background,
            Some(Background::Color(_))
        ));
    }
}
