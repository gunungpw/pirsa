//! Headless view tests for the launcher and settings windows.

use super::*;
use pirsa_calc::{CalcKind, CalcResult, CalcSpan, CalcSpanKind};
use pirsa_config::search_scope::DriveKind;
use pirsa_config::settings::Settings;
use pirsa_core::LaunchTarget;

fn empty_scope() -> &'static SearchScope {
    static SCOPE: OnceLock<SearchScope> = OnceLock::new();

    SCOPE.get_or_init(SearchScope::default)
}

fn notepad() -> AppEntry {
    AppEntry::new(
        "Notepad".to_owned(),
        "Start Menu".to_owned(),
        LaunchTarget::Shell("test:notepad".to_owned()),
    )
}

fn app_state<'a>(apps: &'a [AppEntry], rows: &'a [ResultRow], theme: &'a Theme) -> ViewState<'a> {
    ViewState {
        mode: Mode::Search,
        apps,
        rows,
        calc: None,
        calc_error: None,
        calc_history: &[],
        files: &[],
        scope: empty_scope(),
        drives: &[],
        exclude_draft: "",
        index_status: IndexStatus::default(),
        query: "",
        selected: 0,
        hotkey: HotkeyStatus::Ready,
        error: None,
        warning: None,
        indexing: false,
        result_limit: MAX_RESULTS,
        theme,
        font: Font::with_name("Segoe UI"),
        app_name_font: Font::with_name("Segoe UI"),
        category_font: Font::with_name("Segoe UI"),
    }
}

#[test]
fn launcher_rows_hide_the_app_location() {
    let apps = [notepad()];
    let rows = [ResultRow::App(0)];
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(view(app_state(&apps, &rows, &theme)));

    assert!(ui.find("Notepad").is_ok());
    assert!(
        ui.find("Start Menu").is_err(),
        "the location hint should not crowd the result row"
    );
    assert!(ui.find("Windows app").is_ok());
}

#[test]
fn launcher_rows_can_be_activated_headlessly() {
    let apps = [notepad()];
    let rows = [ResultRow::App(0)];
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(view(app_state(&apps, &rows, &theme)));

    assert!(ui.find("Notepad").is_ok());
    ui.click("Notepad")
        .expect("Notepad row should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::Activate(key) if key == "notepad")),
        "clicking the row should activate the app by its stable key"
    );
}

#[test]
fn settings_button_opens_settings_headlessly() {
    let apps = [notepad()];
    let rows = [ResultRow::App(0)];
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(view(app_state(&apps, &rows, &theme)));

    ui.click("Settings")
        .expect("Settings button should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::OpenSettings)),
        "clicking Settings should emit OpenSettings"
    );
}

#[test]
fn index_warning_is_shown_in_the_footer() {
    let apps = [notepad()];
    let rows = [ResultRow::App(0)];
    let theme = Theme::Dark;
    let mut state = app_state(&apps, &rows, &theme);
    state.warning = Some("Windows apps could not be indexed.");

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Windows apps could not be indexed.").is_ok());
}

#[test]
fn directory_rows_are_clickable_headlessly() {
    let apps = [];
    let rows = [ResultRow::File(0)];
    let theme = Theme::Dark;
    let files = [FileEntry::new(
        PathBuf::from("C:\\Users\\me\\Documents\\reports"),
        "reports".to_owned(),
        true,
        0,
        0,
        "path:c:\\users\\me\\documents\\reports".to_owned(),
    )];

    let mut state = app_state(&apps, &rows, &theme);
    state.files = &files;
    state.query = ":report";

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Files").is_ok());
    assert!(ui.find("reports").is_ok());
    assert!(ui.find("Folder").is_ok(), "a directory is labelled Folder");
    ui.click("reports")
        .expect("a directory row should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages.iter().any(|message| matches!(
            message,
            Message::ActivateFile(path) if path.ends_with("reports")
        )),
        "clicking a directory row should emit ActivateFile for that path"
    );
}

