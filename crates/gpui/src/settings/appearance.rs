use super::*;
use crate::theme_data::ThemeColors;

impl SettingsView {
    pub(super) fn appearance(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let selected = snapshot.settings.theme;
        let corner_radius = snapshot.settings.corner_radius;
        let mut pane = div().flex().flex_col().gap_5().flex_1();

        pane = pane.child(section_title("Theme", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded(palette.radius_lg)
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(
                    // Fixed height so the 44 previews scroll inside this
                    // area instead of stretching the settings page. The
                    // smooth scroller captures the wheel over the grid,
                    // animates to it, and draws a visible scrollbar.
                    div()
                        .id("theme-preview-scroll")
                        .test_support()
                        .h(px(256.))
                        .overflow_hidden()
                        .relative()
                        .child(
                            div()
                                .id("theme-preview-inner")
                                .absolute()
                                .inset_0()
                                .overflow_y_scroll()
                                .track_scroll(self.scroller(SettingsScroll::ThemePreview).handle())
                                .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                                    this.on_wheel(SettingsScroll::ThemePreview, event, window, cx);
                                }))
                                .child(theme_preview_grid(self, selected, palette, cx)),
                        )
                        .child(
                            Scrollbar::vertical(
                                self.scroller(SettingsScroll::ThemePreview).handle(),
                                Theme::global(cx),
                            )
                            .thumb(palette.accent),
                        ),
                ),
        );

        pane = pane.child(section_title("Corner radius", palette));
        pane = pane.child(corner_radius_card(self, corner_radius, palette, cx));

        pane = pane.child(section_title("Fonts", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded(palette.radius_lg)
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

/// Picker for the corner radius preset: one option per size, each with a
/// preview swatch rounded by that size's own large-surface radius.
fn corner_radius_card(
    view: &SettingsView,
    selected: CornerRadius,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let mut row = div().flex().gap_2();

    for choice in CornerRadius::ALL {
        let choice = *choice;
        let is_selected = choice == selected;
        let handle = view.focus_handle_for(&format!("corner-radius-{}", choice.key()), cx);

        row = row.child(
            div()
                .id(format!("corner-radius-{}", choice.key()))
                .test_support()
                .track_focus(&handle)
                .tab_index(0)
                .role(Role::Button)
                .aria_label(format!("Corner radius {}", choice.label()))
                .aria_selected(is_selected)
                .focus_visible(|style| style.border_color(palette.accent))
                .on_key_down(cx.listener(SettingsView::activate_on_key(
                    SettingsAction::CornerRadiusChanged(choice),
                )))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .p_2()
                .rounded(palette.radius_md)
                .bg(if is_selected {
                    palette.secondary
                } else {
                    palette.background
                })
                .border_1()
                .border_color(if is_selected {
                    palette.accent
                } else {
                    palette.border
                })
                .cursor_pointer()
                .hover(|style| style.bg(palette.secondary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_action(SettingsAction::CornerRadiusChanged(choice), window, cx);
                }))
                .child(
                    div()
                        .w(px(38.))
                        .h(px(24.))
                        .rounded(px(choice.radius_lg()))
                        .bg(if is_selected {
                            palette.accent
                        } else {
                            palette.secondary
                        })
                        .border_1()
                        .border_color(palette.border),
                )
                .child(div().text_xs().child(choice.label())),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(palette.radius_lg)
        .bg(palette.background)
        .border_1()
        .border_color(palette.border)
        .p_3()
        .child(row)
        .child(
            div()
                .text_xs()
                .text_color(palette.muted)
                .child("Cards and controls. Window corners follow Windows. Applies immediately."),
        )
        .into_any_element()
}

/// One clickable preview card per theme, each rendered in that theme's own
/// palette so themes can be compared at a glance. Clicking a card applies
/// the theme.
fn theme_preview_grid(
    view: &SettingsView,
    selected: ThemeChoice,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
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
            row = row.child(theme_preview_card(view, *choice, selected, palette, cx));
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
    view: &SettingsView,
    choice: ThemeChoice,
    selected: ThemeChoice,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let colors = crate::theme::theme_spec(choice);
    let is_selected = choice == selected;
    let handle = view.focus_handle_for(&format!("theme-preview-{}", choice.key()), cx);
    let label = if is_selected {
        format!("{} theme (selected)", choice.label())
    } else {
        format!("{} theme", choice.label())
    };

    let mut swatches = div().flex().gap_1();
    for color in [
        colors.accent,
        colors.success,
        colors.warning,
        colors.danger,
        colors.muted_foreground,
        colors.foreground,
    ] {
        swatches = swatches.child(swatch(color, colors.border, 14., palette.radius_sm));
    }

    div()
        .id(format!("theme-preview-{}", choice.key()))
        .test_support()
        .track_focus(&handle)
        .tab_index(0)
        .role(Role::Button)
        .aria_label(label)
        .aria_selected(is_selected)
        .focus_visible(|style| style.border_color(palette.accent))
        .on_key_down(
            cx.listener(SettingsView::activate_on_key(SettingsAction::ThemeChanged(
                choice,
            ))),
        )
        .flex()
        .flex_basis(relative(1.0 / 3.0))
        .flex_shrink(1.)
        .min_w_0()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded(palette.radius_md)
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
                .child(
                    div()
                        .size(px(8.))
                        .rounded(palette.radius_full)
                        .bg(if is_selected {
                            colors.accent
                        } else {
                            colors.background
                        }),
                ),
        )
        .child(swatches)
        .child(preview_bars(&colors, palette))
        .into_any_element()
}

/// The two fake text lines under the swatches: a secondary surface bar
/// and a short accent bar, suggesting body text and a link.
fn preview_bars(colors: &ThemeColors, palette: Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .h(px(5.))
                .w_full()
                .rounded(palette.radius_sm)
                .bg(colors.secondary),
        )
        .child(
            div()
                .h(px(5.))
                .w(px(56.))
                .rounded(palette.radius_sm)
                .bg(colors.accent.alpha(0.35)),
        )
        .into_any_element()
}

fn swatch(color: Hsla, border: Hsla, size: f32, radius: Pixels) -> AnyElement {
    div()
        .size(px(size))
        .rounded(radius)
        .bg(color)
        .border_1()
        .border_color(border)
        .into_any_element()
}
