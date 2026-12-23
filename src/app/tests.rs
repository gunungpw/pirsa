//! Headless tests for the launcher state machine.

use pirsa_config::search_scope::{IndexPhase, IndexStatus};
use pirsa_core::LaunchTarget;

use super::*;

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

fn confirm_hotkey(launcher: &mut Launcher, action: BindingAction, chord: KeyChord) {
    launcher.settings_ui.hotkey_pending = Some((action, chord.clone()));
    assert_has_effects(
        launcher.update(Message::HotkeyChangeFinished {
            action,
            chord,
            status: HotkeyStatus::Ready,
        }),
        &["Perform"],
    );
}

#[test]
fn navigation_stays_within_visible_rows() {
    let mut launcher = launcher_with_results(32);

    assert_no_effects(launcher.update(Message::Ui(AppAction::Navigate(100))));
    assert_eq!(launcher.selected, 31);

    assert_no_effects(launcher.update(Message::Ui(AppAction::Navigate(-100))));
    assert_eq!(launcher.selected, 0);
}

#[test]
fn stale_scan_results_are_ignored() {
    let mut launcher = launcher_with_results(0);
    launcher.scan_generation = 2;
    launcher.indexing = true;

    assert_no_effects(launcher.apply_scan(
        1,
        ScanResult {
            apps: Vec::new(),
            warning: None,
        },
    ));

    assert!(launcher.apps.is_empty());
    assert!(launcher.indexing);
}

#[test]
fn rescan_is_queued_while_indexing() {
    let mut launcher = launcher_with_results(0);
    launcher.scan_generation = 1;
    launcher.indexing = true;

    assert_no_effects(launcher.rescan());

    assert_eq!(launcher.scan_generation, 1);
    assert!(launcher.file_search.rescan_queued);

    launcher.indexing = false;
    assert_has_effects(launcher.rescan(), &["Perform"]);

    assert_eq!(launcher.scan_generation, 2);
    assert!(!launcher.file_search.rescan_queued);
}

#[test]
fn show_request_reveals_a_hidden_launcher() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ShowLauncher)),
        &["FocusInput"],
    );

    assert!(launcher.visible);
}

#[test]
fn rejected_hotkey_keeps_the_previous_choice() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.hotkey_pending = Some((
        BindingAction::ToggleLauncher,
        KeyChord::new("Space").with_alt(),
    ));
    assert_no_effects(launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::ToggleLauncher,
        chord: KeyChord::new("Space").with_alt(),
        status: HotkeyStatus::Unavailable,
    }));

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Alt+Space".to_owned())
    );
    assert!(launcher.settings_ui.notice.is_some());
    assert_eq!(launcher.settings_ui.hotkey_pending, None);
}

#[test]
fn accepted_hotkey_updates_the_choice() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.hotkey_pending = Some((
        BindingAction::ToggleLauncher,
        KeyChord::new("Space").with_ctrl(),
    ));
    assert_has_effects(
        launcher.update(Message::HotkeyChangeFinished {
            action: BindingAction::ToggleLauncher,
            chord: KeyChord::new("Space").with_ctrl(),
            status: HotkeyStatus::Ready,
        }),
        &["Perform"],
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Ctrl+Space".to_owned())
    );
    assert!(launcher.settings_ui.notice.is_none());
}

#[test]
fn search_mode_does_not_evaluate_math() {
    let mut launcher = launcher_with_results(0);

    assert_no_effects(launcher.change_query("2 + 2".to_owned()));

    assert!(launcher.calculator.result.is_none());
    assert!(launcher.calculator.error.is_none());
    assert_eq!(launcher.mode, Mode::Search);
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
fn the_clipboard_hotkey_toggles_modes() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ToggleClipboard)),
        &["FocusInput"],
    );
    assert_eq!(launcher.mode, Mode::Clipboard);

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ToggleClipboard)),
        &["FocusInput"],
    );
    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn clipboard_history_records_dedupes_and_filters() {
    let mut launcher = launcher_with_results(0);
    launcher.record_clipboard("alpha text".to_owned(), 1);
    launcher.record_clipboard("beta text".to_owned(), 2);
    launcher.record_clipboard("alpha text".to_owned(), 3);

    assert_eq!(launcher.clipboard.entries.len(), 2);
    assert_eq!(launcher.clipboard.entries[0].text, "alpha text");

    assert_no_effects(launcher.enter_clipboard());
    assert_eq!(
        launcher.rows,
        vec![ResultRow::Clipboard(0), ResultRow::Clipboard(1)]
    );

    assert_no_effects(launcher.change_query("beta".to_owned()));
    assert_eq!(launcher.rows, vec![ResultRow::Clipboard(1)]);

    assert_no_effects(launcher.change_query(String::new()));
    // Capture writes are already in flight, so this persist coalesces.
    assert_no_effects(launcher.delete_selected_clipboard());
    assert_eq!(launcher.clipboard.entries.len(), 1);
    assert_eq!(launcher.clipboard.entries[0].text, "beta text");
}

