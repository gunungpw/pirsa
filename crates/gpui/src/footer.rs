//! Launcher footer hints.

use super::*;

pub(super) fn footer_hint(
    id: &'static str,
    label: &'static str,
    color: Hsla,
    shortcut: Option<String>,
    palette: Palette,
    action: AppAction,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    let aria = match &shortcut {
        Some(key) => format!(
            "{label} ({})",
            key.replace('↩', "Enter").replace("Ctrl", "Control")
        ),
        None => label.to_owned(),
    };

    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(aria)
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .py_1()
        .rounded(palette.radius_sm)
        .cursor_pointer()
        .hover(|style| style.bg(palette.secondary))
        .when_some(shortcut, |row, key| row.child(kbd_combo(&key, palette)))
        .child(div().text_color(color).child(label))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(action.clone(), window, cx);
        }))
        .into_any_element()
}

impl LauncherView {
    // Per-mode footer hint assembly in one match.
    #[allow(clippy::too_many_lines)]
    pub(super) fn footer(&self, mode: LauncherMode, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);

        let mut actions = div().flex().items_center().gap_3();

        match mode {
            LauncherMode::Files => {
                // The filter-cycle chords are user-configurable, so show
                // whatever is actually bound (nothing when unassigned).
                let next_filter_key = self
                    .launcher()
                    .settings()
                    .binding(BindingAction::NextFileFilter)
                    .map(KeyChord::label);
                let prev_filter_key = self
                    .launcher()
                    .settings()
                    .binding(BindingAction::PrevFileFilter)
                    .map(KeyChord::label);

                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Open",
                        palette.foreground,
                        Some("↩".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-reveal",
                        "Reveal",
                        palette.muted,
                        Some("Ctrl+↩".to_owned()),
                        palette,
                        AppAction::RevealSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-next-filter",
                        "Next filter",
                        palette.muted,
                        next_filter_key,
                        palette,
                        AppAction::NextFileFilter,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-prev-filter",
                        "Prev filter",
                        palette.muted,
                        prev_filter_key,
                        palette,
                        AppAction::PrevFileFilter,
                        cx,
                    ));
            }
            LauncherMode::Calculator => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Copy Answer",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::CopyCalc,
                    cx,
                ));
            }
            LauncherMode::Clipboard => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Copy",
                        palette.foreground,
                        Some("↩".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-delete-clipboard",
                        "Delete",
                        palette.muted,
                        Some("Del".to_owned()),
                        palette,
                        AppAction::DeleteClipboardSelected,
                        cx,
                    ));
            }
            LauncherMode::Search => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Open",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::ActivateSelected,
                    cx,
                ));
            }
        }

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_2()
            .text_xs()
            .text_color(palette.muted)
            .child(actions)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("footer-settings")
                            .test_support()
                            .role(Role::Button)
                            .aria_label("Open settings")
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(palette.radius_sm)
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(AppAction::OpenSettings, window, cx);
                            }))
                            .child(settings::material_icon(ICON_SETTINGS, palette.muted, 14.)),
                    )
                    .child(
                        div()
                            .id("footer-quit")
                            .test_support()
                            .role(Role::Button)
                            .aria_label("Quit Pirsa")
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(palette.radius_sm)
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(AppAction::Quit, window, cx);
                            }))
                            .child(settings::material_icon(ICON_QUIT, palette.muted, 14.)),
                    ),
            )
            .into_any_element()
    }
}
