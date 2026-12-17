use super::*;

impl SettingsView {
    #[allow(clippy::unused_self)]
    pub(super) fn maintenance(
        &self,
        snapshot: &SettingsSnapshot<'_>,
        palette: Palette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("File index", palette));
        let status = match snapshot.index_status.phase {
            IndexPhase::Building => "Building…".to_owned(),
            IndexPhase::Ready => format!("{} entries", snapshot.index_status.entries),
            IndexPhase::Failed => "Build failed".to_owned(),
            IndexPhase::Idle => "Not built".to_owned(),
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
        if snapshot.usage_rows.is_empty() {
            usage = usage.child(
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child("No usage yet."),
            );
        } else {
            for row in snapshot.usage_rows {
                usage = usage.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded(palette.radius_sm)
                        .bg(palette.secondary)
                        .child(row.label.clone())
                        .child(format!("{} launches", row.launches)),
                );
            }
        }
        pane = pane.child(usage);

        if snapshot.confirm_reset_usage {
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

        pane = pane.child(section_title("Calculator history", palette));
        pane = pane.child(
            Button::new("clear-calc-history")
                .label("Clear calculator history")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::ClearCalculatorHistory, window, cx);
                })),
        );

        pane = pane.child(section_title("Clipboard history", palette));
        pane = pane.child(
            Button::new("clear-clipboard-history")
                .label("Clear clipboard history")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::ClearClipboardHistory, window, cx);
                })),
        );

        pane.into_any_element()
    }
}