#[test]
fn file_rows_are_clickable_headlessly() {
    let apps = [];
    let rows = [ResultRow::File(0)];
    let theme = Theme::Dark;
    let files = [FileEntry::new(
        PathBuf::from("C:\\Users\\me\\Documents\\annual-report.txt"),
        "annual-report.txt".to_owned(),
        false,
        12,
        0,
        "path:c:\\users\\me\\documents\\annual-report.txt".to_owned(),
    )];

    let mut state = app_state(&apps, &rows, &theme);
    state.files = &files;
    state.query = ":report";

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Files").is_ok());
    assert!(ui.find("annual-report.txt").is_ok());
    ui.click("annual-report.txt")
        .expect("a file row should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages.iter().any(|message| matches!(
            message,
            Message::ActivateFile(path) if path.ends_with("annual-report.txt")
        )),
        "clicking a file row should emit ActivateFile for that path"
    );
}

#[test]
fn file_mode_uses_the_files_label() {
    let apps = [notepad()];
    let rows = [ResultRow::File(0)];
    let theme = Theme::Dark;
    let files = [FileEntry::new(
        PathBuf::from("C:\\Users\\me\\Documents\\notes"),
        "notes".to_owned(),
        true,
        0,
        0,
        "path:c:\\users\\me\\documents\\notes".to_owned(),
    )];

    let mut state = app_state(&apps, &rows, &theme);
    state.files = &files;
    state.query = ":note";

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Files").is_ok(), "file mode has its own heading");
    assert!(ui.find("1 FOUND").is_ok());
    assert!(ui.find("notes").is_ok(), "the directory row is listed");
    assert!(ui.find("Notepad").is_err(), "app rows are not shown");
    assert!(ui.find("All apps").is_err());
}

#[test]
fn a_bare_trigger_labels_the_recent_list() {
    let apps = [];
    let rows = [ResultRow::File(0)];
    let theme = Theme::Dark;
    let files = [FileEntry::new(
        PathBuf::from("C:\\Users\\me\\Documents\\annual-report.txt"),
        "annual-report.txt".to_owned(),
        false,
        12,
        0,
        "file:c:\\users\\me\\documents\\annual-report.txt".to_owned(),
    )];

    let mut state = app_state(&apps, &rows, &theme);
    state.files = &files;
    state.query = ":";

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("1 RECENT").is_ok());
    assert!(ui.find("annual-report.txt").is_ok());
}

#[test]
fn calculator_mode_renders_numbat_result_and_copies() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;
    let calc = CalcResult {
        kind: CalcKind::Math,
        expression: "2 + 2".to_owned(),
        expression_spans: Vec::new(),
        primary: "4".to_owned(),
        detail: String::new(),
        copy_text: "4".to_owned(),
    };

    let mut state = app_state(&apps, &rows, &theme);
    state.mode = Mode::Calculator;
    state.query = "2 + 2";
    state.calc = Some(&calc);

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Calculator").is_ok());
    assert!(ui.find("ENTER TO COPY").is_ok());
    assert!(ui.find("2 + 2").is_ok());
    assert!(ui.find("4").is_ok());
    assert!(ui.find("Expression").is_ok());
    assert!(ui.find("Result").is_ok());
    ui.click("4")
        .expect("the calculator result should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::CopyCalc))
    );
}

#[test]
fn calculator_mode_without_input_shows_placeholder_halves() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;

    let mut state = app_state(&apps, &rows, &theme);
    state.mode = Mode::Calculator;

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Expression").is_ok());
    assert!(ui.find("Result").is_ok());
    assert!(ui.find("...").is_ok());
    assert!(
        ui.find("Numbat is ready").is_err(),
        "the old empty-state hint should be replaced by the split card"
    );
}

