//! Headless tests for the launcher state machine.

use super::*;
use std::sync::{Arc, RwLock};

use pirsa_core::LaunchTarget;
use pirsa_rank::frecency::FrecencyConfig;

fn launcher_with_results(count: usize) -> Launcher {
    Launcher {
        apps: Vec::new(),
        rows: (0..count).map(ResultRow::App).collect(),
        mode: Mode::Search,
        calc: None,
        calc_error: None,
        calculator: None,
        calculator_failed: None,
        calculator_history: Vec::new(),
        usage: Arc::new(RwLock::new(HashMap::new())),
        frecency: FrecencyConfig::default(),
        files: Vec::new(),
        file_filter: FileFilter::All,
        file_index: None,
        index_fingerprint: SearchScope::default().fingerprint(),
        scope: SearchScope::default(),
        trigger_draft: SearchScope::default().trigger.clone(),
        exclude_draft: String::new(),
        dot_name_draft: String::new(),
        index_status: IndexStatus::default(),
        settings: Settings::default(),
        theme: ThemeChoice::Dark,
        query: String::new(),
        selected: 0,
        visible: true,
        focused: false,
        window_id: None,
        settings_window: None,
        settings_opening: false,
        hwnd: None,
        hotkey: HotkeyStatus::Pending,
        hotkey_pending: None,
        recording: None,
        settings_notice: None,
        settings_category: SettingsCategory::default(),
        usage_rows: Vec::new(),
        confirm_reset_usage: false,
        usage_generation: 0,
        error: None,
        warning: None,
        indexing: false,
        rescan_queued: false,
        file_generation: 0,
        scan_generation: 0,
    }
}

fn key_pressed(key: AppKey, modifiers: Modifiers) -> AppEvent {
    AppEvent::Keyboard {
        key,
        modifiers,
        repeat: false,
    }
}

fn confirm_hotkey(launcher: &mut Launcher, action: BindingAction, chord: KeyChord) {
    let _ = launcher.update(Message::HotkeyChangeFinished {
        action,
        chord,
        status: HotkeyStatus::Ready,
    });
}

#[test]
fn navigation_stays_within_visible_rows() {
    let mut launcher = launcher_with_results(MAX_RESULTS + 8);

    let _ = launcher.update(Message::Ui(AppAction::Navigate(100)));
    assert_eq!(launcher.selected, MAX_RESULTS - 1);

    let _ = launcher.update(Message::Ui(AppAction::Navigate(-100)));
    assert_eq!(launcher.selected, 0);
}

#[test]
fn quick_select_maps_all_visible_rows() {
    assert_eq!(Launcher::quick_select_number("1"), Some(1));
    assert_eq!(Launcher::quick_select_number("9"), Some(9));
    assert_eq!(Launcher::quick_select_number("0"), Some(10));
    assert_eq!(Launcher::quick_select_number("-"), Some(11));
    assert_eq!(Launcher::quick_select_number("="), Some(12));
    assert_eq!(Launcher::quick_select_number("a"), None);
}

#[test]
fn stale_scan_results_are_ignored() {
    let mut launcher = launcher_with_results(0);
    launcher.scan_generation = 2;
    launcher.indexing = true;

    let _ = launcher.apply_scan(
        1,
        ScanResult {
            apps: Vec::new(),
            warning: None,
        },
    );

    assert!(launcher.apps.is_empty());
    assert!(launcher.indexing);
}

#[test]
fn rescan_is_queued_while_indexing() {
    let mut launcher = launcher_with_results(0);
    launcher.scan_generation = 1;
    launcher.indexing = true;

    let _ = launcher.rescan();

    assert_eq!(launcher.scan_generation, 1);
    assert!(launcher.rescan_queued);

    launcher.indexing = false;
    let _ = launcher.rescan();

    assert_eq!(launcher.scan_generation, 2);
    assert!(!launcher.rescan_queued);
}

#[test]
fn show_request_reveals_a_hidden_launcher() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    let _ = launcher.apply_requests(pirsa_activation::Requests {
        show: true,
        ..pirsa_activation::Requests::default()
    });

    assert!(launcher.visible);
}

