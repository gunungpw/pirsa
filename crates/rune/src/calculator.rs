//! Calculator mode UI: expression/result band and history rows.

use pirsa::app::{AppAction, Message};
use rune::{Align, Color, El, TextStyle, col, el, row, text};

use super::icons;
use super::palette::Palette;
use super::{CALC_ROW_H, SEARCH_WINDOW, State, hover_press, small};

/// How an expression is shown: the division operator as ÷ instead
/// of /, except inside a compound unit (`km/h`) where the slash is
/// part of the unit name.
pub(crate) fn display_expression(expression: &str) -> String {
    let chars: Vec<char> = expression.chars().collect();
    let mut displayed = String::with_capacity(expression.len());
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '/' && !is_unit_slash(&chars, index) {
            displayed.push('÷');
        } else {
            displayed.push(*ch);
        }
    }
    displayed
}

fn is_unit_slash(chars: &[char], index: usize) -> bool {
    if !chars.get(index + 1).is_some_and(|ch| ch.is_alphabetic()) {
        return false;
    }
    let mut end = index;
    while end > 0 && (chars[end - 1].is_ascii_digit() || chars[end - 1] == '^') {
        end -= 1;
    }
    end > 0 && chars[end - 1].is_alphanumeric()
}

/// Circular badge carrying the SVG arrow, centered on the band's
/// divider line.
fn calculator_arrow_badge_impl(palette: Palette) -> El {
    el().w(34.0)
        .h(34.0)
        .radius(palette.radius_full)
        .fill(palette.background)
        .border(1.0, palette.border)
        .items_center()
        .justify_center()
        .child(icons::icon(&icons::set().arrow, palette.accent, 18.0))
}

/// Calculator result band: Expression/Result labels on one line,
/// values below (expression left, result right, arrow between).
/// Selecting a history entry previews it here instead of the live
/// result.
pub(crate) fn calculator_band(s: &State, palette: Palette) -> El {
    let calculator = s.launcher.calculator();
    let displayed = calculator
        .history_selected()
        .and_then(|index| calculator.history().get(index))
        .or_else(|| calculator.result());

    let (expression, result, expression_color, result_color) = match displayed {
        Some(calc) => (
            display_expression(&calc.expression),
            calc.primary.clone(),
            palette.foreground.alpha(0.75),
            palette.foreground,
        ),
        None => (
            "...".to_owned(),
            "...".to_owned(),
            palette.muted,
            palette.muted,
        ),
    };

    let label = |word: &str, color: Color| {
        text(word.to_owned())
            .font(TextStyle::new(11.0, 600.0).tracking(0.88))
            .color(color)
    };

    row()
        .key("calc-band")
        .w_full()
        .gradient(palette.secondary.alpha(0.45), palette.secondary.alpha(0.25))
        .border_sides([0.0, 0.0, 1.0, 0.0], palette.border)
        .hover_border(palette.accent.alpha(0.6))
        .press_border(palette.accent)
        .on_press(|s: &mut State| s.apply(Message::Ui(AppAction::CopyCalc)))
        .child(
            // Center hairline behind the arrow badge, inset 14px from
            // the band edges (calculator window width is fixed).
            el().key("calc-center-divider")
                .pin(
                    Some(SEARCH_WINDOW.0 / 2.0 - 0.5),
                    Some(14.0),
                    None,
                    Some(14.0),
                )
                .w(1.0)
                .fill(palette.border),
        )
        .child(
            col()
                .grow(1.0)
                .px(20.0)
                .py(20.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .child(label("EXPRESSION", palette.muted))
                        .child(el().grow(1.0))
                        .child(label("RESULT", palette.accent)),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(16.0)
                        .child(
                            el().grow(1.0).child(
                                text(expression)
                                    .font(TextStyle::new(24.0, 600.0))
                                    .color(expression_color)
                                    .truncate(),
                            ),
                        )
                        // Spacer under the overlay badge below.
                        .child(el().w(34.0))
                        .child(
                            el().grow(1.0).justify_end().child(
                                text(result)
                                    .font(TextStyle::new(24.0, 600.0))
                                    .color(result_color)
                                    .align(Align::End)
                                    .truncate(),
                            ),
                        ),
                ),
        )
        .child(
            // Arrow badge centered on the divider: the wrapper is pinned
            // inset 14px top/bottom like the divider, so centering the
            // badge inside it puts its center on the band's midpoint.
            el().key("calc-arrow-badge")
                .pin(
                    Some(SEARCH_WINDOW.0 / 2.0 - 17.0),
                    Some(14.0),
                    None,
                    Some(14.0),
                )
                .w(34.0)
                .items_center()
                .justify_center()
                .child(calculator_arrow_badge_impl(palette)),
        )
}

pub(crate) fn calculator_history_row(
    palette: Palette,
    index: usize,
    selected: bool,
    expression: &str,
    primary: &str,
) -> El {
    let mut base = el()
        .key(format!("history-{index}"))
        .label(display_expression(expression))
        .w_full()
        .h(CALC_ROW_H)
        .px(16.0)
        .items_center()
        .gap(12.0)
        .on_press(move |s: &mut State| {
            s.apply(Message::Ui(AppAction::CopyCalcHistory(index)));
        });
    if selected {
        base = base
            .fill(palette.border)
            .linear_gradient(
                std::f32::consts::FRAC_PI_2,
                [
                    (0.0, palette.accent.alpha(0.16)),
                    (0.08, palette.accent.alpha(0.0)),
                ],
            )
            .border_sides([0.0, 0.0, 0.0, 3.0], palette.accent);
        base = hover_press(base, palette.border, palette);
    } else if index % 2 == 1 {
        let rest = palette.secondary.alpha(0.35);
        base = hover_press(base.fill(rest), rest, palette);
    } else {
        base = hover_press(base, Color::TRANSPARENT, palette);
    }
    base.child(
        text(display_expression(expression))
            .font(small(18.0))
            .color(palette.foreground)
            .grow(1.0)
            .truncate(),
    )
    .child(
        text(primary.to_owned())
            .font(TextStyle::new(14.0, 600.0))
            .color(palette.accent),
    )
}
