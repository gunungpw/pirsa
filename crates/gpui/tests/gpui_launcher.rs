mod common;

use std::sync::Arc;
use std::time::Duration;

use common::open_window;
use gpui::{AppContext, ScrollDelta, TestAppContext, point, px, size};
use pirsa_gpui::TestWindowExt;

use pirsa::app::{AppAction, Launcher, LauncherMode};
use pirsa_calc::CalcResult;
use pirsa_config::settings::{FontChoice, Settings};
use pirsa_core::{AppEntry, LaunchTarget, ResultRow};
use pirsa_gpui::{LauncherView, init};
use pirsa_store::EntryMeta;

fn launcher_with_apps() -> Launcher {
    let mut launcher = Launcher::empty(Settings::default());
    launcher.set_apps(vec![
        AppEntry::new(
            "Notepad".to_owned(),
            LaunchTarget::Shell("test:notepad".to_owned()),
        ),
        AppEntry::new(
            "Calculator".to_owned(),
            LaunchTarget::Shell("test:calculator".to_owned()),
        ),
    ]);
    launcher.set_rows(vec![ResultRow::App(0), ResultRow::App(1)]);
    launcher
}

fn launcher_with_many_apps(count: usize) -> Launcher {
    let mut launcher = Launcher::empty(Settings::default());
    launcher.set_apps(
        (0..count)
            .map(|index| {
                AppEntry::new(
                    format!("Application {index}"),
                    LaunchTarget::Shell(format!("test:app{index}")),
                )
            })
            .collect(),
    );
    launcher.set_rows((0..count).map(ResultRow::App).collect());
    launcher
}
fn calc_result() -> CalcResult {
    CalcResult {
        expression: "2 + 2".to_owned(),
        primary: "4".to_owned(),
    }
}

#[gpui::test]
fn renders_app_rows_and_filters_by_query(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.try_find("search").is_some());
        // Tall enough for the large italic placeholder's descenders.
        assert!(window.find("search").bounds().size.height >= px(40.));
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_some());

        view.update(cx, |view, cx| {
            view.apply_action(AppAction::QueryChanged("note".to_owned()), window, cx);
        });
        window.render_frame(cx);

        assert_eq!(view.read(cx).launcher().query(), "note");
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_none());
    })
    .unwrap();
}

#[gpui::test]
fn app_font_applies_to_launcher_text_and_input(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.settings_mut().font = FontChoice::Georgia;
    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search").font_family().as_ref(), "Georgia");
        assert_eq!(window.find("result-0").font_family().as_ref(), "Georgia");
    })
    .unwrap();
}

#[gpui::test]
fn arrow_keys_move_the_selection(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("down", cx);
        assert_eq!(view.read(cx).launcher().selected(), 1);

        window.press("up", cx);
        assert_eq!(view.read(cx).launcher().selected(), 0);
    })
    .unwrap();
}

#[gpui::test]
fn activating_a_calculator_result_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_query("2 + 2".to_owned());
    launcher.set_calculator_result(Some(calc_result()));

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.apply_action(AppAction::ActivateSelected, window, cx);
        });
        assert!(
            !view.read(cx).launcher().visible(),
            "copy should hide the launcher"
        );
    })
    .unwrap();
}

#[gpui::test]
fn escape_hides_the_launcher(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        window.press("escape", cx);
        assert!(!view.read(cx).launcher().visible());
    })
    .unwrap();
}

