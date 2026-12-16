use super::*;

const ICON_RESTART: &[u8] = include_bytes!("../../../../assets/material/restart_alt.svg");

impl SettingsView {
    #[allow(clippy::too_many_lines)]
    #[allow(clippy::unused_self)]
    pub(super) fn keybindings(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // The render() wrapper is already a bordered card, so render the rows
        // directly inside it instead of nesting a second card.
        let mut rows = div().flex().flex_col();

        for (index, action) in BindingAction::ALL.iter().enumerate() {
            let action = *action;
            let recording = snapshot.recording == Some(action);
            let bound = snapshot.settings.binding(action);
            let is_default = bound == action.default_chord().as_ref();

            let keys: AnyElement = if recording {
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("Press a combination…")
                    .into_any_element()
            } else if let Some(chord) = bound {
                super::super::kbd_combo(&chord.label(), palette)
            } else {
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("Unassigned")
                    .into_any_element()
            };

            rows = rows.child(
                div()
                    .id(format!("binding-{action:?}"))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    // Alternating row shading so each row is easy to track
                    // across to its controls.
                    .when(index % 2 == 1, |row| {
                        row.bg(palette.foreground.opacity(0.08))
                    })
                    .child(div().text_sm().child(action.label().to_owned()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(keys)
                            .child(
                                div()
                                    .id(format!("record-{action:?}"))
                                    .test_support()
                                    .track_focus(
                                        &self.focus_handle_for(&format!("record-{action:?}"), cx),
                                    )
                                    .tab_index(0)
                                    .role(Role::Button)
                                    .aria_label(if recording {
                                        format!("Recording {} binding", action.label())
                                    } else {
                                        format!("Record binding for {}", action.label())
                                    })
                                    .focus_visible(|style| style.border_color(palette.accent))
                                    .on_key_down(cx.listener(SettingsView::activate_on_key(
                                        SettingsAction::BindingRecordRequested(action),
                                    )))
                                    .px_2()
                                    .py(px(3.))
                                    .text_xs()
                                    .rounded(palette.radius_sm)
                                    .bg(palette.background)
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .hover(|style| style.border_color(palette.accent))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_action(
                                            SettingsAction::BindingRecordRequested(action),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(if recording { "Listening…" } else { "Record" }),
                            )
                            .child(
                                div()
                                    .id(format!("reset-{action:?}"))
                                    .test_support()
                                    .track_focus(
                                        &self.focus_handle_for(&format!("reset-{action:?}"), cx),
                                    )
                                    .tab_index(0)
                                    .role(Role::Button)
                                    .aria_label(format!(
                                        "Reset {} binding to default",
                                        action.label()
                                    ))
                                    .focus_visible(|style| style.border_color(palette.accent))
                                    .on_key_down(cx.listener(SettingsView::activate_on_key(
                                        SettingsAction::BindingReset(action),
                                    )))
                                    .px_2()
                                    .py(px(3.))
                                    .text_xs()
                                    .text_color(if is_default {
                                        palette.muted
                                    } else {
                                        palette.foreground
                                    })
                                    .rounded(palette.radius_sm)
                                    .bg(palette.background)
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .hover(|style| style.border_color(palette.accent))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_action(
                                            SettingsAction::BindingReset(action),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(material_icon(
                                        ICON_RESTART,
                                        if is_default {
                                            palette.muted
                                        } else {
                                            palette.foreground
                                        },
                                        14.,
                                    )),
                            ),
                    ),
            );
        }

        rows.into_any_element()
    }
}
