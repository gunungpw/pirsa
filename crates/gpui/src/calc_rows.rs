//! Calculator result band and history rendering, split from rows.rs.

use super::rows::{selected_row, striped_row};
use super::*;

/// How an expression is shown: the division operator as ÷ instead of /,
/// except inside a compound unit (`km/h`, `g/cm^3`), where the slash is
/// part of the unit name and stays. Display-only — the stored expression
/// and the editable input keep the `/` the user typed.
pub(super) fn display_expression(expression: &str) -> String {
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

/// Whether the `/` at `index` joins two parts of a compound unit rather
/// than dividing: a letter follows it directly, and a unit name precedes
/// it directly (allowing an exponent tail like the `^3` in `cm^3`).
/// Spaced slashes and slashes next to numbers or brackets are operators.
fn is_unit_slash(chars: &[char], index: usize) -> bool {
    if !chars.get(index + 1).is_some_and(|ch| ch.is_alphabetic()) {
        return false;
    }

    // Skip an exponent tail (`cm^3`, `cm3`) back to the unit name itself.
    let mut end = index;
    while end > 0 && (chars[end - 1].is_ascii_digit() || chars[end - 1] == '^') {
        end -= 1;
    }

    end > 0 && chars[end - 1].is_alphanumeric()
}

/// A small uppercase label for one half of the calculator result band.
/// Both labels share one horizontal line above the values.
fn calc_label(tag: &'static str, color: Hsla) -> AnyElement {
    div()
        .id(format!("calc-tag-{tag}"))
        .test_support()
        .aria_label(tag)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(tag.to_uppercase())
        .into_any_element()
}

impl LauncherView {
    /// Calculator result band, edge to edge with no inner box, on a
    /// secondary surface that fades from 45% at the top to 25% at the
    /// bottom. The Expression (muted) and Result (accent) labels share
    /// one horizontal line; below them the expression aligns left and
    /// the result aligns right at the same font size, with a circled
    /// arrow centered on a vertical hairline between them (inset from
    /// the band edges). When a history entry is selected with Up/Down,
    /// the band previews that entry instead of the live result.
    // One cohesive band layout (labels, values, divider); splitting
    // would scatter the shared alignment state across helpers.
    #[allow(clippy::too_many_lines)]
    pub(super) fn calculator_card(
        &self,
        _window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = Self::palette(cx);
        let launcher = self.launcher();
        let displayed = launcher
            .calculator()
            .history_selected()
            .and_then(|index| launcher.calculator().history().get(index))
            .or(launcher.calculator().result());
        let card_id = if displayed.is_some() {
            "calc-result"
        } else {
            "calc-placeholder"
        };

        let (expression_text, expression_color, result_text, result_color) =
            if let Some(calc) = displayed {
                (
                    display_expression(&calc.expression),
                    palette.foreground.opacity(0.75),
                    calc.primary.clone(),
                    palette.foreground,
                )
            } else {
                (
                    "...".to_owned(),
                    palette.muted,
                    "...".to_owned(),
                    palette.muted,
                )
            };

        let expression = div()
            .min_w_0()
            .truncate()
            .text_2xl()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(expression_color)
            .child(expression_text)
            .into_any_element();
        let result = div()
            .min_w_0()
            .truncate()
            .text_2xl()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(result_color)
            .child(result_text)
            .into_any_element();

        let mut card = div()
            .id(card_id)
            .test_support()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .py_5()
            .px_5()
            .bg(linear_gradient(
                180.,
                linear_color_stop(palette.secondary.opacity(0.45), 0.),
                linear_color_stop(palette.secondary.opacity(0.25), 1.),
            ))
            .border_b_1()
            .border_color(palette.border)
            // Vertical hairline at the band's horizontal center, inset
            // from the band's top and bottom edges; the circled arrow
            // below sits on it.
            .child(
                div()
                    .id("calc-center-divider")
                    .test_support()
                    .absolute()
                    .top(px(14.))
                    .bottom(px(14.))
                    .left(relative(0.5))
                    .ml(px(-0.5))
                    .w(px(1.))
                    .bg(palette.border),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .w_full()
                    .child(calc_label("Expression", palette.muted))
                    .child(calc_label("Result", palette.accent)),
            )
            // Three columns: expression | arrow | result. The middle
            // column is a spacer; the arrow itself is in the overlay
            // below, centered in the rectangle on both axes.
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .w_full()
                    .child(div().flex_1().min_w_0().child(expression))
                    .child(div().flex_none().w(px(44.)))
                    .child(div().flex_1().min_w_0().flex().justify_end().child(result)),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("calc-arrow")
                            .test_support()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(34.))
                            .h(px(34.))
                            .rounded(palette.radius_full)
                            .bg(palette.background)
                            .border_1()
                            .border_color(palette.border)
                            .shadow(vec![
                                BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.3))
                                    .blur_radius(px(6.)),
                            ])
                            .child(settings::material_icon(
                                ICON_ARROW_FORWARD,
                                palette.accent,
                                18.,
                            )),
                    ),
            );

        if let Some(calc) = displayed {
            card = card.aria_label(calc.primary.clone()).on_click(cx.listener(
                |this, _, window, cx| {
                    this.apply_action(AppAction::CopyCalc, window, cx);
                },
            ));
        }

        card.into_any_element()
    }

    /// Fixed label above the scrolling history list.
    pub(super) fn history_header(cx: &App) -> AnyElement {
        let palette = Self::palette(cx);

        div()
            .px_5()
            .pt(px(14.))
            .pb_2()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette.muted)
            .child("HISTORY")
            .into_any_element()
    }

    /// Scrollable calculator history; rows are taller than the result
    /// lists so the larger expression/result text fits comfortably.
    pub(super) fn calculator_history(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut body = div().flex().flex_col();

        if !self.launcher().calculator().history().is_empty() {
            for (index, entry) in self.launcher().calculator().history().iter().enumerate() {
                let selected = self.launcher().calculator().history_selected() == Some(index);

                body = body.child(
                    div()
                        .id(format!("history-{index}"))
                        .test_support()
                        .aria_label(display_expression(&entry.expression))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .h(px(CALC_HISTORY_ROW_HEIGHT))
                        .px_4()
                        .text_color(palette.foreground)
                        .when(index % 2 == 1, |row| striped_row(row, palette))
                        .when(selected, |row| selected_row(row, palette, 16.))
                        .hover(|style| style.bg(palette.secondary))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_action(AppAction::CopyCalcHistory(index), window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_lg()
                                .child(display_expression(&entry.expression)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_3()
                                .py(px(1.))
                                .rounded(palette.radius_md)
                                .bg(palette.accent.opacity(0.10))
                                .border_1()
                                .border_color(palette.accent.opacity(0.18))
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.accent)
                                .child(entry.primary.clone()),
                        ),
                );
            }
        }

        body.into_any_element()
    }
}