#[test]
fn calculator_renders_the_pretty_printed_expression_spans() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;
    let calc = CalcResult {
        kind: CalcKind::Unit,
        expression: "2 inch + 3 foot".to_owned(),
        expression_spans: vec![
            CalcSpan {
                kind: CalcSpanKind::Value,
                text: "2".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Text,
                text: " ".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Unit,
                text: "inch".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Operator,
                text: " + ".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Value,
                text: "3".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Text,
                text: " ".to_owned(),
            },
            CalcSpan {
                kind: CalcSpanKind::Unit,
                text: "foot".to_owned(),
            },
        ],
        primary: "38 in".to_owned(),
        detail: String::new(),
        copy_text: "38 in".to_owned(),
    };

    let mut state = app_state(&apps, &rows, &theme);
    state.mode = Mode::Calculator;
    state.calc = Some(&calc);

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Expression").is_ok());
    assert!(ui.find("38 in").is_ok());
    assert!(ui.find("Result").is_ok());
}

#[test]
fn calculator_history_shows_expression_and_result_rows() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;
    let history = [
        CalcResult {
            kind: CalcKind::Math,
            expression: "2 + 2".to_owned(),
            expression_spans: Vec::new(),
            primary: "4".to_owned(),
            detail: String::new(),
            copy_text: "4".to_owned(),
        },
        CalcResult {
            kind: CalcKind::Unit,
            expression: "1 inch to cm".to_owned(),
            expression_spans: Vec::new(),
            primary: "2.54 cm".to_owned(),
            detail: String::new(),
            copy_text: "2.54 cm".to_owned(),
        },
    ];

    let mut state = app_state(&apps, &rows, &theme);
    state.mode = Mode::Calculator;
    state.calc_history = &history;

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("History").is_ok());
    assert!(ui.find("2 RECENT").is_ok());
    assert!(ui.find("2 + 2").is_ok());
    assert!(ui.find("1 inch to cm").is_ok());
    ui.click("2.54 cm")
        .expect("a history row should be clickable");

    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::CopyCalcHistory(1))),
        "clicking the second history row should copy that entry: {messages:?}"
    );
}

#[test]
fn calculator_mode_shows_errors() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;

    let mut state = app_state(&apps, &rows, &theme);
    state.mode = Mode::Calculator;
    state.query = "2 / 0";
    state.calc_error = Some("Division by zero");

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Calculator").is_ok());
    assert!(ui.find("ERROR").is_ok());
    assert!(ui.find("Calculation error").is_ok());
    assert!(ui.find("Division by zero").is_ok());
}

#[test]
fn a_bare_trigger_shows_the_file_hint() {
    let apps = [];
    let rows = [];
    let theme = Theme::Dark;
    let mut state = app_state(&apps, &rows, &theme);
    state.query = ":";

    let mut ui = iced_tester::test::simulator(view(state));

    assert!(ui.find("Type a file or folder name after “:”").is_ok());
}

fn settings_state<'a>(
    settings: &'a Settings,
    scope: &'a SearchScope,
    drives: &'a [DriveDetails],
    index_status: IndexStatus,
    theme: &'a Theme,
    notice: Option<&'a str>,
    category: SettingsCategory,
) -> SettingsView<'a> {
    SettingsView {
        settings,
        fonts: FontChoice::ALL,
        scope,
        drives,
        trigger_draft: &scope.trigger,
        exclude_draft: "",
        index_status,
        theme,
        notice,
        usage_rows: &[],
        confirm_reset_usage: false,
        recording: None,
        category,
    }
}

#[test]
fn emphasis_weights_preserve_installed_families() {
    use iced::font::{Family, Weight};

    let segoe = semibold_font(Font::with_name("Segoe UI"));
    assert_eq!(segoe.weight, Weight::Semibold);

    for family in ["Arial", "Consolas", "Georgia"] {
        let emphasized = semibold_font(Font::with_name(family));

        assert_eq!(
            emphasized.weight,
            Weight::Medium,
            "{family} needs a weight that keeps its family"
        );
        assert_eq!(emphasized.family, Family::Name(family));
    }

    // Segoe UI Variable is registered at 400/500 only.
    let variable = semibold_font(Font::with_name("Segoe UI Variable"));
    assert_eq!(variable.weight, Weight::Medium);
    assert_eq!(
        bold_font(Font::with_name("Segoe UI Variable")).weight,
        Weight::Medium
    );
}

