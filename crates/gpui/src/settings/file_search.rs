use gpui_kit::component::button::ButtonVariants as _;

use super::*;

const ICON_DELETE: &[u8] = include_bytes!("../../../../assets/material/delete.svg");

impl SettingsView {
    // One cohesive pane builder (roots list, exclusions, depth, toggles).
    #[allow(clippy::too_many_lines)]
    pub(super) fn file_search(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let scope = snapshot.scope;

        let mut include_rows = Vec::new();
        for path in &scope.include {
            let path = path.clone();
            include_rows.push(removable_row(
                self,
                format!("include-{}", path.display()),
                path.display().to_string(),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(material_icon(ICON_FOLDER, palette.muted, 14.))
                    .child(div().text_sm().truncate().child(path.display().to_string()))
                    .into_any_element(),
                SettingsAction::IncludeRemoved(path),
                palette,
                cx,
            ));
        }

        let mut exclude_rows = Vec::new();
        for rule in &scope.exclude {
            let rule = rule.clone();
            exclude_rows.push(removable_row(
                self,
                format!("exclude-{rule}"),
                rule.clone(),
                div()
                    .text_sm()
                    .truncate()
                    .child(rule.clone())
                    .into_any_element(),
                SettingsAction::ExcludeRemoved(rule),
                palette,
                cx,
            ));
        }

        let mut dot_rows = Vec::new();
        for name in &scope.dot_names {
            let name = name.clone();
            dot_rows.push(removable_row(
                self,
                format!("dot-{name}"),
                name.clone(),
                div()
                    .text_sm()
                    .truncate()
                    .child(name.clone())
                    .into_any_element(),
                SettingsAction::DotNameRemoved(name),
                palette,
                cx,
            ));
        }

        let depth = scope.depth;

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            // Included folders.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_title("Included folders", palette))
                    .child(
                        div().child(
                            Button::new("add-folder")
                                .label("+ Add folder…")
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.apply_action(
                                        SettingsAction::AddFolderRequested,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    )
                    .child(scope_table(
                        SettingsScroll::Include,
                        self.scroller(SettingsScroll::Include).handle(),
                        "include-list",
                        include_rows,
                        "No folders added.",
                        palette,
                        cx,
                    )),
            )
            // Excluded names.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_title("Excluded names", palette))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Input::new(&self.exclude_input).id("exclude-input").flex_1())
                            .child(
                                Button::new("exclude-add")
                                    .label("Add")
                                    .secondary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_action(SettingsAction::ExcludeAdded, window, cx);
                                    })),
                            ),
                    )
                    .child(scope_table(
                        SettingsScroll::Exclude,
                        self.scroller(SettingsScroll::Exclude).handle(),
                        "exclude-list",
                        exclude_rows,
                        "No excluded names.",
                        palette,
                        cx,
                    )),
            )
            // Dot and tool artifacts.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(section_title("Dot and tool artifacts", palette))
                            .child(dot_toggle(self, scope.skip_dotfiles, palette, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Input::new(&self.dot_input).id("dot-input").flex_1())
                            .child(Button::new("dot-add").label("Add").secondary().on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.apply_action(SettingsAction::DotNameAdded, window, cx);
                                }),
                            )),
                    )
                    .child(scope_table(
                        SettingsScroll::Dot,
                        self.scroller(SettingsScroll::Dot).handle(),
                        "dot-list",
                        dot_rows,
                        "No artifact names.",
                        palette,
                        cx,
                    )),
            )
            // Depth.
            .child(
                div().flex().items_center().flex_wrap().gap_6().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child("Depth"))
                        .child(Button::new("depth-minus").label("−").compact().on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.apply_action(
                                    SettingsAction::DepthChanged(depth.saturating_sub(1)),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                        .child(div().text_sm().w(px(20.)).child(depth.to_string()))
                        .child(Button::new("depth-plus").label("+").compact().on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.apply_action(
                                    SettingsAction::DepthChanged(depth.saturating_add(1)),
                                    window,
                                    cx,
                                );
                            }),
                        )),
                ),
            )
            .into_any_element()
    }
}