#[test]
fn rejected_hotkey_keeps_the_previous_choice() {
    let mut launcher = launcher_with_results(0);
    let _ = launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::ToggleLauncher,
        chord: KeyChord::new("Space", false, true, false, false),
        status: HotkeyStatus::Unavailable,
    });

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Alt+Space".to_owned())
    );
    assert!(launcher.settings_notice.is_some());
    assert_eq!(launcher.hotkey_pending, None);
}

#[test]
fn accepted_hotkey_updates_the_choice() {
    let mut launcher = launcher_with_results(0);
    let _ = launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::ToggleLauncher,
        chord: KeyChord::new("Space", true, false, false, false),
        status: HotkeyStatus::Ready,
    });

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Ctrl+Space".to_owned())
    );
    assert!(launcher.settings_notice.is_none());
}

#[test]
fn search_mode_does_not_evaluate_math() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.change_query("2 + 2".to_owned());

    assert!(launcher.calc.is_none());
    assert!(launcher.calc_error.is_none());
    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn the_calculator_hotkey_toggles_modes() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.handle_key(
        AppKey::Character("k".to_owned()),
        Modifiers::new(false, true, false, false),
        false,
    );

    assert_eq!(launcher.mode, Mode::Calculator);
    assert!(launcher.calculator.is_some());

    let _ = launcher.handle_key(
        AppKey::Character("k".to_owned()),
        Modifiers::new(false, true, false, false),
        false,
    );

    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn calculator_mode_uses_native_numbat_results() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2 + 2".to_owned());
    assert_eq!(launcher.calc.as_ref().unwrap().primary, "4");

    let _ = launcher.change_query("1 inch".to_owned());
    assert_eq!(launcher.calc.as_ref().unwrap().primary, "1 in");

    let _ = launcher.change_query("log(100)".to_owned());
    assert_eq!(launcher.calc.as_ref().unwrap().primary, "4.60517");

    let _ = launcher.change_query("2 / 0".to_owned());
    assert!(launcher.calc.is_none());
    assert!(launcher.calc_error.is_some());
}

#[test]
fn calculator_binding_controls_the_shortcut() {
    let mut launcher = launcher_with_results(0);
    launcher.settings.set_binding(
        BindingAction::Calculator,
        KeyChord::new("C", true, true, false, false),
    );

    let _ = launcher.handle_key(
        AppKey::Character("c".to_owned()),
        Modifiers::new(false, true, false, false),
        false,
    );
    assert_eq!(launcher.mode, Mode::Search);

    let _ = launcher.handle_key(
        AppKey::Character("c".to_owned()),
        Modifiers::new(true, true, false, false),
        false,
    );
    assert_eq!(launcher.mode, Mode::Calculator);
}

#[test]
fn recording_a_binding_updates_settings() {
    let mut launcher = launcher_with_results(0);
    launcher.recording = Some(BindingAction::Calculator);

    let _ = launcher.handle_key(
        AppKey::Character("k".to_owned()),
        Modifiers::new(false, true, false, false),
        false,
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K", false, true, false, false),
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );
    assert!(launcher.recording.is_none());
}

#[test]
fn hiding_resets_calculator_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;

    let _ = launcher.hide();

    assert_eq!(launcher.mode, Mode::Search);
    assert!(launcher.calc.is_none());
}

#[test]
fn typing_does_not_fill_calculator_history() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2".to_owned());
    let _ = launcher.change_query("2 +".to_owned());
    let _ = launcher.change_query("2 + 2".to_owned());

    assert!(
        launcher.calculator_history.is_empty(),
        "partial expressions must not appear in history"
    );
}

#[test]
fn calculator_uses_the_pretty_printed_expression() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2in + 3ft".to_owned());

    assert_eq!(
        launcher.calc.as_ref().map(|calc| calc.expression.as_str()),
        Some("2 inch + 3 foot")
    );
    assert_eq!(
        launcher.calc.as_ref().map(|calc| calc.primary.as_str()),
        Some("38 in")
    );
}

#[test]
fn history_stores_the_pretty_printed_expression() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2in + 3ft".to_owned());
    let _ = launcher.copy_calc();

    assert_eq!(
        launcher
            .calculator_history
            .first()
            .map(|calc| calc.expression.as_str()),
        Some("2 inch + 3 foot"),
        "history should not keep the raw input"
    );
}