#[gpui::test]
fn calculator_renders_result_and_history(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_query("2 + 2".to_owned());
    launcher.set_calculator_result(Some(calc_result()));
    launcher.set_calculator_history(vec![calc_result()]);

    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calc-result").is_some());
        assert!(window.try_find("history-0").is_some());
        assert!(window.try_find("calc-tag-Expression").is_some());
        assert!(window.try_find("calc-tag-Result").is_some());
        assert!(window.try_find("search-esc").is_some());
        assert!(window.try_find("calc-center-divider").is_some());
        // The arrow's center sits on the center hairline.
        let arrow = window.find("calc-arrow").bounds();
        let divider = window.find("calc-center-divider").bounds();
        let arrow_center = arrow.origin.x + arrow.size.width / 2.;
        let divider_center = divider.origin.x + divider.size.width / 2.;
        assert!(
            arrow_center <= divider_center + px(1.) && divider_center <= arrow_center + px(1.),
            "arrow is centered on the divider: {arrow_center} vs {divider_center}"
        );
        // Vertically, the arrow is centered in the calculator rectangle.
        let card = window.find("calc-result").bounds();
        let arrow_center_y = arrow.origin.y + arrow.size.height / 2.;
        let card_center_y = card.origin.y + card.size.height / 2.;
        assert!(
            arrow_center_y <= card_center_y + px(1.) && card_center_y <= arrow_center_y + px(1.),
            "arrow is vertically centered in the card: {arrow_center_y} vs {card_center_y}"
        );

        // The labels share one horizontal line, expression left and
        // result right.
        let expression_label = window.find("calc-tag-Expression").bounds();
        let result_label = window.find("calc-tag-Result").bounds();
        assert_eq!(
            expression_label.origin.y, result_label.origin.y,
            "labels are on one line"
        );
        assert!(expression_label.origin.x < result_label.origin.x);
    })
    .unwrap();
}

#[gpui::test]
fn calculator_mode_has_no_section_label(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);

    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("section-label").is_none());
        assert!(window.try_find("calc-placeholder").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn typing_an_invalid_formula_shows_no_error(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_query("2 /".to_owned());
    launcher.set_calculator_error(Some("division by zero".to_owned()));

    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calc-error").is_none());
        assert!(window.try_find("calc-placeholder").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn typing_updates_the_query(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // The striped (odd) row's background reaches the right edge.
        let striped = window.find("result-1").bounds();
        let header = window.find("search-row").bounds();
        assert!(
            striped.right() >= header.right() - px(1.),
            "striped row reaches the right edge: {striped:?} vs {header:?}"
        );
        let input_focus = view.read(cx).input_focus(cx);
        window.focus(&input_focus, cx);
        window.input("note", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).launcher().query(), "note");
        window.render_frame(cx);
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_none());
        // The selected row's highlight clamps to the right edge.
        let row = window.find("result-0").bounds();
        let header = window.find("search-row").bounds();
        assert!(
            row.right() >= header.right() - px(1.),
            "selected highlight reaches the right edge: {row:?} vs {header:?}"
        );
    })
    .unwrap();
}

#[gpui::test]
fn clicking_the_result_card_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_calculator_result(Some(calc_result()));

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("calc-result", cx);
        assert!(!view.read(cx).launcher().visible());
    })
    .unwrap();
}

#[gpui::test]
fn clicking_history_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_calculator_result(Some(calc_result()));
    launcher.set_calculator_history(vec![calc_result()]);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("history-0", cx);
        assert!(!view.read(cx).launcher().visible());
    })
    .unwrap();
}

#[gpui::test]
fn calculator_arrow_keys_navigate_history(cx: &mut TestAppContext) {
    cx.update(init);

    let mut older = calc_result();
    older.expression = "1 + 1".to_owned();
    older.primary = "2".to_owned();

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    launcher.set_calculator_history(vec![calc_result(), older]);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calc-placeholder").is_some());

        window.press("down", cx);
        assert_eq!(
            view.read(cx).launcher().calculator().history_selected(),
            Some(0)
        );
        // The band previews the selected entry instead of the placeholder.
        assert!(window.try_find("calc-result").is_some());
        // The selected row's highlight reaches the right edge.
        let row = window.find("history-0").bounds();
        let card = window.find("calc-result").bounds();
        assert!(
            row.right() >= card.right() - px(1.),
            "selected highlight clamps to the right edge: {row:?} vs {card:?}"
        );

        window.press("down", cx);
        assert_eq!(
            view.read(cx).launcher().calculator().history_selected(),
            Some(1)
        );

        window.press("up", cx);
        assert_eq!(
            view.read(cx).launcher().calculator().history_selected(),
            Some(0)
        );

        let input_focus = view.read(cx).input_focus(cx);
        window.focus(&input_focus, cx);
        window.press("enter", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, _window, cx| {
        assert!(
            !view.read(cx).launcher().visible(),
            "enter copies the selected entry"
        );
    })
    .unwrap();
}

