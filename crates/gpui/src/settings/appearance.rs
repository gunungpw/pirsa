use gpui_kit::component::scroll::ScrollableElement as _;

use super::*;

impl SettingsView {
    pub(super) fn appearance(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let selected = self.snapshot(cx).settings.theme;
        let mut pane = div().flex().flex_col().gap_5().flex_1();

        pane = pane.child(section_title("Theme", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(
                    // Fixed height so the 44 previews scroll inside this
                    // area instead of stretching the settings page. The
                    // overflow_y_scrollbar wrapper (same pattern as the
                    // File Search lists) captures the wheel over the grid
                    // and draws a visible scrollbar.
                    div()
                        .id("theme-preview-scroll")
                        .test_support()
                        .h(px(256.))
                        .overflow_hidden()
                        .child(
                            div()
                                .id("theme-preview-inner")
                                .size_full()
                                .overflow_y_scrollbar()
                                .child(theme_preview_grid(selected, cx)),
                        ),
                ),
        );

        pane = pane.child(section_title("Fonts", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(setting_row(
                    "App font",
                    "Base font used for launcher text.",
                    dropdown("font-select", &self.font_select),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "App name font",
                    "Font used for application names.",
                    dropdown("app-name-font-select", &self.app_name_font_select),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "Category font",
                    "Font used for section labels and categories.",
                    dropdown("category-font-select", &self.category_font_select),
                    palette,
                )),
        );

        pane.into_any_element()
    }
}

/// One clickable preview card per theme, each rendered in that theme's own
/// palette so themes can be compared at a glance. Clicking a card applies
/// the theme.
fn theme_preview_grid(selected: ThemeChoice, cx: &mut Context<'_, SettingsView>) -> AnyElement {
    let mut grid = div()
        .id("theme-preview-grid")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3();

    // Exactly three equal columns at any window width: explicit rows of
    // three cards sized to a third of the row (padded with spacers of the
    // same basis on the last row).
    for chunk in ThemeChoice::ALL.chunks(3) {
        let mut row = div().flex().gap_2().w_full();

        for choice in chunk {
            row = row.child(theme_preview_card(*choice, selected, cx));
        }
        for _ in chunk.len()..3 {
            row = row.child(third_width());
        }

        grid = grid.child(row);
    }

    grid.into_any_element()
}

/// One third of a preview row, matching the card basis so columns align.
fn third_width() -> AnyElement {
    div()
        .flex_basis(relative(1.0 / 3.0))
        .flex_shrink(1.)
        .min_w_0()
        .into_any_element()
}

fn theme_preview_card(
    choice: ThemeChoice,
    selected: ThemeChoice,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let (_, colors) = crate::theme::theme_spec(choice);
    let is_selected = choice == selected;

    let mut swatches = div().flex().gap_1();
    for color in [
        colors.accent,
        colors.success,
        colors.warning,
        colors.danger,
        colors.muted_foreground,
        colors.foreground,
    ] {
        swatches = swatches.child(swatch(color, colors.border, 14.));
    }

    div()
        .id(format!("theme-preview-{}", choice.key()))
        .test_support()
        .flex()
        .flex_basis(relative(1.0 / 3.0))
        .flex_shrink(1.)
        .min_w_0()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(colors.background)
        .border_1()
        .border_color(if is_selected {
            colors.accent
        } else {
            colors.border
        })
        .text_color(colors.foreground)
        .cursor_pointer()
        .hover(|style| style.border_color(colors.accent))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(SettingsAction::ThemeChanged(choice), window, cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .child(choice.label()),
                )
                .child(div().size(px(8.)).rounded_full().bg(if is_selected {
                    colors.accent
                } else {
                    colors.background
                })),
        )
        .child(swatches)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().h(px(5.)).w_full().rounded_sm().bg(colors.secondary))
                .child(
                    div()
                        .h(px(5.))
                        .w(px(56.))
                        .rounded_sm()
                        .bg(colors.accent.alpha(0.35)),
                ),
        )
        .into_any_element()
}

fn swatch(color: Hsla, border: Hsla, size: f32) -> AnyElement {
    div()
        .size(px(size))
        .rounded_sm()
        .bg(color)
        .border_1()
        .border_color(border)
        .into_any_element()
}
