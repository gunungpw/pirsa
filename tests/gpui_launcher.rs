mod common;

use common::open_window;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext, px, size};

use pirsa::app::{AppAction, Launcher, LauncherMode};
use pirsa::gpui::{LauncherView, init};
use pirsa_calc::{CalcKind, CalcResult};
use pirsa_config::settings::Settings;
use pirsa_core::{AppEntry, LaunchTarget, ResultRow};

fn launcher_with_apps() -> Launcher {
    let mut launcher = Launcher::empty(Settings::default());
    launcher.apps = vec![
        AppEntry::new(
            "Notepad".to_owned(),
            "Start Menu".to_owned(),
            LaunchTarget::Shell("test:notepad".to_owned()),
        ),
        AppEntry::new(
            "Calculator".to_owned(),
            "Apps folder".to_owned(),
            LaunchTarget::Shell("test:calculator".to_owned()),
        ),
    ];
    launcher.rows = vec![ResultRow::App(0), ResultRow::App(1)];
    launcher
}

fn calc_result() -> CalcResult {
    CalcResult {
        kind: CalcKind::Math,
        expression: "2 + 2".to_owned(),
        expression_spans: Vec::new(),
        primary: "4".to_owned(),
        detail: String::new(),
        copy_text: "4".to_owned(),
    }
}

#[gpui_kit::test]
fn renders_app_rows_and_filters_by_query(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.try_find("search").is_some());
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_some());

        view.update(cx, |view, cx| {
            view.apply_action(AppAction::QueryChanged("note".to_owned()), window, cx);
        });
        window.render_frame(cx);

        assert_eq!(view.read(cx).launcher.query, "note");
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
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
        assert_eq!(view.read(cx).launcher.selected, 1);

        window.press("up", cx);
        assert_eq!(view.read(cx).launcher.selected, 0);
    })
    .unwrap();
}

#[gpui_kit::test]
fn activating_a_calculator_result_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.mode = LauncherMode::Calculator;
    launcher.query = "2 + 2".to_owned();
    launcher.calc = Some(calc_result());

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.apply_action(AppAction::ActivateSelected, window, cx);
        });
        assert!(
            !view.read(cx).launcher.visible,
            "copy should hide the launcher"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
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
        assert!(!view.read(cx).launcher.visible);
    })
    .unwrap();
}

#[gpui_kit::test]
fn calculator_renders_result_and_history(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.mode = LauncherMode::Calculator;
    launcher.query = "2 + 2".to_owned();
    launcher.calc = Some(calc_result());
    launcher.calculator_history = vec![calc_result()];

    let (handle, _view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("calc-result").is_some());
        assert!(window.try_find("history-0").is_some());
        assert!(window.try_find("calc-tag-Expression").is_some());
        assert!(window.try_find("calc-tag-Result").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn typing_updates_the_query(cx: &mut TestAppContext) {
    cx.update(init);

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher_with_apps(), window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let input_focus = view.read(cx).input_focus(cx);
        window.focus(&input_focus, cx);
        window.input("note", cx);
    })
    .unwrap();

    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).launcher.query, "note");
        window.render_frame(cx);
        assert!(window.try_find("result-0").is_some());
        assert!(window.try_find("result-1").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_the_result_card_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.mode = LauncherMode::Calculator;
    launcher.calc = Some(calc_result());

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("calc-result", cx);
        assert!(!view.read(cx).launcher.visible);
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_history_copies_and_hides(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.mode = LauncherMode::Calculator;
    launcher.calc = Some(calc_result());
    launcher.calculator_history = vec![calc_result()];

    let (handle, view) = open_window(cx, Some(size(px(820.), px(540.))), |window, cx| {
        cx.new(|cx| LauncherView::with_launcher(launcher, window, cx))
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("history-0", cx);
        assert!(!view.read(cx).launcher.visible);
    })
    .unwrap();
}

#[gpui_kit::test]
fn highlighted_expression_spans_render(cx: &mut TestAppContext) {
    cx.update(init);

    let mut launcher = launcher_with_apps();
    launcher.mode = LauncherMode::Calculator;
    let mut result = calc_result();
    result.expression = "2 inch + 3 foot".to_owned();
    result.expression_spans = vec![
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Value,
            text: "2".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Text,
            text: " ".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Unit,
            text: "inch".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Operator,
            text: " + ".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Value,
            text: "3".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Text,
            text: " ".to_owned(),
        },
        pirsa_calc::CalcSpan {
            kind: pirsa_calc::CalcSpanKind::Unit,
            text: "foot".to_owned(),
        },
    ];
    launcher.calc = Some(result);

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
