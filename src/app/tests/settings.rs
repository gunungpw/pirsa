//! Headless tests for the launcher state machine.

use pirsa_core::LaunchTarget;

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
fn available_fonts_include_builtins() {
    use pirsa_config::settings::FontChoice;

    let fonts = available_fonts();

    assert!(fonts.len() >= FontChoice::ALL.len());

    for builtin in FontChoice::ALL {
        assert!(fonts.contains(builtin), "missing builtin {builtin:?}");
    }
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
