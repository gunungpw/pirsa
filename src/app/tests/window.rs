//! Headless tests for the launcher state machine.

use crate::app::*;

/// Short effect-variant name for assertion messages (`Effect` has no `Debug`).
fn effect_kind(effect: &Effect) -> &'static str {
    match effect {
        Effect::Exit => "Exit",
        Effect::Clipboard(_) => "Clipboard",
        Effect::OpenLauncherWindow { .. } => "OpenLauncherWindow",
        Effect::OpenSettingsWindow { .. } => "OpenSettingsWindow",
        Effect::CloseWindow(_) => "CloseWindow",
        Effect::FocusWindow(_) => "FocusWindow",
        Effect::SetWindowMode(..) => "SetWindowMode",
        Effect::FocusInput => "FocusInput",
        Effect::RegisterHotkey { .. } => "RegisterHotkey",
        Effect::Perform(_) => "Perform",
    }
}

/// Asserts a task emits at least one effect of every named kind.
#[track_caller]
fn assert_has_effects(task: Task, expected: &[&str]) {
    let effects = task.into_effects();
    for wanted in expected {
        assert!(
            effects.iter().any(|effect| effect_kind(effect) == *wanted),
            "expected a {wanted} effect, got [{}]",
            effects
                .iter()
                .map(effect_kind)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
}

fn launcher_with_results(count: usize) -> Launcher {
    let mut launcher = Launcher::bare(
        Settings::default(),
        SearchScope::default(),
        BareIndex::detached(),
        true,
        false,
        PersistPaths {
            config: Some(unique_temp_path("pirsa-test-settings")),
            clipboard: Some(unique_temp_path("pirsa-test-clipboard")),
            calculator: Some(unique_temp_path("pirsa-test-calculator")),
        },
    );
    launcher.rows = (0..count).map(ResultRow::App).collect();
    launcher
}

#[test]
fn quit_exits_immediately_when_nothing_is_pending() {
    let mut launcher = launcher_with_results(0);

    let effects = launcher.update(Message::Ui(AppAction::Quit)).into_effects();

    assert!(effects.iter().any(|effect| matches!(effect, Effect::Exit)));
    assert_eq!(launcher.quit_state, QuitState::Exiting);
}

#[test]
fn quit_waits_for_pending_settings_write_before_exit() {
    let mut launcher = launcher_with_results(0);
    let effects = launcher
        .update(Message::Settings(SettingsAction::ThemeChanged(
            ThemeChoice::Nord,
        )))
        .into_effects();
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "the settings change starts an async write"
    );
    let generation = launcher
        .settings_persist
        .in_flight
        .expect("settings write is in flight");

    let quit = launcher.update(Message::Ui(AppAction::Quit)).into_effects();
    assert!(
        !quit.iter().any(|effect| matches!(effect, Effect::Exit)),
        "quit must wait for the in-flight write"
    );
    assert_eq!(launcher.quit_state, QuitState::DrainingWrites);

    // A second quit request while draining is a no-op.
    assert!(
        launcher
            .update(Message::Ui(AppAction::Quit))
            .into_effects()
            .is_empty()
    );

    let done = launcher
        .update(Message::SettingsPersistComplete {
            generation,
            result: Ok(()),
        })
        .into_effects();
    assert!(
        done.iter().any(|effect| matches!(effect, Effect::Exit)),
        "the exit is emitted once the write has drained"
    );
    assert_eq!(launcher.quit_state, QuitState::Exiting);

    // Exit is emitted only once.
    assert!(
        launcher
            .update(Message::Ui(AppAction::Quit))
            .into_effects()
            .is_empty()
    );
}

#[test]
fn quit_waits_for_pending_calculator_write_before_exit() {
    let mut launcher = launcher_with_results(0);
    launcher.calculator.history = vec![CalcResult {
        expression: "2 + 2".to_owned(),
        primary: "4".to_owned(),
    }];
    assert_has_effects(launcher.clear_calculator_history(), &["Perform"]);
    let generation = launcher
        .calculator_persist
        .in_flight
        .expect("calculator write is in flight");

    let quit = launcher.update(Message::Ui(AppAction::Quit)).into_effects();
    assert!(
        !quit.iter().any(|effect| matches!(effect, Effect::Exit)),
        "quit must wait for the in-flight calculator write"
    );
    assert_eq!(launcher.quit_state, QuitState::DrainingWrites);

    let done = launcher
        .update(Message::CalculatorPersistComplete {
            generation,
            result: Ok(()),
        })
        .into_effects();
    assert!(
        done.iter().any(|effect| matches!(effect, Effect::Exit)),
        "the exit is emitted once the calculator write has drained"
    );
    assert_eq!(launcher.quit_state, QuitState::Exiting);
}

#[test]
fn quit_waits_for_index_shutdown_before_exit() {
    let mut launcher = launcher_with_results(0);
    launcher.quit_state = QuitState::DrainingIndex;

    assert!(
        launcher
            .update(Message::IndexShutdownComplete)
            .into_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Exit))
    );
    assert_eq!(launcher.quit_state, QuitState::Exiting);
}