#[test]
fn available_fonts_only_contain_real_choices() {
    let available = available_fonts();

    assert!(!available.is_empty(), "the system should expose some fonts");
    assert!(
        available.contains(&FontChoice::SegoeUi),
        "Segoe UI is part of Windows"
    );
    assert!(
        available
            .iter()
            .all(|choice| FontChoice::ALL.contains(choice)),
        "the picker must not invent font choices"
    );
}

#[test]
fn settings_view_builds_and_closes_headlessly() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &[],
        IndexStatus::default(),
        &theme,
        None,
        SettingsCategory::default(),
    )));

    // First column lists every category.
    for category in SettingsCategory::ALL {
        assert!(
            ui.find(category.label()).is_ok(),
            "the category column should list {}",
            category.label()
        );
    }

    // Second column shows only the selected category.
    assert!(ui.find("UI font").is_ok());
    assert!(ui.find("App name font").is_ok());
    assert!(ui.find("Category font").is_ok());
    assert!(ui.find("Theme").is_ok());
    assert!(ui.find("Preview").is_ok());
    assert!(ui.find("Global hotkey").is_err());
    assert!(ui.find("Scope").is_err());

    ui.click("Close").expect("Close button should be clickable");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, SettingsMessage::Close)),
        "clicking Close should emit SettingsMessage::Close"
    );
}

#[test]
fn settings_category_column_switches_the_detail_column() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &[],
        IndexStatus::default(),
        &theme,
        None,
        SettingsCategory::Appearance,
    )));

    ui.click("File search")
        .expect("File search should be a category button");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages.iter().any(|message| matches!(
            message,
            SettingsMessage::CategorySelected(SettingsCategory::FileSearch)
        )),
        "clicking a category should emit CategorySelected for it"
    );

    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &[],
        IndexStatus::default(),
        &theme,
        None,
        SettingsCategory::FileSearch,
    )));

    assert!(ui.find("Trigger").is_ok());
    assert!(ui.find("Scope").is_ok());
    assert!(ui.find("Search depth").is_ok());
    assert!(ui.find("UI font").is_err());
    assert!(ui.find("Preview").is_err());
}

#[test]
fn settings_view_lists_drives_and_index_state() {
    let settings = Settings::default();
    let scope = SearchScope {
        drives: DriveMode::Selected(vec!['D']),
        ..SearchScope::default()
    };
    let drives = [
        DriveDetails {
            info: pirsa_config::search_scope::DriveInfo {
                letter: 'C',
                kind: DriveKind::Fixed,
            },
            label: "System".to_owned(),
            free_bytes: 10 * 1024 * 1024 * 1024,
            total_bytes: 100 * 1024 * 1024 * 1024,
        },
        DriveDetails {
            info: pirsa_config::search_scope::DriveInfo {
                letter: 'D',
                kind: DriveKind::Fixed,
            },
            label: "Work".to_owned(),
            free_bytes: 20 * 1024 * 1024 * 1024,
            total_bytes: 200 * 1024 * 1024 * 1024,
        },
    ];
    let theme = Theme::Dark;
    let status = IndexStatus {
        ready: true,
        building: false,
        entries: 1234,
    };

    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &drives,
        status,
        &theme,
        None,
        SettingsCategory::FileSearch,
    )));

    let system = drives[0].summary();
    let work = drives[1].summary();
    assert!(ui.find(system.as_str()).is_ok());
    assert!(ui.find(work.as_str()).is_ok());
    assert!(ui.find("1234 entries indexed").is_ok());
}

