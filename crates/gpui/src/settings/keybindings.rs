use super::*;

impl SettingsView {
    #[allow(clippy::unused_self)]
    pub(super) fn keybindings(
        &self,
        snapshot: &SettingsSnapshot,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        // The render() wrapper is already a bordered card, so render the rows
        // directly inside it instead of nesting a second card.
        let mut rows = div().flex().flex_col();

        for action in BindingAction::ALL {
            let action = *action;
            let recording = snapshot.recording == Some(action);

            let keys: AnyElement = if recording {
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("Press a combination…")
                    .into_any_element()
            } else if let Some(chord) = snapshot.settings.binding(action) {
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
                    .py_2()
                    .child(div().text_sm().child(action.label().to_owned()))
                    .child(
                        div().flex().items_center().gap_4().child(keys).child(
                            div()
                                .id(format!("record-{action:?}"))
                                .test_support()
                                .px_4()
                                .py(px(6.))
                                .rounded(palette.radius_md)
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
                        ),
                    ),
            );
        }

        rows.into_any_element()
    }
}
