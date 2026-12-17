use super::*;

impl SettingsView {
    #[allow(clippy::unused_self, clippy::too_many_lines)]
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
                .child(self.settings_button(
                    "refresh-usage",
                    "Refresh usage",
                    ButtonKind::Default,
                    false,
                    palette,
                    SettingsAction::RefreshUsage,
                    cx,
                ))
                .child(self.settings_button(
                    "rebuild-index",
                    "Rebuild index",
                    ButtonKind::Default,
                    false,
                    palette,
                    SettingsAction::RebuildIndex,
                    cx,
                )),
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
                    .child(self.settings_button(
                        "reset-confirm",
                        "Reset",
                        ButtonKind::Default,
                        false,
                        palette,
                        SettingsAction::ResetUsageConfirmed,
                        cx,
                    ))
                    .child(self.settings_button(
                        "reset-cancel",
                        "Cancel",
                        ButtonKind::Default,
                        false,
                        palette,
                        SettingsAction::ResetUsageCancelled,
                        cx,
                    )),
            );
        } else {
            pane = pane.child(self.settings_button(
                "reset-usage",
                "Reset history…",
                ButtonKind::Default,
                false,
                palette,
                SettingsAction::ResetUsageRequested,
                cx,
            ));
        }

        pane = pane.child(section_title("Calculator history", palette));
        pane = pane.child(self.settings_button(
            "clear-calc-history",
            "Clear calculator history",
            ButtonKind::Default,
            false,
            palette,
            SettingsAction::ClearCalculatorHistory,
            cx,
        ));

        pane = pane.child(section_title("Clipboard history", palette));
        pane = pane.child(self.settings_button(
            "clear-clipboard-history",
            "Clear clipboard history",
            ButtonKind::Default,
            false,
            palette,
            SettingsAction::ClearClipboardHistory,
            cx,
        ));
        let clipboard_paused = snapshot.settings.clipboard_paused;
        pane = pane.child(self.settings_button(
            "clipboard-capture-toggle",
            if clipboard_paused {
                "Resume clipboard capture"
            } else {
                "Pause clipboard capture"
            },
            ButtonKind::Default,
            false,
            palette,
            SettingsAction::ClipboardCapturePausedChanged(!clipboard_paused),
            cx,
        ));

        pane.into_any_element()
    }
}
