//! Headless tests for the launcher state machine.

use crate::app::*;
use pirsa_core::LaunchTarget;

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
fn search_mode_does_not_evaluate_math() {
    let mut launcher = launcher_with_results(0);

    assert_no_effects(launcher.change_query("2 + 2".to_owned()));

    assert!(launcher.calculator.result.is_none());
    assert!(launcher.calculator.error.is_none());
    assert_eq!(launcher.mode, Mode::Search);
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
fn hiding_resets_calculator_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;

    assert_no_effects(launcher.hide());

    assert_eq!(launcher.mode, Mode::Search);
    assert!(launcher.calculator.result.is_none());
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
