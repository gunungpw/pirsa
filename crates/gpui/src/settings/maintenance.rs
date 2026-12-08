use super::*;

impl SettingsView {
    pub(super) fn maintenance(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("File index", palette));
        let status = if self.launcher.index_status.building {
            "Building…".to_owned()
        } else if self.launcher.index_status.ready {
            format!("{} entries", self.launcher.index_status.entries)
        } else {
            "Not built".to_owned()
        };
        pane = pane.child(div().child(status));
        pane = pane.child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("refresh-usage")
                        .label("Refresh usage")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::RefreshUsage, window, cx);
                        })),
                )
                .child(
                    Button::new("rebuild-index")
                        .label("Rebuild index")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::RebuildIndex, window, cx);
                        })),
                ),
        );

        pane = pane.child(section_title("Most used", palette));
        let mut usage = div().flex().flex_col().gap_1();
        if self.launcher.usage_rows.is_empty() {
            usage = usage.child(
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("No usage yet."),
            );
        } else {
            for row in &self.launcher.usage_rows {
                usage = usage.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(palette.secondary)
                        .child(row.label.clone())
                        .child(format!("{} launches", row.launches)),
                );
            }
        }
        pane = pane.child(usage);

        if self.launcher.confirm_reset_usage {
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("Reset all launch history?")
                    .child(
                        Button::new("reset-confirm")
                            .label("Reset")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(SettingsAction::ResetUsageConfirmed, window, cx);
                            })),
                    )
                    .child(
                        Button::new("reset-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(SettingsAction::ResetUsageCancelled, window, cx);
                            })),
                    ),
            );
        } else {
            pane = pane.child(Button::new("reset-usage").label("Reset history…").on_click(
                cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::ResetUsageRequested, window, cx);
                }),
            ));
        }

        pane.into_any_element()
    }
}