#[test]
fn copying_a_calculation_adds_it_to_history() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2 + 2".to_owned());
    let _ = launcher.copy_calc();

    assert_eq!(
        launcher
            .calculator_history
            .first()
            .map(|calc| (calc.expression.as_str(), calc.primary.as_str())),
        Some(("2 + 2", "4"))
    );
    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn closing_calculator_mode_remembers_the_last_result() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("1 inch to cm".to_owned());
    let _ = launcher.handle_key(
        AppKey::Named("Escape".to_owned()),
        Modifiers::default(),
        false,
    );

    assert_eq!(
        launcher
            .calculator_history
            .first()
            .map(|calc| (calc.expression.as_str(), calc.primary.as_str())),
        Some(("1 inch ➞ centimetre", "2.54 cm"))
    );
}

#[test]
fn the_same_calculation_is_not_duplicated() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;
    launcher.calculator = Some(Calculator::new().unwrap());

    let _ = launcher.change_query("2 + 2".to_owned());
    let _ = launcher.copy_calc();

    launcher.mode = Mode::Calculator;
    let _ = launcher.change_query("2 + 2".to_owned());
    let _ = launcher.copy_calc();

    assert_eq!(launcher.calculator_history.len(), 1);
}

#[test]
fn plain_queries_search_apps_only() {
    let mut launcher = launcher_with_results(0);
    launcher.apps.push(AppEntry::new(
        "Reports".to_owned(),
        "Start Menu".to_owned(),
        LaunchTarget::Shell("test:reports".to_owned()),
    ));
    launcher
        .files
        .push(file_entry("C:\\Users\\me\\reports", false));

    let _ = launcher.change_query("reports".to_owned());

    assert_eq!(launcher.rows, vec![ResultRow::App(0)]);
    assert!(
        launcher.files.is_empty(),
        "file search is off without the trigger"
    );
}

fn file_entry(path: &str, is_dir: bool) -> FileEntry {
    let path = PathBuf::from(path);
    let name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let key = path.to_string_lossy().to_lowercase();

    FileEntry::new(path, name, is_dir, 0, 0, format!("path:{key}"))
}

#[test]
fn trigger_results_render_files_and_folders() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.change_query(":reports".to_owned());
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

    let _ = launcher.update(Message::Ui(AppAction::Navigate(100)));
    assert_eq!(launcher.selected, 2);
}

#[test]
fn a_plain_query_clears_file_results() {
    let mut launcher = launcher_with_results(0);
    let _ = launcher.change_query(":report".to_owned());
    launcher.apply_file_hits(vec![file_entry("C:\\Users\\me\\reports", false)]);

    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    let _ = launcher.change_query("report".to_owned());

    assert!(launcher.files.is_empty());
    assert!(launcher.rows.is_empty());
}

#[test]
fn stale_file_searches_are_ignored() {
    let mut launcher = launcher_with_results(0);
    launcher.file_generation = 7;

    let _ = launcher.update(Message::FileSearchComplete {
        generation: 6,
        files: vec![file_entry("C:\\Users\\me\\reports", false)],
    });

    assert!(launcher.files.is_empty());
    assert!(launcher.rows.is_empty());
}

#[test]
fn a_custom_trigger_is_used() {
    let mut launcher = launcher_with_results(0);
    launcher.scope.trigger = ">>".to_owned();

    let _ = launcher.change_query(">>reports".to_owned());
    launcher.apply_file_hits(vec![file_entry("C:\\Users\\me\\reports", true)]);
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    let _ = launcher.change_query(":reports".to_owned());
    assert!(launcher.rows.is_empty());
}

#[test]
fn a_bare_trigger_clears_file_rows() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.change_query(":reports".to_owned());
    launcher.apply_file_hits(vec![file_entry("C:\\Users\\me\\reports", false)]);
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    let _ = launcher.change_query(":".to_owned());
    assert!(launcher.rows.is_empty());
    assert!(launcher.files.is_empty());
}

#[test]
fn a_valid_trigger_is_committed() {
    let mut launcher = launcher_with_results(0);
    launcher.trigger_draft = "  >>  ".to_owned();

    let _ = launcher.update(Message::Settings(SettingsAction::TriggerCommitted));

    assert_eq!(launcher.scope.trigger, ">>");
    assert_eq!(launcher.trigger_draft, ">>");
    assert!(launcher.settings_notice.is_none());
}