/// One row of a row list: a truncated label and a delete control.
fn removable_row(
    view: &SettingsView,
    id: String,
    label_text: String,
    label: AnyElement,
    action: SettingsAction,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let remove_id = format!("remove-{id}");
    let handle = view.focus_handle_for(&remove_id, cx);

    div()
        .id(id)
        .test_support()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1p5()
        .border_b_1()
        .border_color(palette.border)
        .hover(|style| style.bg(palette.border.opacity(0.4)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .child(label),
        )
        .child(
            div()
                .id(remove_id)
                .test_support()
                .track_focus(&handle)
                .tab_index(0)
                .role(Role::Button)
                .aria_label(format!("Remove {label_text}"))
                .focus_visible(|style| style.bg(palette.border))
                .on_key_down(cx.listener(SettingsView::activate_on_key(action.clone())))
                .p_1()
                .rounded(palette.radius_md)
                .hover(|style| style.bg(palette.border))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_action(action.clone(), window, cx);
                }))
                .child(material_icon(ICON_DELETE, palette.muted, 14.)),
        )
        .into_any_element()
}

/// A bordered list that shares the leftover height and scrolls on its own.
/// The wheel glides through the list's smooth scroller instead of jumping.
fn scope_table(
    which: SettingsScroll,
    scroll_handle: &ScrollHandle,
    id: &'static str,
    rows: Vec<AnyElement>,
    empty: &'static str,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let body = if rows.is_empty() {
        div()
            .px_3()
            .py_2()
            .text_sm()
            .text_color(palette.muted)
            .child(empty)
            .into_any_element()
    } else {
        div().children(rows).into_any_element()
    };

    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_h_0()
        .w_full()
        .rounded(palette.radius_md)
        .border_1()
        .border_color(palette.border)
        .bg(palette.secondary)
        .overflow_hidden()
        .relative()
        .child(
            div()
                .id(format!("{id}-scroll"))
                .absolute()
                .inset_0()
                .overflow_y_scroll()
                .track_scroll(scroll_handle)
                .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                    this.on_wheel(which, event, window, cx);
                }))
                .child(body),
        )
        .child(base::Scrollbar::vertical(scroll_handle))
        .into_any_element()
}

/// Compact switch matching the settings palette.
fn dot_toggle(
    view: &SettingsView,
    enabled: bool,
    palette: Palette,
    cx: &mut Context<'_, SettingsView>,
) -> AnyElement {
    let handle = view.focus_handle_for("dotfiles-toggle", cx);
    let track = div()
        .id("dotfiles-toggle")
        .test_support()
        .track_focus(&handle)
        .tab_index(0)
        .role(Role::Switch)
        .aria_label("Skip listed names")
        .aria_toggled(if enabled {
            Toggled::True
        } else {
            Toggled::False
        })
        .focus_visible(|style| style.border_color(palette.accent))
        .on_key_down(cx.listener(SettingsView::activate_on_key(
            SettingsAction::DotFilesToggled(!enabled),
        )))
        .w(px(30.))
        .h(px(16.))
        .border_1()
        .border_color(palette.border)
        .p(px(2.))
        .rounded(palette.radius_full)
        .bg(if enabled {
            palette.accent
        } else {
            palette.border
        })
        .flex()
        .items_center()
        .child(
            div()
                .size(px(12.))
                .rounded(palette.radius_full)
                .bg(palette.background),
        );

    let track = if enabled {
        track.justify_end()
    } else {
        track.justify_start()
    };

    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(palette.muted)
                .child("Skip listed names"),
        )
        .child(track.on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(SettingsAction::DotFilesToggled(!enabled), window, cx);
        })))
        .into_any_element()
}