#[gpui::test]
fn calculator_expression_renders(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Calculator);
    let mut result = calc_result();
    result.expression = "2 inch + 3 foot".to_owned();
    launcher.set_calculator_result(Some(result));

    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calc-result").is_some());
        assert!(window.try_find("calc-tag-Expression").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn footer_has_settings_and_quit_icons(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, _view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.try_find("footer-primary").is_some());
        assert!(window.try_find("footer-settings").is_some());
        assert!(window.try_find("footer-quit").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn footer_settings_icon_requests_settings(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("footer-settings", cx);
        assert!(view.read(cx).launcher().settings_ui().opening());
    })
    .unwrap();
}

#[gpui::test]
fn calculator_action_toggles_calculator(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.apply_action(AppAction::ToggleCalculator, window, cx);
        });
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Calculator);
        window.bounds_changed(cx);
        assert_eq!(window.viewport_size(), size(px(780.), px(560.)));
        window.render_frame(cx);

        view.update(cx, |view, cx| {
            view.apply_action(AppAction::ToggleCalculator, window, cx);
        });
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Search);
        window.bounds_changed(cx);
        assert_eq!(window.viewport_size(), size(px(780.), px(480.)));
    })
    .unwrap();
}

#[gpui::test]
fn footer_stays_visible_with_a_long_result_list(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, _view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_many_apps(24), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // At the top nothing is hidden above, so only the bottom fades.
        assert!(window.try_find("scroll-fade-top").is_none());
        window.render_frame(cx);
        assert!(window.try_find("scroll-fade-bottom").is_some());

        let footer = window
            .try_find("footer-primary")
            .expect("footer is rendered");
        let bounds = footer.bounds();
        assert!(
            bounds.bottom() <= px(480.),
            "footer should stay inside the window, got {bounds:?}"
        );
        assert!(bounds.top() >= px(0.), "footer should be below the top");
    })
    .unwrap();
}

#[gpui::test]
fn arrow_keys_scroll_the_selected_row_into_view(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_many_apps(40), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        for _ in 0..30 {
            window.press("down", cx);
            window.render_frame(cx);
        }

        // The scroll into view animates over frames; drive the test
        // window's frame loop until it settles.
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }

        assert_eq!(view.read(cx).launcher().selected(), 30);
        // Scrolled down: content is now hidden above the viewport.
        assert!(window.try_find("scroll-fade-top").is_some());

        let row = window.try_find("result-30").expect("selected row");
        assert!(
            row.visible(),
            "selected row should be scrolled into view, bounds: {:?}",
            row.bounds()
        );
    })
    .unwrap();
}

#[gpui::test]
fn page_home_and_end_keys_jump_the_selection(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_many_apps(40), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("pagedown", cx);
        let first_page = view.read(cx).launcher().selected();
        assert!(
            first_page > 1 && first_page < 39,
            "pagedown should jump about a viewport-height, got {first_page}"
        );

        window.press("pagedown", cx);
        assert_eq!(
            view.read(cx).launcher().selected(),
            first_page * 2,
            "second pagedown advances by the same page"
        );

        window.press("pageup", cx);
        assert_eq!(view.read(cx).launcher().selected(), first_page);

        window.press("end", cx);
        assert_eq!(view.read(cx).launcher().selected(), 39);

        window.press("home", cx);
        assert_eq!(view.read(cx).launcher().selected(), 0);

        // Jumping to the end also scrolls the selected row into view.
        window.press("end", cx);
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        let row = window.try_find("result-39").expect("last row");
        assert!(
            row.visible(),
            "last row should be in view: {:?}",
            row.bounds()
        );
    })
    .unwrap();
}

