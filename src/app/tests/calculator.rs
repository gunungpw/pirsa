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

/// Asserts a state-only transition emits no side effects.
#[track_caller]
fn assert_no_effects(task: Task) {
    let effects = task.into_effects();
    assert!(
        effects.is_empty(),
        "expected no effects, got [{}]",
        effects
            .iter()
            .map(effect_kind)
            .collect::<Vec<_>>()
            .join(", ")
    );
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
fn the_calculator_hotkey_toggles_modes() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ToggleCalculator)),
        &["FocusInput"],
    );

    assert_eq!(launcher.mode, Mode::Calculator);
    assert!(launcher.calculator.engine.is_some());

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ToggleCalculator)),
        &["FocusInput"],
    );

    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn calculator_copies_are_suppressed_as_own_writes() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());
    assert_no_effects(launcher.change_query("2 + 2".to_owned()));

    // Copying the result records the own-write pair like entry copies do.
    assert_has_effects(launcher.copy_calc(), &["Clipboard", "Perform"]);
    assert_eq!(launcher.clipboard.own_write.as_deref(), Some("4"));
    launcher.record_clipboard_own_write(7);
    launcher.record_clipboard("4".to_owned(), 7);

    assert!(launcher.clipboard.entries.is_empty());
}

#[test]
fn calculator_mode_uses_native_fend_results() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2 + 2".to_owned()));
    assert_eq!(launcher.calculator.result.as_ref().unwrap().primary, "4");

    assert_no_effects(launcher.change_query("1 inch".to_owned()));
    assert_eq!(
        launcher.calculator.result.as_ref().unwrap().primary,
        "1 inch"
    );

    assert_no_effects(launcher.change_query("log(100)".to_owned()));
    assert_eq!(launcher.calculator.result.as_ref().unwrap().primary, "2");

    assert_no_effects(launcher.change_query("2 / 0".to_owned()));
    assert!(launcher.calculator.result.is_none());
    assert!(launcher.calculator.error.is_some());
}

#[test]
fn typing_does_not_fill_calculator_history() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2".to_owned()));
    assert_no_effects(launcher.change_query("2 +".to_owned()));
    assert_no_effects(launcher.change_query("2 + 2".to_owned()));

    assert!(
        launcher.calculator.history.is_empty(),
        "partial expressions must not appear in history"
    );
}

#[test]
fn calculator_uses_the_typed_expression() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2 inch + 3 ft".to_owned()));

    assert_eq!(
        launcher
            .calculator
            .result
            .as_ref()
            .map(|calc| calc.expression.as_str()),
        Some("2 inch + 3 ft")
    );
    assert_eq!(
        launcher
            .calculator
            .result
            .as_ref()
            .map(|calc| calc.primary.as_str()),
        Some("38 inches")
    );
}

#[test]
fn history_stores_the_typed_expression() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2 inch + 3 ft".to_owned()));
    assert_has_effects(launcher.copy_calc(), &["Clipboard", "Perform"]);

    assert_eq!(
        launcher
            .calculator
            .history
            .first()
            .map(|calc| calc.expression.as_str()),
        Some("2 inch + 3 ft"),
        "history should keep the expression as typed"
    );
}

#[test]
fn copying_a_calculation_adds_it_to_history() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2 + 2".to_owned()));
    assert_has_effects(launcher.copy_calc(), &["Clipboard", "Perform"]);

    assert_eq!(
        launcher
            .calculator
            .history
            .first()
            .map(|calc| (calc.expression.as_str(), calc.primary.as_str())),
        Some(("2 + 2", "4"))
    );
    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn calculator_history_navigation_walks_entries_and_back_to_live() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    for query in ["1 + 1", "2 + 2"] {
        assert_no_effects(launcher.change_query(query.to_owned()));
        assert_has_effects(launcher.copy_calc(), &["Clipboard"]);
        launcher.mode = Mode::Calculator;
    }
    assert_eq!(launcher.calculator.history.len(), 2);
    assert_eq!(launcher.calculator.history_selected, None);

    // Down (+1) walks live -> newest -> oldest, clamped at the oldest.
    launcher.navigate_calc_history(1);
    assert_eq!(launcher.calculator.history_selected, Some(0));
    launcher.navigate_calc_history(1);
    assert_eq!(launcher.calculator.history_selected, Some(1));
    launcher.navigate_calc_history(1);
    assert_eq!(
        launcher.calculator.history_selected,
        Some(1),
        "clamped at the oldest"
    );

    // Up (-1) walks back toward the live result.
    launcher.navigate_calc_history(-1);
    assert_eq!(launcher.calculator.history_selected, Some(0));
    launcher.navigate_calc_history(-1);
    assert_eq!(
        launcher.calculator.history_selected, None,
        "up past the newest returns to the live result"
    );
    launcher.navigate_calc_history(-1);
    assert_eq!(launcher.calculator.history_selected, None);

    // Typing a new expression clears the selection.
    launcher.navigate_calc_history(1);
    assert_eq!(launcher.calculator.history_selected, Some(0));
    assert_no_effects(launcher.change_query("9".to_owned()));
    assert_eq!(launcher.calculator.history_selected, None);
}

#[test]
fn closing_calculator_mode_remembers_the_last_result() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("1 inch to cm".to_owned()));
    assert_has_effects(launcher.update(Message::Ui(AppAction::Hide)), &["Perform"]);

    assert_eq!(
        launcher
            .calculator
            .history
            .first()
            .map(|calc| (calc.expression.as_str(), calc.primary.as_str())),
        Some(("1 inch to cm", "2.54 cm"))
    );
}