#[test]
fn an_invalid_trigger_is_rejected() {
    let mut launcher = launcher_with_results(0);
    launcher.scope.trigger = ":".to_owned();
    launcher.trigger_draft = "two words".to_owned();

    let _ = launcher.update(Message::Settings(SettingsAction::TriggerCommitted));

    assert_eq!(launcher.scope.trigger, ":");
    assert!(launcher.settings_notice.is_some());
}

#[test]
fn dot_file_settings_toggle_and_list() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.update(Message::Settings(SettingsAction::DotFilesToggled(false)));
    assert!(!launcher.scope.skip_dotfiles);

    launcher.dot_name_draft = ".scratch".to_owned();
    let _ = launcher.update(Message::Settings(SettingsAction::DotNameAdded));
    assert!(launcher.scope.dot_names.contains(&".scratch".to_owned()));

    let _ = launcher.update(Message::Settings(SettingsAction::DotNameRemoved(
        "scratch".to_owned(),
    )));
    assert!(!launcher.scope.dot_names.contains(&".scratch".to_owned()));
}

#[test]
fn a_scope_change_clears_stale_file_results() {
    let mut launcher = launcher_with_results(0);
    launcher
        .files
        .push(file_entry("C:\\Users\\me\\reports", false));
    launcher.rows.push(ResultRow::File(0));

    let _ = launcher.update(Message::Settings(SettingsAction::DepthChanged(9)));
    let _ = launcher.update(Message::Settings(SettingsAction::ScopeCommitted));

    assert!(launcher.files.is_empty());
    assert!(launcher.rows.is_empty(), "rows index the dropped files");
    assert_eq!(launcher.scope.depth, 9);
}

#[test]
fn theme_change_updates_runtime_theme_and_settings() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.update(Message::Settings(SettingsAction::ThemeChanged(
        ThemeChoice::Nord,
    )));

    assert_eq!(launcher.settings.theme, ThemeChoice::Nord);
    assert_eq!(launcher.theme, ThemeChoice::Nord);
}

#[test]
fn a_scope_change_asks_for_a_restart_until_reverted() {
    let mut launcher = launcher_with_results(0);
    let original = launcher.scope.depth;

    let _ = launcher.update(Message::Settings(SettingsAction::DepthChanged(9)));
    let _ = launcher.update(Message::Settings(SettingsAction::ScopeCommitted));

    assert!(launcher.scope_dirty());
    assert!(
        launcher
            .settings_notice
            .as_deref()
            .is_some_and(|notice| notice.contains("Restart")),
        "the settings window must say the running index still uses the old scope"
    );

    let _ = launcher.update(Message::Settings(SettingsAction::DepthChanged(
        original as u8,
    )));
    let _ = launcher.update(Message::Settings(SettingsAction::ScopeCommitted));

    assert!(!launcher.scope_dirty());
    assert!(launcher.settings_notice.is_none());
}

#[test]
fn exclusion_rules_are_added_and_removed() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.update(Message::Settings(SettingsAction::ExcludeDraftChanged(
        "scratch".to_owned(),
    )));
    let _ = launcher.update(Message::Settings(SettingsAction::ExcludeAdded));

    assert!(launcher.scope.exclude.contains(&"scratch".to_owned()));
    assert_eq!(launcher.exclude_draft, "");

    let _ = launcher.update(Message::Settings(SettingsAction::ExcludeRemoved(
        "scratch".to_owned(),
    )));

    assert!(!launcher.scope.exclude.contains(&"scratch".to_owned()));
}

#[test]
fn maintenance_usage_rows_resolve_apps_and_files_then_reset() {
    let mut launcher = launcher_with_results(0);
    launcher.apps.push(AppEntry::new(
        "Notepad".to_owned(),
        "Start Menu".to_owned(),
        LaunchTarget::Shell("test:notepad".to_owned()),
    ));
    let now = now_secs();

    {
        let mut usage = launcher
            .usage
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        usage.insert(
            "app:notepad".to_owned(),
            UsageStats {
                launch_count: 5,
                first_seen: now,
                last_used: now,
            },
        );
        usage.insert(
            "file:c:\\work\\notes.txt".to_owned(),
            UsageStats {
                launch_count: 3,
                first_seen: now,
                last_used: now,
            },
        );
    }

    let labels = HashMap::from([(
        "file:c:\\work\\notes.txt".to_owned(),
        "C:\\Work\\Notes.txt".to_owned(),
    )]);
    launcher.apply_usage_rows(&labels);

    assert!(
        launcher
            .usage_rows
            .iter()
            .any(|row| { row.label == "Notepad" && row.launches == 5 })
    );
    assert!(
        launcher
            .usage_rows
            .iter()
            .any(|row| { row.label == "C:\\Work\\Notes.txt" && row.launches == 3 })
    );

    let _ = launcher.reset_usage();

    assert!(launcher.usage_rows.is_empty());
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
    launcher.focused = true;

    let _ = launcher.update(Message::Ui(AppAction::OpenSettings));

    assert!(
        launcher.visible,
        "settings must open over the launcher, not instead of it"
    );
    assert!(
        launcher.settings_opening,
        "the pending open must be tracked before the window id arrives"
    );
}

