//! Settings Maintenance pane: index status, usage, history clears.

use pirsa::app::SettingsAction;
use pirsa_config::search_scope::IndexPhase;
use rune::{El, col, row, text};

use super::super::palette::Palette;
use super::super::{State, small};
use super::controls::{ButtonKind, section_title, settings_button};

#[allow(clippy::too_many_lines)]
pub(super) fn maintenance_pane(s: &State, palette: Palette) -> El {
    let ui = s.launcher.settings_ui();
    let status = match s.launcher.file_search().status().phase {
        IndexPhase::Building => "Building…".to_owned(),
        IndexPhase::Ready => format!("{} entries", s.launcher.file_search().status().entries),
        IndexPhase::Failed => "Build failed".to_owned(),
        IndexPhase::Idle => "Not built".to_owned(),
    };

    let mut pane = col()
        .w_full()
        .gap(16.0)
        .child(section_title("File index", palette))
        .child(text(status).font(small(14.0)).color(palette.foreground))
        .child(
            row()
                .gap(8.0)
                .child(settings_button(
                    palette,
                    "refresh-usage",
                    "Refresh usage",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::RefreshUsage),
                ))
                .child(settings_button(
                    palette,
                    "rebuild-index",
                    "Rebuild index",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::RebuildIndex),
                )),
        )
        .child(section_title("Most used", palette));

    if ui.usage_rows().is_empty() {
        pane = pane.child(text("No usage yet.").font(small(14.0)).color(palette.muted));
    } else {
        let mut usage = col().w_full().gap(4.0);
        for row_data in ui.usage_rows() {
            usage = usage.child(
                row()
                    .w_full()
                    .items_center()
                    .px(8.0)
                    .py(4.0)
                    .radius(palette.radius_sm)
                    .fill(palette.secondary)
                    .child(
                        text(row_data.label.clone())
                            .font(small(14.0))
                            .color(palette.foreground)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(format!("{} launches", row_data.launches))
                            .font(small(14.0))
                            .color(palette.foreground),
                    ),
            );
        }
        pane = pane.child(usage);
    }

    if ui.confirm_reset() {
        pane = pane.child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text("Reset all launch history?")
                        .font(small(14.0))
                        .color(palette.foreground)
                        .grow(1.0),
                )
                .child(settings_button(
                    palette,
                    "reset-confirm",
                    "Reset",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::ResetUsageConfirmed),
                ))
                .child(settings_button(
                    palette,
                    "reset-cancel",
                    "Cancel",
                    ButtonKind::Default,
                    |s: &mut State| s.apply_settings(SettingsAction::ResetUsageCancelled),
                )),
        );
    } else {
        pane = pane.child(settings_button(
            palette,
            "reset-usage",
            "Reset history…",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ResetUsageRequested),
        ));
    }

    let paused = s.launcher.settings().clipboard_paused;
    pane.child(section_title("Calculator history", palette))
        .child(settings_button(
            palette,
            "clear-calc-history",
            "Clear calculator history",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ClearCalculatorHistory),
        ))
        .child(section_title("Clipboard history", palette))
        .child(settings_button(
            palette,
            "clear-clipboard-history",
            "Clear clipboard history",
            ButtonKind::Default,
            |s: &mut State| s.apply_settings(SettingsAction::ClearClipboardHistory),
        ))
        .child(settings_button(
            palette,
            "clipboard-capture-toggle",
            if paused {
                "Resume clipboard capture"
            } else {
                "Pause clipboard capture"
            },
            ButtonKind::Default,
            move |s: &mut State| {
                s.apply_settings(SettingsAction::ClipboardCapturePausedChanged(!paused));
            },
        ))
}
