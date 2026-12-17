mod common;

use common::{ConfigTestGuard, open_window};
use gpui::{AppContext, ScrollDelta, TestAppContext, point, px, size};
use pirsa_gpui::TestWindowExt;

use pirsa::app::{Launcher, SettingsAction, SettingsCategory};
use pirsa_config::SearchScope;
use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::settings::{CornerRadius, FontChoice, Settings, ThemeChoice};
use pirsa_gpui::{LauncherView, SettingsView, init};

fn settings_view(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<pirsa_gpui::Root>,
    gpui::Entity<SettingsView>,
) {
    open_window(cx, Some(size(px(780.), px(600.))), |window, cx| {
        cx.new(|cx| SettingsView::with_launcher(Launcher::empty(Settings::default()), window, cx))
    })
}

#[gpui::test]
fn categories_switch_the_detail_pane(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // No sidebar search box; the page itself is the scroll area.
        assert!(window.try_find("settings-search").is_none());
        assert!(window.try_find("settings-scroll").is_some());
        assert!(window.try_find("category-Keybindings").is_some());

        window.click("category-Keybindings", cx);
        assert_eq!(
            view.read(cx).launcher().settings_ui().category(),
            SettingsCategory::Keybindings
        );
        assert!(window.try_find("binding-Settings").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn tab_and_enter_activate_settings_controls(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).launcher().settings_ui().category(),
            SettingsCategory::Appearance
        );

        // Production focuses the settings root capture on open; mirror
        // that, then Tab through the category tabs and activate with
        // Enter like a click. First stop is Appearance (already
        // selected), second is Keybindings.
        let capture = view.read(cx).focus_handle().clone();
        window.focus(&capture, cx);
        window.press("tab", cx);
        window.press("tab", cx);
        window.press("enter", cx);
        window.render_frame(cx);

        assert_eq!(
            view.read(cx).launcher().settings_ui().category(),
            SettingsCategory::Keybindings
        );
        assert!(window.try_find("binding-Settings").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn recording_a_non_global_binding_updates_settings(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        window.click("record-Settings", cx);
        window.render_frame(cx);
        window.press("alt-x", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, _window, cx| {
        assert_eq!(
            view.read(cx)
                .launcher()
                .settings()
                .binding(BindingAction::Settings),
            Some(&KeyChord::new("X").with_alt())
        );
    })
    .unwrap();
}

#[gpui::test]
fn filter_cycle_bindings_can_be_recorded(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    // The new filter-cycle actions appear as normal keybinding rows.
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        window.render_frame(cx);
        assert!(window.try_find("binding-NextFileFilter").is_some());
        assert!(window.try_find("binding-PrevFileFilter").is_some());

        window.click("record-NextFileFilter", cx);
        window.render_frame(cx);
        window.press("ctrl-n", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, _window, cx| {
        assert_eq!(
            view.read(cx)
                .launcher()
                .settings()
                .binding(BindingAction::NextFileFilter),
            Some(&KeyChord::new("N").with_ctrl())
        );
    })
    .unwrap();
}

#[gpui::test]
fn reset_button_restores_the_default_binding(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);

    // Pre-set a non-default binding synchronously (as in
    // `duplicate_binding_shows_a_notice`) rather than recording one: the
    // recording flow is covered by
    // `recording_a_non_global_binding_updates_settings`, and driving this
    // test through it would spawn an async settings persist whose Tokio
    // completion wakes the test scheduler from a foreign thread.
    let mut launcher = Launcher::empty(Settings::default());
    launcher
        .settings_mut()
        .set_binding(BindingAction::Settings, KeyChord::new("X").with_alt());
    let (handle, view) = open_window(cx, Some(size(px(780.), px(600.))), |window, cx| {
        cx.new(|cx| SettingsView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        assert_eq!(
            view.read(cx)
                .launcher()
                .settings()
                .binding(BindingAction::Settings),
            Some(&KeyChord::new("X").with_alt())
        );

        window.click("reset-Settings", cx);
        assert_eq!(
            view.read(cx)
                .launcher()
                .settings()
                .binding(BindingAction::Settings),
            Some(&KeyChord::new(",").with_alt())
        );
    })
    .unwrap();
}

#[gpui::test]
fn duplicate_binding_shows_a_notice(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let mut launcher = Launcher::empty(Settings::default());
    launcher
        .settings_mut()
        .set_binding(BindingAction::Settings, KeyChord::new("K").with_ctrl());

    let (handle, view) = open_window(cx, Some(size(px(780.), px(600.))), |window, cx| {
        cx.new(|cx| SettingsView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        window.click("record-Quit", cx);
        window.render_frame(cx);
        window.press("ctrl-k", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        let state = view.read(cx).launcher_state();
        let launcher = state.borrow();
        let notice = launcher.settings_ui().notice();
        assert!(notice.is_some_and(|text| text.contains("already assigned")));
        assert!(window.try_find("settings-notice").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn global_binding_cannot_be_cleared(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        window.click("record-ToggleLauncher", cx);
        window.render_frame(cx);
        window.press("backspace", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, _window, cx| {
        let state = view.read(cx).launcher_state();
        let launcher = state.borrow();
        let notice = launcher.settings_ui().notice();
        assert!(notice.is_some_and(|text| text.contains("cannot be cleared")));
    })
    .unwrap();
}

#[gpui::test]
fn theme_choice_updates_the_launcher(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.apply_action(SettingsAction::ThemeChanged(ThemeChoice::Nord), window, cx);
        });
        assert_eq!(view.read(cx).launcher().settings().theme, ThemeChoice::Nord);
        assert_eq!(view.read(cx).launcher().theme(), ThemeChoice::Nord);
    })
    .unwrap();
}

#[gpui::test]
fn corner_radius_picker_applies_on_click(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    // Production-sized window: the 780px test window is narrower than
    // the appearance pane's content, which would put the XL option
    // past the right edge.
    let (handle, view) = open_window(cx, Some(size(px(980.), px(680.))), |window, cx| {
        cx.new(|cx| SettingsView::with_launcher(Launcher::empty(Settings::default()), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        for choice in CornerRadius::ALL {
            let id = format!("corner-radius-{}", choice.key());
            assert!(window.try_find(id.clone()).is_some(), "{id} is rendered");
        }

        window.click("corner-radius-xl", cx);
        assert_eq!(
            view.read(cx).launcher().settings().corner_radius,
            CornerRadius::ExtraLarge
        );

        window.click("corner-radius-square", cx);
        assert_eq!(
            view.read(cx).launcher().settings().corner_radius,
            CornerRadius::Square
        );
    })
    .unwrap();
}

#[gpui::test]
fn theme_preview_cards_apply_on_click(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.try_find("theme-preview-grid").is_some());
        // No old theme dropdown and no palette explanation strip: the
        // preview cards are the only theme picker.
        assert!(window.try_find("theme-select").is_none());
        assert!(window.try_find("theme-palette-strip").is_none());
        for choice in ThemeChoice::ALL {
            let id = format!("theme-preview-{}", choice.key());
            assert!(window.try_find(id.clone()).is_some(), "{id} is rendered");
        }

        // The grid scrolls in a fixed-height area instead of stretching
        // the page to fit all 44 previews.
        let scroll = window.find("theme-preview-scroll");
        assert!(
            scroll.bounds().size.height <= px(300.),
            "preview scroll area stays compact, got {:?}",
            scroll.bounds()
        );

        // Exactly three columns: the first three cards share a row and
        // the fourth wraps to the next one.
        let first_row_y = window.find("theme-preview-light").bounds().origin.y;
        assert_eq!(
            window.find("theme-preview-dark").bounds().origin.y,
            first_row_y
        );
        assert_eq!(
            window.find("theme-preview-nord").bounds().origin.y,
            first_row_y
        );
        assert!(
            window.find("theme-preview-dracula").bounds().origin.y > first_row_y,
            "fourth card wraps to the second row"
        );

        // All three columns are the same width within a row, and the
        // last row's columns line up with the first row's.
        let light = window.find("theme-preview-light").bounds();
        let dark = window.find("theme-preview-dark").bounds();
        let nord = window.find("theme-preview-nord").bounds();
        for width in [dark.size.width, nord.size.width] {
            assert!(
                width <= light.size.width + px(1.) && light.size.width <= width + px(1.),
                "columns are equal width: {} vs {}",
                light.size.width,
                width
            );
        }
        for (id, expected_x) in [
            ("theme-preview-light-owl", light.origin.x),
            ("theme-preview-rose-pine-dawn", dark.origin.x),
        ] {
            let x = window.find(id).bounds().origin.x;
            assert!(
                x <= expected_x + px(1.) && expected_x <= x + px(1.),
                "{id} aligns with the first row: {x} vs {expected_x}"
            );
        }

        window.click("theme-preview-dracula", cx);
        assert_eq!(
            view.read(cx).launcher().settings().theme,
            ThemeChoice::Dracula
        );
        assert_eq!(view.read(cx).launcher().theme(), ThemeChoice::Dracula);

        window.click("theme-preview-nord", cx);
        assert_eq!(view.read(cx).launcher().settings().theme, ThemeChoice::Nord);

        // Wheeling over the preview grid scrolls the grid only; the
        // settings page (Fonts below) stays put.
        let grid_before = window.find("theme-preview-light").bounds().origin.y;
        let page_before = window.find("font-select").bounds().origin.y;
        window.scroll(
            "theme-preview-scroll",
            ScrollDelta::Pixels(point(px(0.), px(-160.))),
            cx,
        );
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find("theme-preview-light").bounds().origin.y < grid_before,
            "preview grid scrolled"
        );
        assert_eq!(
            window.find("font-select").bounds().origin.y,
            page_before,
            "settings page did not scroll"
        );

        // The grid glides to the wheel delta over the next frames and
        // settles on it, still without moving the page.
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        let settled = window.find("theme-preview-light").bounds().origin.y;
        assert!(
            (grid_before - settled - px(160.)).abs() < px(1.5),
            "preview grid settles at the wheel delta: {settled:?} vs {grid_before:?}"
        );
        assert_eq!(
            window.find("font-select").bounds().origin.y,
            page_before,
            "settings page did not scroll while the grid settled"
        );
    })
    .unwrap();
}

#[gpui::test]
fn font_change_updates_settings(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    // A builtin font: LoadFont returns immediately without spawning the
    // custom-font lookup on the shared runtime, which would race the
    // deterministic test scheduler. The custom-font effect wiring is
    // covered deterministically at the state-machine level instead
    // (see `font_changed_emits_load_font_and_async_persist`).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.apply_action(SettingsAction::FontChanged(FontChoice::Arial), window, cx);
        });
        assert_eq!(view.read(cx).launcher().settings().font, FontChoice::Arial);
    })
    .unwrap();
}