#[test]
fn settings_window_unfocus_does_not_hide_launcher() {
    let mut launcher = launcher_with_results(0);
    launcher.focused = true;
    let launcher_window = WindowId::next();
    launcher.window_id = Some(launcher_window);
    launcher.settings_window = Some(WindowId::next());

    let _ = launcher.handle_event(launcher_window, AppEvent::Window(WindowEvent::Unfocused));

    assert!(launcher.visible);
    assert!(!launcher.focused);
}

#[test]
fn pending_settings_window_unfocus_does_not_hide_launcher() {
    let mut launcher = launcher_with_results(0);
    launcher.focused = true;
    launcher.settings_opening = true;

    let _ = launcher.handle_event(WindowId::next(), AppEvent::Window(WindowEvent::Unfocused));

    assert!(launcher.visible);
}

#[test]
fn unfocus_without_settings_still_hides_launcher() {
    let mut launcher = launcher_with_results(0);
    launcher.focused = true;

    let _ = launcher.handle_event(WindowId::next(), AppEvent::Window(WindowEvent::Unfocused));

    assert!(!launcher.visible);
}

#[test]
fn global_calculator_request_opens_calculator_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    let _ = launcher.apply_requests(pirsa_activation::Requests {
        calculator: true,
        ..pirsa_activation::Requests::default()
    });

    assert!(launcher.visible);
    assert_eq!(launcher.mode, Mode::Calculator);
}

#[test]
fn global_calculator_request_does_not_toggle_out_of_the_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Calculator;

    let _ = launcher.apply_requests(pirsa_activation::Requests {
        calculator: true,
        ..pirsa_activation::Requests::default()
    });

    assert_eq!(launcher.mode, Mode::Calculator);
}

#[test]
fn calculator_binding_change_keeps_the_launcher_hotkey_status() {
    let mut launcher = launcher_with_results(0);
    launcher.hotkey = HotkeyStatus::Unavailable;

    let _ = launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::Calculator,
        chord: KeyChord::new("C", false, true, false, false),
        status: HotkeyStatus::Ready,
    });

    assert_eq!(launcher.hotkey, HotkeyStatus::Unavailable);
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
    let settings_id = WindowId::next();
    launcher.settings_window = Some(settings_id);
    launcher.recording = Some(BindingAction::Calculator);

    let _ = launcher.handle_event(
        settings_id,
        key_pressed(
            AppKey::Character("k".to_owned()),
            Modifiers::new(false, true, false, false),
        ),
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K", false, true, false, false),
    );

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );
    assert!(launcher.recording.is_none());
}

#[test]
fn modifier_press_does_not_finish_recording() {
    let mut launcher = launcher_with_results(0);
    let settings_id = WindowId::next();
    launcher.settings_window = Some(settings_id);
    launcher.recording = Some(BindingAction::Calculator);

    let _ = launcher.handle_event(
        settings_id,
        key_pressed(
            AppKey::Named("Alt".to_owned()),
            Modifiers::new(false, true, false, false),
        ),
    );

    assert!(launcher.recording.is_some());
    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .map(KeyChord::label),
        Some("Alt+K".to_owned())
    );

    let _ = launcher.handle_event(
        settings_id,
        key_pressed(
            AppKey::Character("k".to_owned()),
            Modifiers::new(false, true, false, false),
        ),
    );
    confirm_hotkey(
        &mut launcher,
        BindingAction::Calculator,
        KeyChord::new("K", false, true, false, false),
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
    launcher.recording = Some(BindingAction::Calculator);

    let _ = launcher.handle_key(
        AppKey::Named("Backspace".to_owned()),
        Modifiers::default(),
        false,
    );

    assert!(
        launcher
            .settings
            .binding(BindingAction::Calculator)
            .is_some()
    );
    assert!(launcher.settings_notice.is_some());
    assert!(launcher.recording.is_none());
}

