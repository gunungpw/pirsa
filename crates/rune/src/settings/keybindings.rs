//! Settings Keybindings pane.

use pirsa::app::SettingsAction;
use pirsa_config::keybind::BindingAction;
use rune::{El, Tx, col, el, text};

use super::super::palette::Palette;
use super::super::{State, kbd_combo, small};

pub(super) fn keybindings_pane(s: &State, palette: Palette) -> El {
    let settings = s.launcher.settings();
    let recording = s.launcher.settings_ui().recording();
    let mut rows = col().w_full();
    for (index, action) in BindingAction::ALL.iter().enumerate() {
        let action = *action;
        let is_recording = recording == Some(action);
        let bound = settings.binding(action);
        let is_default = bound == action.default_chord().as_ref();

        let keys = if is_recording {
            text("Press a combination…")
                .font(small(14.0))
                .color(palette.muted)
                .grow(1.0)
        } else if let Some(chord) = bound {
            kbd_combo(&chord.label(), palette).grow(1.0)
        } else {
            text("Unassigned")
                .font(small(14.0))
                .color(palette.muted)
                .grow(1.0)
        };

        let mut row_el = el()
            .key(format!("binding-{action:?}"))
            .w_full()
            .px(8.0)
            .py(4.0)
            .items_center()
            .gap(8.0);
        if index % 2 == 1 {
            row_el = row_el.fill(palette.foreground.alpha(0.08));
        }
        // Rows are flex rows; el() defaults to row layout.
        row_el = row_el
            .child(
                text(action.label())
                    .font(small(14.0))
                    .color(palette.foreground)
                    .grow(1.0)
                    .truncate(),
            )
            .child(keys)
            .child(
                el().key(format!("record-{action:?}"))
                    .label(if is_recording {
                        format!("Recording {} binding", action.label())
                    } else {
                        format!("Record binding for {}", action.label())
                    })
                    .px(8.0)
                    .py(3.0)
                    .radius(palette.radius_sm)
                    .fill(palette.background)
                    .border(1.0, palette.border)
                    .hover_fill(palette.secondary)
                    .press_fill(palette.border)
                    .hover_border(palette.accent)
                    .press_border(palette.accent)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.apply_settings(SettingsAction::BindingRecordRequested(action));
                        tx.focus("settings-root", false);
                    })
                    .child(
                        text(if is_recording {
                            "Listening…"
                        } else {
                            "Record"
                        })
                        .font(small(12.0))
                        .color(palette.foreground),
                    ),
            )
            .child(
                el().key(format!("reset-{action:?}"))
                    .label(format!("Reset {} binding to default", action.label()))
                    .px(8.0)
                    .py(3.0)
                    .radius(palette.radius_sm)
                    .fill(palette.background)
                    .border(1.0, palette.border)
                    .hover_fill(palette.secondary)
                    .press_fill(palette.border)
                    .hover_border(palette.accent)
                    .press_border(palette.accent)
                    .on_press(move |s: &mut State| {
                        s.apply_settings(SettingsAction::BindingReset(action));
                    })
                    .items_center()
                    .justify_center()
                    .child(crate::icons::icon(
                        &crate::icons::set().restart,
                        if is_default {
                            palette.muted
                        } else {
                            palette.foreground
                        },
                        14.0,
                    )),
            );
        rows = rows.child(row_el);
    }
    rows
}