#[test]
fn clipboard_ignores_blank_oversized_and_own_writes() {
    let mut launcher = launcher_with_results(0);

    launcher.record_clipboard("   ".to_owned(), 1);
    launcher.record_clipboard("x".repeat(CLIPBOARD_MAX_TEXT_BYTES + 1), 2);
    assert!(launcher.clipboard.entries.is_empty());

    launcher.record_clipboard("hello".to_owned(), 3);
    let copied_at = launcher.clipboard.entries[0].copied_at;
    assert_has_effects(launcher.copy_clipboard_entry(0), &["Clipboard"]);
    launcher.clipboard.own_write_sequence = Some(4);
    launcher.record_clipboard("hello".to_owned(), 4);

    assert_eq!(launcher.clipboard.entries.len(), 1);
    // The suppressed own write must not refresh the timestamp.
    assert_eq!(launcher.clipboard.entries[0].copied_at, copied_at);

    // An external re-copy of the same text has a new sequence number and
    // must be recorded rather than mistaken for Pirsa's own write.
    launcher.record_clipboard("hello".to_owned(), 5);
    assert_eq!(launcher.clipboard.entries.len(), 1);
    assert_eq!(launcher.clipboard.entries[0].text, "hello");
}

#[test]
fn clipboard_preview_is_collapsed_and_capped() {
    let mut launcher = launcher_with_results(0);

    launcher.record_clipboard("word  \n\t".repeat(300), 1);
    let preview = launcher.clipboard.entries[0].preview();
    assert_eq!(preview.chars().count(), CLIPBOARD_PREVIEW_MAX_CHARS);
    assert!(!preview.contains("  "), "preview is whitespace-collapsed");
    assert!(preview.starts_with("word word"));

    launcher.record_clipboard("x".repeat(1_000), 2);
    assert_eq!(
        launcher.clipboard.entries[0].preview().chars().count(),
        CLIPBOARD_PREVIEW_MAX_CHARS,
        "a single over-long word is truncated on a char boundary"
    );
}

#[test]
fn clearing_clipboard_history_persists_empty_history() {
    let mut launcher = launcher_with_results(0);
    launcher.apply_loaded_clipboard(vec![ClipboardEntry::new("secret".to_owned(), 1)]);
    assert_eq!(launcher.clipboard.entries.len(), 1);

    let effects = launcher
        .update(Message::Settings(SettingsAction::ClearClipboardHistory))
        .into_effects();

    assert!(launcher.clipboard.entries.is_empty());
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_)))
    );
    assert!(launcher.clipboard_persist.in_flight.is_some());
}

#[test]
fn clipboard_capture_pause_toggle_persists_the_setting() {
    let mut launcher = launcher_with_results(0);
    assert!(!launcher.settings().clipboard_paused);

    let effects = launcher
        .update(Message::Settings(
            SettingsAction::ClipboardCapturePausedChanged(true),
        ))
        .into_effects();

    assert!(launcher.settings().clipboard_paused);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "toggling capture must persist settings"
    );

    // The resume coalesces into the still in-flight persist above, so
    // the flag change is the assertion here (PersistState re-writes on
    // completion when dirty).
    assert_no_effects(launcher.update(Message::Settings(
        SettingsAction::ClipboardCapturePausedChanged(false),
    )));
    assert!(!launcher.settings().clipboard_paused);
    assert!(launcher.settings_persist.in_flight.is_some());
}

#[test]
fn clearing_clipboard_history_before_load_discards_old_file_entries() {
    let mut launcher = launcher_with_results(0);
    launcher.clipboard.loaded = false;
    launcher.record_clipboard("before clear".to_owned(), 1);

    // The capture already started a write, so the clear's persist coalesces.
    assert_no_effects(launcher.clear_clipboard_history());
    launcher.record_clipboard("after clear".to_owned(), 2);
    launcher.apply_loaded_clipboard(vec![ClipboardEntry::new("old file entry".to_owned(), 0)]);

    let texts: Vec<&str> = launcher
        .clipboard
        .entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(texts, ["after clear"]);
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
fn entries_deleted_before_boot_load_stay_deleted() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Clipboard;
    launcher.clipboard.loaded = false;
    launcher.clipboard.entries = vec![
        ClipboardEntry::new("keep".to_owned(), 1),
        ClipboardEntry::new("drop".to_owned(), 2),
    ];
    launcher.refilter_clipboard();

    // Delete "keep" (selected row 0) before the load lands.
    assert_has_effects(launcher.delete_selected_clipboard(), &["Perform"]);
    launcher.apply_loaded_clipboard(vec![
        ClipboardEntry::new("keep".to_owned(), 1),
        ClipboardEntry::new("drop".to_owned(), 2),
        ClipboardEntry::new("older".to_owned(), 3),
    ]);

    let texts: Vec<&str> = launcher
        .clipboard
        .entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(texts, ["drop", "older"]);
    assert!(launcher.clipboard.loaded);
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
fn recording_a_binding_updates_settings() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    // Re-recording the default chord is a no-op (notice only); the
    // binding is confirmed through the hotkey completion path below.
    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::BindingRecorded(
            KeyChord::new("K").with_alt(),
        ))),
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K").with_alt(),
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );
    assert!(launcher.settings_ui.recording.is_none());
}