#[test]
fn escape_while_recording_cancels_without_closing_settings() {
    let mut launcher = launcher_with_results(0);
    let settings_id = WindowId::next();
    launcher.settings_window = Some(settings_id);
    launcher.recording = Some(BindingAction::Calculator);

    let _ = launcher.handle_event(
        settings_id,
        key_pressed(AppKey::Named("Escape".to_owned()), Modifiers::default()),
    );

    assert!(launcher.recording.is_none());
    assert_eq!(launcher.settings_window, Some(settings_id));
}

#[test]
fn rejected_global_binding_keeps_the_previous_choice() {
    let mut launcher = launcher_with_results(0);
    let next = KeyChord::new("Space", true, false, false, false);

    let _ = launcher.apply_recorded_binding(BindingAction::ToggleLauncher, next.clone());
    let _ = launcher.update(Message::HotkeyChangeFinished {
        action: BindingAction::ToggleLauncher,
        chord: next,
        status: HotkeyStatus::Unavailable,
    });

    assert_eq!(
        launcher
            .settings
            .binding(BindingAction::ToggleLauncher)
            .map(KeyChord::label),
        Some("Alt+Space".to_owned())
    );
    assert!(launcher.settings_notice.is_some());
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
fn toggle_files_switches_modes() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.update(Message::Ui(AppAction::ToggleFiles));
    assert_eq!(launcher.mode, Mode::Files);
    assert_eq!(launcher.file_filter, FileFilter::All);

    let _ = launcher.update(Message::Ui(AppAction::ToggleFiles));
    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn the_file_trigger_enters_file_mode() {
    let mut launcher = launcher_with_results(0);

    let _ = launcher.update(Message::Ui(AppAction::QueryChanged(":project".to_owned())));

    assert_eq!(launcher.mode, Mode::Files);
    assert_eq!(launcher.query, "project");
}

#[test]
fn file_filters_rebuild_rows() {
    let mut launcher = launcher_with_results(0);
    launcher.mode = Mode::Files;
    launcher.files = vec![
        FileEntry::new(
            PathBuf::from(r"C:\work\Projects"),
            "Projects".to_owned(),
            true,
            0,
            0,
            "dir".to_owned(),
        ),
        FileEntry::new(
            PathBuf::from(r"C:\work\shot.png"),
            "shot.png".to_owned(),
            false,
            0,
            0,
            "png".to_owned(),
        ),
        FileEntry::new(
            PathBuf::from(r"C:\work\main.rs"),
            "main.rs".to_owned(),
            false,
            0,
            0,
            "rs".to_owned(),
        ),
    ];

    let _ = launcher.update(Message::Ui(AppAction::FileFilterChanged(
        FileFilter::Images,
    )));
    assert_eq!(launcher.rows, vec![ResultRow::File(1)]);

    let _ = launcher.update(Message::Ui(AppAction::FileFilterChanged(
        FileFilter::Folders,
    )));
    assert_eq!(launcher.rows, vec![ResultRow::File(0)]);

    let _ = launcher.update(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
    assert_eq!(launcher.rows.len(), 3);
}

#[test]
fn global_file_request_opens_files_mode() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = false;

    let _ = launcher.apply_requests(pirsa_activation::Requests {
        files: true,
        ..pirsa_activation::Requests::default()
    });

    assert!(launcher.visible);
    assert_eq!(launcher.mode, Mode::Files);

    let _ = launcher.apply_requests(pirsa_activation::Requests {
        files: true,
        ..pirsa_activation::Requests::default()
    });

    assert_eq!(launcher.mode, Mode::Search);
}

#[test]
fn showing_while_visible_keeps_the_query() {
    let mut launcher = launcher_with_results(0);
    launcher.visible = true;
    launcher.query = "term".to_owned();

    let _ = launcher.update(Message::Ui(AppAction::ShowLauncher));

    assert!(launcher.visible);
    assert_eq!(launcher.query, "term");
}