#[test]
fn the_same_calculation_is_not_duplicated() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());

    assert_no_effects(launcher.change_query("2 + 2".to_owned()));
    assert_has_effects(launcher.copy_calc(), &["Clipboard", "Perform"]);

    launcher.mode = Mode::Calculator;
    assert_no_effects(launcher.change_query("2 + 2".to_owned()));
    assert_has_effects(launcher.copy_calc(), &["Clipboard"]);

    assert_eq!(launcher.calculator.history.len(), 1);
}

#[test]
fn calculator_history_loads_from_disk_on_construction() {
    let path = unique_temp_path("pirsa-test-calculator-restart");
    let entries = vec![
        CalcResult {
            expression: "1 inch to cm".to_owned(),
            primary: "2.54 cm".to_owned(),
        },
        CalcResult {
            expression: "2 + 2".to_owned(),
            primary: "4".to_owned(),
        },
    ];
    calculator::save_calculator_to(&path, &entries).unwrap();

    let launcher = Launcher::bare(
        Settings::default(),
        SearchScope::default(),
        BareIndex::detached(),
        true,
        false,
        PersistPaths {
            config: Some(unique_temp_path("pirsa-test-settings")),
            clipboard: Some(unique_temp_path("pirsa-test-clipboard")),
            calculator: Some(path.clone()),
        },
    );

    assert!(launcher.calculator.loaded);
    assert_eq!(launcher.calculator.history, entries);
    let _ = std::fs::remove_file(path);
}

#[test]
fn calculator_history_merges_boot_load_behind_newer_entries() {
    let mut launcher = launcher_with_results(0);
    launcher.calculator.loaded = false;
    launcher.mode = Mode::Calculator;
    launcher.calculator.engine = Some(Calculator::new());
    assert_no_effects(launcher.change_query("3 + 3".to_owned()));

    let deferred = launcher.remember_calc().into_effects();
    assert!(
        deferred.is_empty(),
        "saving before the boot load lands would overwrite older history"
    );
    assert!(launcher.calculator.pending_save);

    let effects = launcher
        .apply_loaded_calculator_history(vec![
            CalcResult {
                expression: "3 + 3".to_owned(),
                primary: "6".to_owned(),
            },
            CalcResult {
                expression: "2 + 2".to_owned(),
                primary: "4".to_owned(),
            },
        ])
        .into_effects();

    assert!(launcher.calculator.loaded);
    assert!(!launcher.calculator.pending_save);
    assert_eq!(
        launcher
            .calculator
            .history
            .iter()
            .map(|calc| calc.expression.as_str())
            .collect::<Vec<_>>(),
        vec!["3 + 3", "2 + 2"],
        "newer calculations stay ahead of loaded entries with no duplicates"
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "the deferred save runs once the load has merged"
    );
    assert!(launcher.calculator_persist.in_flight.is_some());
}

#[test]
fn clearing_calculator_history_persists_empty_history() {
    let mut launcher = launcher_with_results(0);
    launcher.calculator.history = vec![CalcResult {
        expression: "2 + 2".to_owned(),
        primary: "4".to_owned(),
    }];

    let effects = launcher
        .update(Message::Settings(SettingsAction::ClearCalculatorHistory))
        .into_effects();

    assert!(launcher.calculator.history.is_empty());
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_)))
    );
    assert!(launcher.calculator_persist.in_flight.is_some());
}

#[test]
fn clearing_calculator_history_before_load_discards_old_file_entries() {
    let mut launcher = launcher_with_results(0);
    launcher.calculator.loaded = false;
    launcher.calculator.history = vec![CalcResult {
        expression: "2 + 2".to_owned(),
        primary: "4".to_owned(),
    }];

    assert!(
        launcher
            .clear_calculator_history()
            .into_effects()
            .is_empty()
    );
    let effects = launcher
        .apply_loaded_calculator_history(vec![CalcResult {
            expression: "1 + 1".to_owned(),
            primary: "2".to_owned(),
        }])
        .into_effects();

    assert!(launcher.calculator.history.is_empty());
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "clearing writes the empty list once the load has landed"
    );
}

#[test]
fn global_calculator_request_opens_calculator_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenCalculator)),
        &["FocusInput"],
    );

    assert!(launcher.visible);
    assert_eq!(launcher.mode, Mode::Calculator);
}

#[test]
fn global_calculator_request_does_not_toggle_out_of_the_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenCalculator)),
        &["FocusInput"],
    );

    assert_eq!(launcher.mode, Mode::Calculator);
}

#[test]
fn calculator_binding_change_registers_then_persists() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    // Recording a new global chord asks the shell to register it; the
    // stored binding stays on the old chord until the shell confirms.
    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::BindingRecorded(
            KeyChord::new("C").with_alt(),
        ))),
        &["RegisterHotkey"],
    );
    assert_eq!(
        launcher.settings_ui.hotkey_pending,
        Some((BindingAction::Calculator, KeyChord::new("C").with_alt()))
    );
    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );

    assert_has_effects(
        launcher.update(Message::HotkeyChangeFinished {
            action: BindingAction::Calculator,
            chord: KeyChord::new("C").with_alt(),
            status: HotkeyStatus::Ready,
        }),
        &["Perform"],
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+C".to_owned())
    );
}