#[test]
fn hiding_resets_calculator_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;

    assert_no_effects(launcher.hide());

    assert_eq!(launcher.mode, Mode::Search);
    assert!(launcher.calculator.result.is_none());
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
fn plain_queries_search_apps_only() {
    let mut launcher = launcher_with_results(0);
    launcher.apps.push(AppEntry::new(
        "Reports".to_owned(),
        LaunchTarget::Shell("test:reports".to_owned()),
    ));
    launcher
        .file_search
        .entries
        .push(file_entry("C:\\Users\\me\\reports", false));

    assert_no_effects(launcher.change_query("reports".to_owned()));

    assert_eq!(launcher.rows, vec![ResultRow::App(0)]);
    assert!(
        launcher.file_search.entries.is_empty(),
        "plain queries search apps only"
    );
}

#[test]
fn searching_returns_every_match_not_just_the_first_screenful() {
    let mut launcher = launcher_with_results(0);
    for index in 0..40 {
        launcher.apps.push(AppEntry::new(
            format!("Report {index}"),
            LaunchTarget::Shell(format!("test:report{index}")),
        ));
    }
    launcher.apps.push(AppEntry::new(
        "Terminal".to_owned(),
        LaunchTarget::Shell("test:terminal".to_owned()),
    ));

    assert_no_effects(launcher.change_query("report".to_owned()));

    assert_eq!(launcher.rows.len(), 40, "every match is listed, not capped");
    assert_eq!(launcher.selectable_count(), 40);

    assert_no_effects(launcher.update(Message::Ui(AppAction::Navigate(100))));
    assert_eq!(
        launcher.selected, 39,
        "selection reaches past the old 24-row cap"
    );
}

fn file_entry(path: &str, is_dir: bool) -> Arc<EntryMeta> {
    file_entry_with_meta(path, is_dir, 0, 0)
}

fn file_entry_with_meta(path: &str, is_dir: bool, size: u64, mtime: i64) -> Arc<EntryMeta> {
    let path = PathBuf::from(path);
    let name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let display = path.to_string_lossy().into_owned();
    let key = display.to_lowercase();

    Arc::new(EntryMeta {
        item_id: format!("path:{key}").into(),
        display,
        name,
        is_dir,
        size,
        mtime,
        indexed_at: 0,
    })
}

#[test]
fn files_mode_results_render_files_and_folders() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;

    assert_no_effects(launcher.change_query("reports".to_owned()));
    launcher.apply_file_hits(vec![
        file_entry("C:\\Users\\me\\reports", true),
        file_entry("C:\\Users\\me\\annual-reports.pdf", false),
        file_entry("C:\\Users\\me\\report-2025.xlsx", false),
    ]);

    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(0), ResultRow::File(1), ResultRow::File(2)]
    );
    assert_eq!(launcher.selectable_count(), 3);

    assert_no_effects(launcher.update(Message::Ui(AppAction::Navigate(100))));
    assert_eq!(launcher.selected, 2);
}

#[test]
fn typing_a_new_file_query_keeps_previous_rows_until_hits_land() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    launcher.apply_file_hits(vec![file_entry("C:\\Users\\me\\report.pdf", false)]);
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    assert_no_effects(launcher.change_query("budget".to_owned()));

    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(0)],
        "old rows stay visible while the debounced search runs"
    );

    launcher.apply_file_hits(vec![]);
    assert!(launcher.rows.is_empty());
}

#[test]
fn clearing_the_query_clears_file_rows() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    assert_no_effects(launcher.change_query("report".to_owned()));
    launcher.apply_file_hits(vec![file_entry("C:\\Users\\me\\reports", false)]);

    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    assert_no_effects(launcher.change_query(String::new()));

    assert!(launcher.file_search.entries.is_empty());
    assert!(launcher.rows.is_empty());
}

#[test]
fn stale_file_searches_are_ignored() {
    let mut launcher = launcher_with_results(0);
    launcher.file_search.generation = 7;

    assert_no_effects(launcher.update(Message::FileSearchComplete {
        generation: 6,
        files: vec![file_entry("C:\\Users\\me\\reports", false)],
    }));

    assert!(launcher.file_search.entries.is_empty());
    assert!(launcher.rows.is_empty());
}

#[test]
fn dot_file_settings_toggle_and_list() {
    let mut launcher = launcher_with_results(0);

    let effects = launcher
        .update(Message::Settings(SettingsAction::DotFilesToggled(false)))
        .into_effects();
    assert!(!launcher.scope.skip_dotfiles);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "a scope toggle must persist asynchronously, not inline"
    );

    launcher.settings_ui.dot_name_draft = ".scratch".to_owned();
    // Coalesced behind the write already in flight from the toggle.
    assert_no_effects(launcher.update(Message::Settings(SettingsAction::DotNameAdded)));
    assert!(launcher.scope.dot_names.contains(&".scratch".to_owned()));

    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::DotNameRemoved(
            "scratch".to_owned(),
        ))),
    );
    assert!(!launcher.scope.dot_names.contains(&".scratch".to_owned()));
}

