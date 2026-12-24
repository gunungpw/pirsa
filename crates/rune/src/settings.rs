//! Settings window (shared secondary window over the launcher
//! state): 230px category nav, 56px header, scrolling detail
//! pane, and a bottom notice banner. Every control dispatches
//! `SettingsAction`s; persistence and scope side effects stay in
//! the state machine.

use std::sync::{Arc, Mutex};

mod appearance;
mod controls;
mod file_search;
mod keybindings;
mod maintenance;

use pirsa::app::{SettingsAction, SettingsCategory};
use pirsa_config::keybind::{BindingAction, KeyChord};
use rune::{
    Cx, El, Key, KeyEvent, ResizeAnchor, ScrollSpec, SharedWindowSpec, Tx, WindowHandle,
    WindowOptions, col, el, row, text,
};

use appearance::appearance_pane;
use controls::divider;
use file_search::file_search_pane;
use keybindings::keybindings_pane;
use maintenance::maintenance_pane;

use super::keyboard::event_key_name;
use super::palette::Palette;
use super::{State, small};

pub(super) const SETTINGS_WINDOW: (f32, f32) = (980.0, 680.0);

/// Builds the shared settings-window spec. `handle_slot` receives
/// the created window handle (for focus/close from the launcher
/// window's `poll`) and is cleared by `on_close`.
pub(super) fn spec(handle_slot: Arc<Mutex<Option<WindowHandle>>>) -> SharedWindowSpec<State> {
    let on_created_slot = handle_slot.clone();
    SharedWindowSpec::new("settings", "Pirsa Settings", SETTINGS_WINDOW, view)
        .options(WindowOptions::default().windows(|win| win.tool_window(true)))
        .resize_anchor(ResizeAnchor::Center)
        .on_key(settings_on_key)
        .on_created(move |handle| {
            super::center_window(&handle);
            if let Ok(mut slot) = on_created_slot.lock() {
                *slot = Some(handle);
            }
        })
        .on_close(|s: &mut State, _tx: &mut Tx| {
            if let Ok(mut slot) = s.settings_handle.lock() {
                *slot = None;
            }
            s.settings_window_id = None;
            s.pending_close_settings = false;
        })
}

/// Escape closes settings (or cancels a binding recording); while
/// recording, every key belongs to the recorder.
pub(super) fn settings_on_key(s: &mut State, e: &KeyEvent, _tx: &mut Tx) -> bool {
    if let Some(action) = s.launcher.settings_ui().recording() {
        record_key(s, action, e)
    } else if e.key == Key::Escape && !modified(e) {
        s.apply_settings(SettingsAction::Close);
        true
    } else {
        false
    }
}

fn modified(e: &KeyEvent) -> bool {
    e.mods.ctrl || e.mods.alt || e.mods.shift || e.mods.logo || e.mods.cmd
}

fn record_key(s: &mut State, action: BindingAction, e: &KeyEvent) -> bool {
    match e.key {
        Key::Escape if !modified(e) => {
            s.apply_settings(SettingsAction::BindingRecordCancelled);
            true
        }
        Key::Backspace => {
            s.apply_settings(SettingsAction::BindingCleared(action));
            true
        }
        _ => {
            let Some(name) = event_key_name(e) else {
                return false;
            };
            if matches!(
                name.as_ref(),
                "alt" | "control" | "shift" | "super" | "cmd" | "win" | "function"
            ) {
                return false;
            }
            let chord = KeyChord::new(name.as_ref()).with_modifiers(
                e.mods.ctrl,
                e.mods.alt,
                e.mods.shift,
                e.mods.logo,
            );
            s.apply_settings(SettingsAction::BindingRecorded(chord));
            true
        }
    }
}

fn nav(s: &State, palette: Palette) -> El {
    let mut rows = col().key("settings-nav").w_full().gap(4.0).padding(8.0);
    for category in SettingsCategory::ALL {
        let category = *category;
        let selected = s.launcher.settings_ui().category() == category;
        let color = if selected {
            palette.foreground
        } else {
            palette.muted
        };
        let fill = if selected {
            palette.border
        } else {
            palette.background
        };
        rows = rows.child(
            el().key(format!("category-{}", category.label()))
                .label(category.label())
                .w_full()
                .items_center()
                .gap(12.0)
                .px(12.0)
                .py(8.0)
                .radius(palette.radius_md)
                .fill(fill)
                .hover_fill(fill.mix(palette.foreground, 0.10))
                .press_fill(fill.mix(palette.foreground, 0.20))
                .on_press(move |s: &mut State| {
                    s.apply_settings(SettingsAction::CategorySelected(category));
                })
                .child(super::icons::icon(
                    super::icons::category_icon(category),
                    color,
                    16.0,
                ))
                .child(text(category.label()).font(small(14.0)).color(color)),
        );
    }

    col()
        .w(230.0)
        .h_full()
        .fill(palette.background)
        .child(rows)
        .child(el().grow(1.0))
        .child(
            el().w_full().px(12.0).py(12.0).child(
                text(format!("Pirsa {}", env!("CARGO_PKG_VERSION")))
                    .font(small(12.0))
                    .color(palette.muted),
            ),
        )
}

fn header(s: &State, palette: Palette) -> El {
    row()
        .w_full()
        .h(56.0)
        .px(20.0)
        .items_center()
        .gap(12.0)
        .child(
            text(s.launcher.settings_ui().category().label())
                .font(small(18.0))
                .color(palette.foreground),
        )
        .child(el().grow(1.0))
        .child(
            el().key("settings-close")
                .label("Close settings")
                .padding(8.0)
                .radius(palette.radius_md)
                .hover_fill(palette.foreground.alpha(0.10))
                .press_fill(palette.foreground.alpha(0.20))
                .on_press(|s: &mut State| s.apply_settings(SettingsAction::Close))
                .child(super::icons::icon(
                    &super::icons::set().close,
                    palette.muted,
                    16.0,
                )),
        )
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    super::apply_motion_preference(s, cx);
    let palette = Palette::new(s.launcher.theme(), s.launcher.settings().corner_radius);
    let ui = s.launcher.settings_ui();
    let category = ui.category();

    let detail = match category {
        SettingsCategory::Appearance => appearance_pane(s, palette),
        SettingsCategory::Keybindings => keybindings_pane(s, palette),
        SettingsCategory::FileSearch => file_search_pane(s, palette),
        SettingsCategory::Maintenance => maintenance_pane(s, palette),
    };

    let mut right = col()
        .grow(1.0)
        .h_full()
        .child(header(s, palette))
        .child(divider(palette))
        .child(
            col()
                .key("settings-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(col().w_full().padding(20.0).child(detail)),
        );

    if let Some(notice) = ui.notice() {
        right = right.child(
            el().w_full().px(20.0).pb(16.0).child(
                el().w_full()
                    .px(12.0)
                    .py(8.0)
                    .radius(palette.radius_md)
                    .fill(palette.danger.alpha(0.15))
                    .child(
                        text(notice.to_owned())
                            .font(small(14.0))
                            .color(palette.danger),
                    ),
            ),
        );
    }

    row()
        .key("settings-root")
        .role("application")
        .w_full()
        .h_full()
        .fill(palette.background)
        .focusable(true)
        .on_key_preview(settings_on_key)
        .child(nav(s, palette))
        .child(el().w(1.0).h_full().fill(palette.border))
        .child(right)
}