#[gpui::test]
fn arrow_key_reversal_during_a_scroll_animation_keeps_the_selection_visible(
    cx: &mut TestAppContext,
) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_many_apps(40), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        // Settle scrolled to row 30 (at the bottom edge of the viewport).
        for _ in 0..30 {
            window.press("down", cx);
            window.render_frame(cx);
        }
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        assert_eq!(view.read(cx).launcher().selected(), 30);

        // Start scrolling one row further down, then reverse back up, all
        // before any animation frames run. The viewport fits about nine
        // rows, so after nine ups the selection is back inside the lagging
        // (not yet scrolled) viewport -- but above the in-flight scroll
        // destination. Checking visibility against the current position
        // alone would leave the settled view scrolled past the selection.
        window.press("down", cx);
        for _ in 0..9 {
            window.press("up", cx);
        }
        assert_eq!(view.read(cx).launcher().selected(), 22);

        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }

        let viewport = window.find("results-scroll").bounds();
        let row = window.try_find("result-22").expect("selected row");
        assert!(
            row.visible(),
            "selected row should be scrolled into view, bounds: {:?}",
            row.bounds()
        );
        assert!(
            row.bounds().top() >= viewport.top() - px(1.)
                && row.bounds().bottom() <= viewport.bottom() + px(1.),
            "selected row {:?} should lie inside the results viewport {:?}",
            row.bounds(),
            viewport
        );
    })
    .unwrap();
}

#[gpui::test]
fn wheel_scrolling_animates_and_settles(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_many_apps(24), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);

        let before = window.find("result-0").bounds().origin.y;
        window.scroll(
            "results-scroll",
            ScrollDelta::Pixels(point(px(0.), px(-160.))),
            cx,
        );

        // One frame in, the list is on its way but has not jumped the
        // full wheel delta yet.
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        let mid = window.find("result-0").bounds().origin.y;
        assert!(
            mid < before,
            "wheel starts moving the list up right away: {mid:?} vs {before:?}"
        );
        assert!(
            mid > before - px(160.),
            "wheel does not jump the full delta in one frame: {mid:?} vs {before:?}"
        );

        // Given enough frames the animation settles on the full delta,
        // without moving the keyboard selection.
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        let after = window.find("result-0").bounds().origin.y;
        assert!(
            (before - after - px(160.)).abs() < px(1.5),
            "wheel settles at the full delta: {after:?} vs {before:?}"
        );
        assert_eq!(view.read(cx).launcher().selected(), 0);
    })
    .unwrap();
}

fn file_entry(path: &str, name: &str, is_dir: bool, id: &str) -> Arc<EntryMeta> {
    Arc::new(EntryMeta {
        item_id: id.into(),
        display: path.to_owned(),
        name: name.to_owned(),
        is_dir,
        mtime: 0,
        indexed_at: 0,
    })
}

fn launcher_with_files() -> Launcher {
    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Files);
    launcher.set_file_entries(vec![
        file_entry(r"C:\work\Projects", "Projects", true, "dir"),
        file_entry(r"C:\work\shot.png", "shot.png", false, "png"),
    ]);
    launcher.set_rows(vec![ResultRow::File(0), ResultRow::File(1)]);
    launcher
}

#[gpui::test]
fn files_mode_shows_chips_columns_and_footer(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, _view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_files(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // The name shares the width instead of staying at a fixed 260px.
        assert!(window.find("file-name-0").bounds().size.width > px(260.));
        assert!(window.try_find("file-filter-All").is_some());
        assert!(window.try_find("file-filter-Images").is_some());
        assert!(window.try_find("file-0").is_some());
        assert!(window.try_find("footer-reveal").is_some());
        assert!(window.try_find("footer-next-filter").is_some());
        assert!(window.try_find("footer-prev-filter").is_some());
        assert!(window.try_find("footer-files").is_none());
    })
    .unwrap();
}