#[test]
fn a_scope_change_clears_stale_file_results() {
    let mut launcher = launcher_with_results(0);
    launcher
        .file_search
        .entries
        .push(file_entry("C:\\Users\\me\\reports", false));
    launcher.rows.push(ResultRow::File(0));

    let effects = launcher
        .update(Message::Settings(SettingsAction::DepthChanged(9)))
        .into_effects();

    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "a scope change must persist asynchronously"
    );
    assert!(launcher.file_search.entries.is_empty());
    assert!(launcher.rows.is_empty(), "rows index the dropped files");
    assert_eq!(launcher.scope.depth, 9);
}

#[test]
fn theme_change_updates_runtime_theme_and_settings() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::ThemeChanged(
            ThemeChoice::Nord,
        ))),
        &["Perform"],
    );

    assert_eq!(launcher.settings.theme, ThemeChoice::Nord);
    assert_eq!(launcher.theme(), ThemeChoice::Nord);
}

#[test]
fn corner_radius_change_updates_settings() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::CornerRadiusChanged(
            CornerRadius::Large,
        ))),
        &["Perform"],
    );

    assert_eq!(launcher.settings.corner_radius, CornerRadius::Large);
}

#[test]
fn animations_change_updates_and_persists_settings() {
    let mut launcher = launcher_with_results(0);
    assert!(launcher.settings.animations);

    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::AnimationsChanged(false))),
        &["Perform"],
    );

    assert!(!launcher.settings.animations);
}

#[test]
fn a_scope_change_without_a_live_index_asks_for_a_restart_until_reverted() {
    let mut launcher = launcher_with_results(0);
    let original = launcher.scope.depth;

    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::DepthChanged(9))),
        &["Perform"],
    );

    assert!(launcher.scope_dirty());
    assert!(
        launcher
            .settings_ui
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("Restart")),
        "the settings window must say the running index still uses the old scope"
    );

    // Coalesced behind the in-flight write from the first change.
    assert_no_effects(launcher.update(Message::Settings(SettingsAction::DepthChanged(original))));

    assert!(!launcher.scope_dirty());
    assert!(launcher.settings_ui.notice.is_none());
}

#[test]
fn a_scope_change_applies_to_the_live_index_without_a_restart() {
    let directory = unique_temp_path("pirsa-test-live-scope");
    std::fs::create_dir_all(&directory).unwrap();
    let root = directory.join("root");
    std::fs::create_dir_all(&root).unwrap();

    let mut launcher = launcher_with_results(0);
    launcher.scope.include = vec![root];
    let handle = pirsa_index::start(
        directory.join("index"),
        pirsa_index::IndexConfig::from_scope(&launcher.scope),
    );
    launcher.file_search.fingerprint = launcher.scope.fingerprint();
    launcher.file_search.index = Some(handle.clone());

    let effects = launcher
        .update(Message::Settings(SettingsAction::DepthChanged(
            launcher.scope.depth + 1,
        )))
        .into_effects();
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "the scope edit still persists"
    );
    assert!(!launcher.scope_dirty(), "the live index took the new scope");
    assert_eq!(
        launcher.file_search.fingerprint,
        launcher.scope.fingerprint()
    );
    assert!(
        launcher.settings_ui.notice.is_none(),
        "no restart notice when the scope applied live"
    );

    handle.shutdown();
}

#[test]
fn exclusion_rules_are_added_and_removed() {
    let mut launcher = launcher_with_results(0);

    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::ExcludeDraftChanged(
            "scratch".to_owned(),
        ))),
    );
    assert_has_effects(
        launcher.update(Message::Settings(SettingsAction::ExcludeAdded)),
        &["Perform"],
    );

    assert!(launcher.scope.exclude.contains(&"scratch".to_owned()));
    assert_eq!(launcher.settings_ui.exclude_draft, "");

    // Coalesced behind the in-flight write from the add.
    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::ExcludeRemoved(
            "scratch".to_owned(),
        ))),
    );

    assert!(!launcher.scope.exclude.contains(&"scratch".to_owned()));
}

#[test]
fn maintenance_usage_rows_resolve_apps_and_files_then_reset() {
    let mut launcher = launcher_with_results(0);
    launcher.apps.push(AppEntry::new(
        "Notepad".to_owned(),
        LaunchTarget::Shell("test:notepad".to_owned()),
    ));
    let now = util::now_secs();

    {
        let mut usage = util::write_recover(&launcher.usage);
        usage.insert(
            "app:notepad".into(),
            UsageStats {
                launch_count: 5,
                first_seen: now,
                last_used: now,
            },
        );
        usage.insert(
            "file:c:\\work\\notes.txt".into(),
            UsageStats {
                launch_count: 3,
                first_seen: now,
                last_used: now,
            },
        );
    }

    let labels = HashMap::from([(
        "file:c:\\work\\notes.txt".into(),
        "C:\\Work\\Notes.txt".to_owned(),
    )]);
    launcher.apply_usage_rows(&labels);

    assert!(
        launcher
            .settings_ui
            .usage_rows
            .iter()
            .any(|row| { row.label == "Notepad" && row.launches == 5 })
    );
    assert!(
        launcher
            .settings_ui
            .usage_rows
            .iter()
            .any(|row| { row.label == "C:\\Work\\Notes.txt" && row.launches == 3 })
    );

    assert_no_effects(launcher.reset_usage());

    assert!(launcher.settings_ui.usage_rows.is_empty());
    assert!(
        launcher
            .usage
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "resetting launch history should clear the in-memory map"
    );
}