#[gpui::test]
fn app_font_setting_applies_to_rendered_text(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let default_font = Settings::default().font.name();
        assert_eq!(
            window.find("category-Keybindings").font_family().as_ref(),
            default_font
        );

        view.update(cx, |view, cx| {
            view.apply_action(SettingsAction::FontChanged(FontChoice::Georgia), window, cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("category-Keybindings").font_family().as_ref(),
            "Georgia"
        );
    })
    .unwrap();
}

#[gpui::test]
fn clipboard_capture_toggle_updates_settings(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Maintenance", cx);
        assert!(window.try_find("clipboard-capture-toggle").is_some());
        assert!(!view.read(cx).launcher().settings().clipboard_paused);

        window.click("clipboard-capture-toggle", cx);
        assert!(view.read(cx).launcher().settings().clipboard_paused);

        window.click("clipboard-capture-toggle", cx);
        assert!(!view.read(cx).launcher().settings().clipboard_paused);
    })
    .unwrap();
}

#[gpui::test]
fn maintenance_reset_flow_updates_state(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Maintenance", cx);
        window.click("reset-usage", cx);
        assert!(view.read(cx).launcher().settings_ui().confirm_reset());

        window.click("reset-cancel", cx);
        assert!(!view.read(cx).launcher().settings_ui().confirm_reset());
    })
    .unwrap();
}