#[test]
fn settings_view_lists_maintenance_actions_and_usage_headlessly() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let usage = [
        UsageRow {
            label: "Notepad".to_owned(),
            launches: 5,
        },
        UsageRow {
            label: "C:\\work\\notes.txt".to_owned(),
            launches: 3,
        },
    ];
    let status = IndexStatus {
        ready: true,
        building: false,
        entries: 1234,
    };
    let mut ui = iced_tester::test::simulator(settings_view(SettingsView {
        settings: &settings,
        fonts: FontChoice::ALL,
        scope: &scope,
        drives: &[],
        trigger_draft: &scope.trigger,
        exclude_draft: "",
        index_status: status,
        theme: &theme,
        notice: None,
        usage_rows: &usage,
        confirm_reset_usage: false,
        recording: None,
        category: SettingsCategory::Maintenance,
    }));

    assert!(ui.find("1234 entries indexed").is_ok());
    assert!(ui.find("Reset history…").is_ok());
    assert!(ui.find("Most used").is_ok());
    assert!(ui.find("Notepad").is_ok());
    assert!(ui.find("5 launches").is_ok());
    assert!(ui.find("C:\\work\\notes.txt").is_ok());
    assert!(ui.find("3 launches").is_ok());

    ui.click("Reset history…")
        .expect("reset should ask for confirmation");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, SettingsMessage::ResetUsageRequested)),
        "reset should emit ResetUsageRequested"
    );
}

#[test]
fn settings_maintenance_confirmation_emits_reset_or_cancel() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(settings_view(SettingsView {
        settings: &settings,
        fonts: FontChoice::ALL,
        scope: &scope,
        drives: &[],
        trigger_draft: &scope.trigger,
        exclude_draft: "",
        index_status: IndexStatus::default(),
        theme: &theme,
        notice: None,
        usage_rows: &[],
        confirm_reset_usage: true,
        recording: None,
        category: SettingsCategory::Maintenance,
    }));

    assert!(ui.find("Clear all launch history?").is_ok());
    ui.click("Reset")
        .expect("the confirmation should provide a Reset button");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, SettingsMessage::ResetUsageConfirmed)),
        "Reset should emit ResetUsageConfirmed"
    );

    let mut ui = iced_tester::test::simulator(settings_view(SettingsView {
        settings: &settings,
        fonts: FontChoice::ALL,
        scope: &scope,
        drives: &[],
        trigger_draft: &scope.trigger,
        exclude_draft: "",
        index_status: IndexStatus::default(),
        theme: &theme,
        notice: None,
        usage_rows: &[],
        confirm_reset_usage: true,
        recording: None,
        category: SettingsCategory::Maintenance,
    }));

    ui.click("Cancel")
        .expect("the confirmation should provide a Cancel button");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, SettingsMessage::ResetUsageCancelled)),
        "Cancel should emit ResetUsageCancelled"
    );
}

#[test]
fn settings_view_shows_hotkey_notice_headlessly() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let notice = "Ctrl+Space is already in use; select another hotkey.";
    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &[],
        IndexStatus::default(),
        &theme,
        Some(notice),
        SettingsCategory::Keybindings,
    )));

    assert!(ui.find(notice).is_ok());
    assert!(ui.find("Toggle launcher").is_ok());
    assert!(ui.find("Calculator").is_ok());
}

#[test]
fn settings_header_drags_the_borderless_window_headlessly() {
    let settings = Settings::default();
    let scope = SearchScope::default();
    let theme = Theme::Dark;
    let mut ui = iced_tester::test::simulator(settings_view(settings_state(
        &settings,
        &scope,
        &[],
        IndexStatus::default(),
        &theme,
        None,
        SettingsCategory::default(),
    )));

    ui.click("Changes apply immediately.")
        .expect("the header should be a drag handle");

    let messages: Vec<SettingsMessage> = ui.into_messages().collect();
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, SettingsMessage::DragWindow)),
        "pressing the header should emit SettingsMessage::DragWindow"
    );
}