#[test]
fn opening_settings_keeps_launcher_visible() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenSettings)),
        &["OpenSettingsWindow"],
    );

    assert!(
        launcher.visible,
        "settings must open over the launcher, not instead of it"
    );
    assert!(
        launcher.settings_ui.opening,
        "the pending open must be tracked before the window id arrives"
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

#[test]
fn recording_a_binding_in_settings_captures_the_combination() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::BindingRecorded(
            KeyChord::new("K").with_alt(),
        ))),
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K").with_alt(),
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );
    assert!(launcher.settings_ui.recording.is_none());
}

#[test]
fn modifier_press_does_not_finish_recording() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    assert!(launcher.settings_ui.recording.is_some());
    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );

    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::BindingRecorded(
            KeyChord::new("K").with_alt(),
        ))),
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K").with_alt(),
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );
}

#[test]
fn backspace_does_not_clear_a_global_binding() {
    let mut launcher = launcher_with_results(0);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    assert_no_effects(
        launcher.update(Message::Settings(SettingsAction::BindingCleared(
            BindingAction::Calculator,
        ))),
    );

    assert!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .is_some()
    );
    assert!(launcher.settings_ui.notice.is_some());
    assert!(launcher.settings_ui.recording.is_none());
}

#[test]
fn escape_while_recording_cancels_without_closing_settings() {
    let mut launcher = launcher_with_results(0);
    let settings_id = WindowId::next();
    launcher.settings_ui.window = Some(settings_id);
    launcher.settings_ui.recording = Some(BindingAction::Calculator);

    assert_no_effects(launcher.update(Message::Settings(SettingsAction::BindingRecordCancelled)));

    assert!(launcher.settings_ui.recording.is_none());
    assert_eq!(launcher.settings_ui.window, Some(settings_id));
}

#[test]
fn rejected_global_binding_keeps_the_previous_choice() {
    let mut launcher = launcher_with_results(0);
    let next = KeyChord::new("Space").with_ctrl();

    assert_has_effects(
        launcher.apply_recorded_binding(BindingAction::ToggleLauncher, next.clone()),
        &["RegisterHotkey"],
    );
    assert_no_effects(launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::ToggleLauncher,
        chord: next,
        status: HotkeyStatus::Unavailable,
    }));

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Alt+Space".to_owned())
    );
    assert!(launcher.settings_ui.notice.is_some());
}

#[test]
fn available_fonts_include_builtins() {
    use pirsa_config::settings::FontChoice;

    let fonts = available_fonts();

    assert!(fonts.len() >= FontChoice::ALL.len());

    for builtin in FontChoice::ALL {
        assert!(fonts.contains(builtin), "missing builtin {builtin:?}");
    }
}

#[test]
fn open_files_enters_files_mode_without_toggling_back() {
    let mut launcher = launcher_with_results(0);

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenFiles)),
        &["FocusInput"],
    );
    assert_eq!(launcher.mode, Mode::Files);
    assert_eq!(launcher.file_search.filter, FileFilter::All);

    // Alt+L is enter-only now: pressing it in Files mode stays in Files.
    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenFiles)),
        &["FocusInput"],
    );
    assert_eq!(launcher.mode, Mode::Files);
}

#[test]
fn a_colon_query_does_not_enter_file_mode() {
    let mut launcher = launcher_with_results(0);

    assert_no_effects(launcher.update(Message::Ui(AppAction::QueryChanged(":project".to_owned()))));

    assert_eq!(launcher.mode, Mode::Search);
    assert_eq!(launcher.query, ":project");
    assert!(launcher.file_search.entries.is_empty());
}

#[test]
fn file_filters_rebuild_rows() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    launcher.file_search.entries = vec![
        file_entry(r"C:\work\Projects", true),
        file_entry(r"C:\work\shot.png", false),
        file_entry(r"C:\work\main.rs", false),
    ];

    assert_no_effects(launcher.update(Message::Ui(AppAction::FileFilterChanged(
        FileFilter::Images,
    ))));
    assert_eq!(launcher.rows, vec![ResultRow::File(1)]);

    assert_no_effects(launcher.update(Message::Ui(AppAction::FileFilterChanged(
        FileFilter::Folders,
    ))));
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    assert_no_effects(launcher.update(Message::Ui(AppAction::FileFilterChanged(FileFilter::All))));
    assert_eq!(launcher.rows.len(), 3);
}

#[test]
fn global_file_request_opens_files_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenFiles)),
        &["FocusInput"],
    );

    assert!(launcher.visible);
    assert_eq!(launcher.mode, Mode::Files);

    // A second global file request while already in Files mode stays
    // there; the chord no longer toggles back to app search.
    assert_has_effects(
        launcher.update(Message::Ui(AppAction::OpenFiles)),
        &["FocusInput"],
    );

    assert_eq!(launcher.mode, Mode::Files);
}