#[gpui::test]
fn settings_view_starts_from_the_given_scope(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);

    let mut scope = SearchScope::default();
    scope.include.clear();
    scope.add_include(std::path::PathBuf::from("D:\\Work"));
    scope.add_exclude("scratch");
    let expected = scope.clone();

    let (handle, view) = open_window(cx, Some(size(px(780.), px(600.))), |window, cx| {
        cx.new(|cx| SettingsView::new(Settings::default(), scope, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-File search", cx);
        window.render_frame(cx);

        assert_eq!(view.read(cx).launcher().scope(), &expected);
        assert!(window.try_find("include-D:\\Work").is_some());
        assert!(window.try_find("exclude-scratch").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn file_search_actions_update_scope(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-File search", cx);
        window.render_frame(cx);
        assert!(window.try_find("include-list").is_some());
        assert!(window.try_find("exclude-list").is_some());
        assert!(window.try_find("dot-list").is_some());
        assert!(window.try_find("dotfiles-toggle").is_some());

        let depth = view.read(cx).launcher().scope().depth;
        view.update(cx, |view, cx| {
            view.apply_action(SettingsAction::DepthChanged(depth + 1), window, cx);
        });
        assert_eq!(view.read(cx).launcher().scope().depth, depth + 1);

        view.update(cx, |view, cx| {
            view.apply_action(SettingsAction::DotFilesToggled(false), window, cx);
        });
        assert!(!view.read(cx).launcher().scope().skip_dotfiles);
    })
    .unwrap();
}

#[gpui::test]
fn close_action_clears_recording(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.apply_action(
                SettingsAction::BindingRecordRequested(BindingAction::Settings),
                window,
                cx,
            );
            assert!(view.launcher().settings_ui().recording().is_some());

            view.apply_action(SettingsAction::Close, window, cx);
            assert!(view.launcher().settings_ui().recording().is_none());
        });
    })
    .unwrap();
}