#[gpui::test]
fn no_match_hint_waits_for_typing_to_settle(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Files);
    launcher.set_rows(Vec::new());
    launcher.set_file_entries(Vec::new());

    let (handle, view) = open_window(cx, Some(size(px(1024.), px(600.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.apply_action(AppAction::QueryChanged("nothing".to_owned()), window, cx);
        });
        window.render_frame(cx);

        assert!(window.try_find("empty-files-waiting").is_some());
        assert!(window.try_find("empty-files-no-match").is_none());
    })
    .unwrap();

    // Past the empty-hint delay; the virtual clock only moves on request.
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.try_find("empty-files-waiting").is_none());
        assert!(window.try_find("empty-files-no-match").is_some());
    })
    .unwrap();
}

#[gpui::test]
fn clipboard_delete_button_and_key_remove_the_selected_entry(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_clipboard_entries(vec![
        pirsa::app::ClipboardEntry::new("first".to_owned(), 0),
        pirsa::app::ClipboardEntry::new("second".to_owned(), 0),
    ]);
    launcher.set_mode(LauncherMode::Clipboard);
    launcher.set_rows(vec![ResultRow::Clipboard(0), ResultRow::Clipboard(1)]);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // The search input is focused: Delete must still delete the entry,
        // not edit the query text.
        window.press("delete", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx)
                .launcher()
                .clipboard()
                .entries()
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>(),
            ["second"]
        );

        window.click("footer-delete-clipboard", cx);
        window.render_frame(cx);
        assert!(view.read(cx).launcher().clipboard().entries().is_empty());
    })
    .unwrap();
}
#[gpui::test]
fn alt_j_toggles_clipboard_mode_and_renders_entries(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_clipboard_entries(vec![
        pirsa::app::ClipboardEntry::new("first copied text".to_owned(), 0),
        pirsa::app::ClipboardEntry::new("second copied text".to_owned(), 0),
    ]);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("alt-j", cx);
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Clipboard);
        window.render_frame(cx);
        window.bounds_changed(cx);
        // Clipboard reuses the search window size.
        assert_eq!(window.viewport_size(), size(px(780.), px(480.)));
        assert!(window.try_find("clipboard-0").is_some());
        assert!(window.try_find("clipboard-1").is_some());
        assert!(window.try_find("footer-delete-clipboard").is_some());

        window.press("alt-j", cx);
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Search);
    })
    .unwrap();
}

#[gpui::test]
fn clipboard_mode_shows_empty_history_state(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Clipboard);
    launcher.set_rows(Vec::new());
    // The library under test loads the real history file (no cfg(test)
    // there), so start from empty explicitly.
    launcher.set_clipboard_entries(Vec::new());

    let (handle, _view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        // Under parallel test load the observed frame can lag a render;
        // re-render a bounded number of times until the snapshot lands.
        let mut found = false;
        for _ in 0..20 {
            window.render_frame(cx);
            if window.try_find("empty-clipboard-idle").is_some() {
                found = true;
                break;
            }
        }
        assert!(found, "empty clipboard state is rendered");
    })
    .unwrap();
}