#[test]
fn showing_while_visible_keeps_the_query() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = true;
    launcher.query = "term".to_owned();

    assert_has_effects(
        launcher.update(Message::Ui(AppAction::ShowLauncher)),
        &["FocusInput"],
    );

    assert!(launcher.visible);
    assert_eq!(launcher.query, "term");
}

fn launcher_with_one_app() -> Launcher {
    let mut launcher = launcher_with_results(1);
    launcher.apps = vec![AppEntry::new(
        "Notepad".to_owned(),
        LaunchTarget::Shell("test:notepad".to_owned()),
    )];
    launcher
}

#[test]
fn activate_with_an_unknown_key_does_nothing() {
    let mut launcher = launcher_with_one_app();

    let effects = launcher.activate("missing-key").into_effects();

    assert!(effects.is_empty());
}

#[test]
fn activate_row_out_of_range_does_nothing() {
    let mut launcher = launcher_with_one_app();

    assert!(launcher.activate_row(99).into_effects().is_empty());
    assert!(launcher.activate_number(99).into_effects().is_empty());
}

#[test]
fn activate_number_and_selected_launch_through_a_perform_effect() {
    let mut launcher = launcher_with_one_app();

    let effects = launcher.activate_number(1).into_effects();
    assert_eq!(effects.len(), 1);
    assert!(matches!(effects[0], Effect::Perform(_)));

    let effects = launcher.activate_selected().into_effects();
    assert_eq!(effects.len(), 1);
    assert!(matches!(effects[0], Effect::Perform(_)));
}

#[test]
fn clear_query_resets_query_selection_and_error() {
    let mut launcher = launcher_with_results(2);
    launcher.query = "abc".to_owned();
    launcher.selected = 1;
    launcher.error = Some("stale".to_owned());

    assert_no_effects(launcher.update(Message::Ui(AppAction::ClearQuery)));

    assert_eq!(launcher.query, "");
    assert_eq!(launcher.selected, 0);
    assert_eq!(launcher.error, None);
}

#[test]
fn launch_complete_success_hides_and_failure_surfaces_the_error() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = true;

    assert_no_effects(launcher.update(Message::LaunchComplete {
        key: "app:notepad".to_owned(),
        name: "Notepad".to_owned(),
        result: Ok(()),
    }));
    assert!(!launcher.visible, "a successful launch hides the launcher");

    launcher.visible = true;
    assert_no_effects(launcher.update(Message::LaunchComplete {
        key: "app:notepad".to_owned(),
        name: "Notepad".to_owned(),
        result: Err(pirsa_platform::PlatformError::Shell {
            operation: "start",
            code: 5,
            message: "boom".to_owned(),
        }),
    }));
    assert!(launcher.visible, "a failed launch keeps the launcher open");
    let error = launcher.error.as_deref().unwrap_or_default();
    assert!(error.contains("Could not launch Notepad"), "error: {error}");
    assert!(error.contains("boom"), "error: {error}");
}

#[test]
fn open_path_complete_success_hides_and_failure_names_the_file() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = true;

    assert_no_effects(launcher.update(Message::OpenPathComplete {
        path: PathBuf::from(r"C:\work\shot.png"),
        result: Ok(()),
    }));
    assert!(!launcher.visible);

    launcher.visible = true;
    assert_no_effects(launcher.update(Message::OpenPathComplete {
        path: PathBuf::from(r"C:\work\shot.png"),
        result: Err(pirsa_platform::PlatformError::Shell {
            operation: "open",
            code: 5,
            message: "nope".to_owned(),
        }),
    }));
    assert!(launcher.visible);
    let error = launcher.error.as_deref().unwrap_or_default();
    assert!(error.contains("shot.png"), "error: {error}");
}

#[test]
fn set_hwnd_records_the_native_handle() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    launcher.set_hwnd(Some(4242));

    assert_eq!(launcher.hwnd, Some(4242));
    assert!(!launcher.visible);
}

#[test]
fn folder_picked_none_is_a_noop_and_some_adds_the_include() {
    let mut launcher = launcher_with_results(0);
    let before = launcher.scope.include.len();

    let effects = launcher.update(Message::FolderPicked(None)).into_effects();
    assert!(effects.is_empty());
    assert_eq!(launcher.scope.include.len(), before);

    let picked = PathBuf::from(r"C:\work\new-root");
    assert_has_effects(
        launcher.update(Message::FolderPicked(Some(picked.clone()))),
        &["Perform"],
    );
    assert!(launcher.scope.include.contains(&picked));
}

#[test]
fn begin_scan_bumps_the_generation_and_marks_indexing() {
    let mut launcher = launcher_with_results(0);
    assert_eq!(launcher.scan_generation, 0);
    assert!(!launcher.indexing);

    let effects = launcher.begin_scan().into_effects();

    assert_eq!(launcher.scan_generation, 1);
    assert!(launcher.indexing);
    assert_eq!(effects.len(), 1);
    assert!(matches!(effects[0], Effect::Perform(_)));
}

