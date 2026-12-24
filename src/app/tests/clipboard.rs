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