#[gpui::test]
fn long_file_lists_render_only_the_visible_window(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_mode(LauncherMode::Files);
    launcher.set_file_entries(
        (0..200)
            .map(|index| {
                file_entry(
                    &format!(r"C:\work\file{index}.txt"),
                    &format!("file{index}.txt"),
                    false,
                    &format!("file{index}"),
                )
            })
            .collect(),
    );
    launcher.set_rows((0..200).map(ResultRow::File).collect());

    let (handle, view) = open_window(cx, Some(size(px(1024.), px(600.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);

        // Only the first windowful (plus overscan) is in the tree.
        assert!(window.try_find("file-0").is_some());
        assert!(window.try_find("file-199").is_none());

        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        for _ in 0..60 {
            window.press("down", cx);
            window.render_frame(cx);
        }
        assert_eq!(view.read(cx).launcher().selected(), 60);

        // The scroll into view animates over frames; drive the test
        // window's frame loop until it settles.
        for _ in 0..40 {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        }
        assert!(
            window.try_find("file-60").is_some(),
            "the selected row scrolls into the rendered window"
        );
        assert!(window.try_find("file-0").is_none());
    })
    .unwrap();
}

#[gpui::test]
fn ctrl_w_e_cycles_the_file_filter_in_the_view(cx: &mut TestAppContext) {
    cx.update(init);
    cx.update(|cx| pirsa_gpui::bind_configured_keys(&Settings::default(), cx));

    let (handle, view) = open_window(cx, Some(size(px(1024.), px(600.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_files(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("ctrl-w", cx);
        assert_eq!(
            view.read(cx).launcher().file_search().filter(),
            pirsa::app::FileFilter::Folders
        );

        window.press("ctrl-e", cx);
        assert_eq!(
            view.read(cx).launcher().file_search().filter(),
            pirsa::app::FileFilter::All
        );
    })
    .unwrap();
}

#[gpui::test]
fn alt_l_opens_file_mode_without_toggling(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("alt-l", cx);
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Files);
        window.render_frame(cx);
        window.bounds_changed(cx);
        assert_eq!(window.viewport_size(), size(px(1280.), px(600.)));

        // Alt+L is enter-only: pressing it again in Files mode stays put.
        window.press("alt-l", cx);
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Files);
        window.render_frame(cx);
        window.bounds_changed(cx);
        assert_eq!(window.viewport_size(), size(px(1280.), px(600.)));
    })
    .unwrap();
}

#[gpui::test]
fn ctrl_digit_launches_the_numbered_row(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.set_clipboard_entries(vec![
        pirsa::app::ClipboardEntry::new("first copied text".to_owned(), 0),
        pirsa::app::ClipboardEntry::new("second copied text".to_owned(), 0),
    ]);

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        window.press("alt-j", cx);
        assert_eq!(view.read(cx).launcher().mode(), LauncherMode::Clipboard);

        // Ctrl+2 activates the second row (copy + hide) directly.
        window.press("ctrl-2", cx);
        assert!(!view.read(cx).launcher().visible());
    })
    .unwrap();
}

#[gpui::test]
fn rebinding_keys_takes_effect_without_restart(cx: &mut TestAppContext) {
    cx.update(init);
    cx.update(|cx| pirsa_gpui::bind_configured_keys(&Settings::default(), cx));

    let (handle, view) = open_window(cx, Some(size(px(780.), px(480.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_files(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);

        // Default NextFileFilter is Ctrl+W.
        window.press("ctrl-w", cx);
        assert_eq!(
            view.read(cx).launcher().file_search().filter(),
            pirsa::app::FileFilter::Folders
        );

        // Rebind to Ctrl+N (as a settings edit now does immediately):
        // the new chord works and the old one stops.
        let mut settings = Settings::default();
        settings.set_binding(
            pirsa_config::BindingAction::NextFileFilter,
            pirsa_config::KeyChord::new("N").with_ctrl(),
        );
        pirsa_gpui::rebind_all_keys(&settings, cx);

        window.press("ctrl-w", cx);
        assert_eq!(
            view.read(cx).launcher().file_search().filter(),
            pirsa::app::FileFilter::Folders
        );

        window.press("ctrl-n", cx);
        assert_eq!(
            view.read(cx).launcher().file_search().filter(),
            pirsa::app::FileFilter::Documents
        );
    })
    .unwrap();
}