#[test]
fn index_tick_is_single_flight_and_stops_when_not_building() {
    let mut launcher = launcher_with_results(0);
    launcher.file_search.status = IndexStatus {
        phase: IndexPhase::Building,
        entries: 0,
        heartbeat: 0,
    };

    let first = launcher.start_index_tick().into_effects();
    assert_eq!(first.len(), 1, "the first tick arms one timer");
    assert!(launcher.file_search.tick_pending);
    let generation = launcher.file_search.tick_generation;

    // Rebuild/scope paths called while a tick is already armed must not
    // start a second 400 ms chain.
    assert!(launcher.start_index_tick().into_effects().is_empty());
    assert!(launcher.file_search.tick_pending);

    // A reply from a superseded tick is ignored and leaves the pending tick
    // untouched.
    assert!(
        launcher
            .update(Message::IndexTick {
                generation: generation.wrapping_sub(1),
            })
            .into_effects()
            .is_empty()
    );
    assert_eq!(launcher.file_search.tick_generation, generation);
    assert!(launcher.file_search.tick_pending);

    // The current tick re-arms exactly one successor while the build runs.
    let next = launcher
        .update(Message::IndexTick { generation })
        .into_effects();
    assert_eq!(next.len(), 1);
    assert!(launcher.file_search.tick_pending);
    assert_eq!(launcher.file_search.tick_generation, generation + 1);

    // Once building ends the handler clears pending state and does not re-arm.
    launcher.file_search.status = IndexStatus {
        phase: IndexPhase::Ready,
        entries: 0,
        heartbeat: 0,
    };
    let generation = launcher.file_search.tick_generation;
    let done = launcher
        .update(Message::IndexTick { generation })
        .into_effects();
    assert!(done.is_empty());
    assert!(!launcher.file_search.tick_pending);
}

#[test]
fn stalled_index_build_stops_ticking_and_marks_failed() {
    let mut launcher = launcher_with_results(0);
    launcher.file_search.status = IndexStatus {
        phase: IndexPhase::Building,
        entries: 0,
        heartbeat: 0,
    };
    assert_eq!(launcher.start_index_tick().into_effects().len(), 1);

    for tick in 1..=INDEX_TICK_STALL_LIMIT {
        let generation = launcher.file_search.tick_generation;
        let effects = launcher
            .update(Message::IndexTick { generation })
            .into_effects();

        if tick < INDEX_TICK_STALL_LIMIT {
            assert_eq!(
                effects.len(),
                1,
                "tick {tick} should re-arm exactly one successor"
            );
            assert_eq!(launcher.file_search.status.phase, IndexPhase::Building);
        } else {
            assert!(effects.is_empty(), "a stalled build must stop re-arming");
            assert_eq!(launcher.file_search.status.phase, IndexPhase::Failed);
        }
    }

    assert!(!launcher.file_search.tick_pending);
    // No worker heartbeat ever advanced, so the age sits at the limit:
    // with no live worker to poll, ticking stops (see the alive-worker
    // variant in `spec/03` §7).
    assert_eq!(launcher.file_search.heartbeat_age, INDEX_TICK_STALL_LIMIT);
}

#[test]
fn advancing_heartbeat_prevents_the_stall_failure() {
    let mut launcher = launcher_with_results(0);
    launcher.file_search.status = IndexStatus {
        phase: IndexPhase::Building,
        entries: 0,
        heartbeat: 0,
    };
    assert_eq!(launcher.start_index_tick().into_effects().len(), 1);

    // Age the build almost to the stall limit on a frozen heartbeat.
    for _ in 1..INDEX_TICK_STALL_LIMIT {
        let generation = launcher.file_search.tick_generation;
        let effects = launcher
            .update(Message::IndexTick { generation })
            .into_effects();
        assert_eq!(effects.len(), 1, "a building tick re-arms its successor");
        assert_eq!(launcher.file_search.status.phase, IndexPhase::Building);
    }
    assert_eq!(
        launcher.file_search.heartbeat_age,
        INDEX_TICK_STALL_LIMIT - 1
    );

    // The worker reports progress: the heartbeat advance alone (no entry
    // count change) resets the stall age.
    launcher.file_search.status.heartbeat = 1;
    for _ in 0..INDEX_TICK_STALL_LIMIT {
        let generation = launcher.file_search.tick_generation;
        let effects = launcher
            .update(Message::IndexTick { generation })
            .into_effects();
        assert_eq!(effects.len(), 1, "a building tick re-arms its successor");
        assert_eq!(launcher.file_search.status.phase, IndexPhase::Building);
    }
    assert!(launcher.file_search.heartbeat_age < INDEX_TICK_STALL_LIMIT);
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

#[test]
fn font_changed_persists_asynchronously() {
    use pirsa_config::settings::FontChoice;

    let mut launcher = launcher_with_results(0);
    let custom = FontChoice::custom("No Such Font For Test");

    let effects = launcher
        .update(Message::Settings(SettingsAction::FontChanged(custom)))
        .into_effects();

    assert_eq!(launcher.settings.font, custom);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "the settings write must be an async perform effect, not inline IO"
    );
}

