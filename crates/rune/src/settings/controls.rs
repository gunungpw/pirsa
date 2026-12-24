//! Shared Settings controls: buttons, rows, cards, and toggles.

use rune::{El, col, el, row, text};

use super::super::palette::Palette;
use super::super::{State, small};

pub(super) fn section_title(title: &str, palette: Palette) -> El {
    text(title.to_uppercase())
        .font(small(12.0))
        .color(palette.muted)
}

pub(super) fn divider(palette: Palette) -> El {
    el().w_full().h(1.0).fill(palette.border)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonKind {
    Default,
    Primary,
    Secondary,
}

/// 32px-tall centered label; Primary is accent-on-background, the rest
/// secondary surface with border.
pub(super) fn settings_button(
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

pub(super) fn setting_row(palette: Palette, title: &str, description: &str, control: El) -> El {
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

pub(super) fn card(palette: Palette) -> El {
    el().w_full()
        .radius(palette.radius_lg)
        .fill(palette.background)
        .border(1.0, palette.border)
}

/// Compact 30x16 switch used by Settings rows and section headers.
pub(super) fn toggle_switch(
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