#[gpui::test]
fn appearance_dropdowns_align_right(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, _view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        for id in [
            "font-select",
            "app-name-font-select",
            "category-font-select",
        ] {
            let select = window
                .try_find(id)
                .unwrap_or_else(|| panic!("{id} is rendered"));
            let bounds = select.bounds();
            assert!(
                bounds.origin.x > px(390.),
                "{id} should be on the right half, got {bounds:?}"
            );
            assert!(
                bounds.right() >= px(700.),
                "{id} should touch the right edge, got {bounds:?}"
            );
            // Wide enough for long family names like "JetBrainsMono Nerd Font".
            assert!(
                bounds.size.width >= px(320.),
                "{id} should fit long font names, got {bounds:?}"
            );
        }
    })
    .unwrap();
}

#[gpui::test]
fn keybinding_rows_put_controls_on_the_right(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);
    let (handle, _view) = settings_view(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("category-Keybindings", cx);
        window.render_frame(cx);

        let record = window.try_find("record-Settings").expect("record button");
        assert!(
            record.bounds().origin.x > px(390.),
            "record button should be on the right half, got {:?}",
            record.bounds()
        );
    })
    .unwrap();
}

/// Production wiring: the launcher and settings windows share one
/// `Launcher`; a settings action updates the state the main launcher sees,
/// with no second/fallback launcher to synchronize.
#[gpui::test]
fn settings_actions_update_the_shared_launcher(cx: &mut TestAppContext) {
    let _config = ConfigTestGuard::new();
    cx.update(init);

    let (_main_handle, main_view) =
        open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
            cx.new(|cx| {
                LauncherView::with_launcher(Launcher::empty(Settings::default()), window, cx)
            })
        });
    let shared = cx.update(|cx| main_view.read(cx).launcher_state());
    let (handle, view) = open_window(cx, Some(size(px(780.), px(600.))), |window, cx| {
        cx.new(|cx| SettingsView::with_shared_launcher(shared, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _cx| view.attach_launcher(main_view.downgrade()));
        window.click("category-Keybindings", cx);
        window.render_frame(cx);

        let state = view.read(cx).launcher_state();
        assert_eq!(
            state.borrow().settings_ui().category(),
            SettingsCategory::Keybindings
        );
        assert!(window.try_find("binding-Settings").is_some());
    })
    .unwrap();

    cx.update(|cx| {
        assert_eq!(
            main_view.read(cx).launcher().settings_ui().category(),
            SettingsCategory::Keybindings
        );
    });
}