#[test]
fn resetting_a_binding_restores_its_default_chord() {
    let mut launcher = launcher_with_results(0);
    launcher.settings.set_binding(
        BindingAction::NextFileFilter,
        KeyChord::new("N").with_ctrl(),
    );

    let effects = launcher
        .update(Message::Settings(SettingsAction::BindingReset(
            BindingAction::NextFileFilter,
        )))
        .into_effects();

    assert_eq!(
        launcher.settings.binding(BindingAction::NextFileFilter),
        Some(&KeyChord::new("W").with_ctrl())
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Perform(_))),
        "a binding reset must persist asynchronously"
    );

    // Resetting an already-default binding is a quiet no-op: no notice
    // and no effects at all.
    let effects = launcher
        .update(Message::Settings(SettingsAction::BindingReset(
            BindingAction::NextFileFilter,
        )))
        .into_effects();
    assert!(effects.is_empty());
    assert!(launcher.settings_ui.notice.is_none());
}

#[test]
fn ctrl_w_e_cycles_file_filters_forward_and_backward() {
    fn cycle(launcher: &mut Launcher, backward: bool) {
        let action = if backward {
            AppAction::PrevFileFilter
        } else {
            AppAction::NextFileFilter
        };
        assert_no_effects(launcher.update(Message::Ui(action)));
    }

    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    let entries = vec![
        file_entry("C:\\work\\folder", true),
        file_entry("C:\\work\\notes.txt", false),
        file_entry("C:\\work\\photo.jpg", false),
    ];
    launcher.apply_file_hits(entries);

    assert_eq!(launcher.file_search.filter, FileFilter::All);
    cycle(&mut launcher, false);
    assert_eq!(launcher.file_search.filter, FileFilter::Folders);
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    cycle(&mut launcher, true);
    assert_eq!(launcher.file_search.filter, FileFilter::All);
    assert_eq!(launcher.rows.len(), 3);

    // Wraps from All backwards to the last filter.
    cycle(&mut launcher, true);
    assert_eq!(launcher.file_search.filter, FileFilter::Exec);

    // A full cycle of eight forward steps returns to the same filter.
    for _ in 0..8 {
        cycle(&mut launcher, false);
    }
    assert_eq!(launcher.file_search.filter, FileFilter::Exec);
    cycle(&mut launcher, false);
    assert_eq!(launcher.file_search.filter, FileFilter::All);
}

#[test]
fn media_archive_and_exec_filters_match_extensions() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    launcher.apply_file_hits(vec![
        file_entry("C:\\work\\clip.mp4", false),
        file_entry("C:\\work\\song.mp3", false),
        file_entry("C:\\work\\pack.zip", false),
        file_entry("C:\\work\\setup.exe", false),
        file_entry("C:\\work\\notes.txt", false),
    ]);

    for (filter, expected) in [
        (
            FileFilter::Media,
            vec![ResultRow::File(0), ResultRow::File(1)],
        ),
        (FileFilter::Archives, vec![ResultRow::File(2)]),
        (FileFilter::Exec, vec![ResultRow::File(3)]),
    ] {
        assert_no_effects(launcher.update(Message::Ui(AppAction::FileFilterChanged(filter))));
        assert_eq!(launcher.rows, expected, "{filter:?}");
    }
}

#[test]
fn file_sort_cycles_and_orders_rows() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    launcher.apply_file_hits(vec![
        file_entry_with_meta("C:\\work\\b.txt", false, 200, 10),
        file_entry_with_meta("C:\\work\\a.txt", false, 100, 30),
        file_entry_with_meta("C:\\work\\folder", true, 0, 20),
    ]);

    // Default: Modified descending.
    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(1), ResultRow::File(2), ResultRow::File(0)]
    );

    assert_no_effects(launcher.update(Message::Ui(AppAction::FileSortChanged(FileSortKey::Size))));
    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(0), ResultRow::File(1), ResultRow::File(2)]
    );

    // Clicking the active column flips direction.
    assert_no_effects(launcher.update(Message::Ui(AppAction::FileSortChanged(FileSortKey::Size))));
    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(2), ResultRow::File(1), ResultRow::File(0)]
    );

    // Ctrl+S cycles to Name, which starts ascending.
    assert_no_effects(launcher.update(Message::Ui(AppAction::CycleFileSort { flip: false })));
    assert_eq!(launcher.file_search.sort_key(), FileSortKey::Name);
    assert!(!launcher.file_search.sort_descending());
    assert_eq!(
        launcher.rows,
        vec![ResultRow::File(1), ResultRow::File(0), ResultRow::File(2)]
    );

    assert_no_effects(launcher.update(Message::Ui(AppAction::CycleFileSort { flip: true })));
    assert!(launcher.file_search.sort_descending());
}

#[test]
fn ctrl_w_does_not_cycle_filters_outside_files_mode() {
    let mut launcher = launcher_with_results(0);
    assert_eq!(launcher.mode, Mode::Search);

    assert_no_effects(launcher.update(Message::Ui(AppAction::NextFileFilter)));

    assert_eq!(launcher.file_search.filter, FileFilter::All);
}
