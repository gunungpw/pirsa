//! Headless Runtime tests for the Rune shell: driving `State`
//! through a bare `Runtime` the way `rune::run` drives the real app.

use pirsa::app::{
    AppAction, FileFilter, FileSortKey, Message, Mode, SettingsAction, SettingsCategory,
};
use pirsa_config::settings::{FontChoice, ThemeChoice};

use super::demo::{demo_file, demo_files, demo_scan};
use super::rows::file_extension_label;
use super::*;
use rune::{Env, Mods, Runtime};

fn env() -> Env {
    Env {
        system_dark: true,
        scale: 2.0,
    }
}

fn scanned_state() -> State {
    let mut s = State::for_test();
    s.apply(Message::ScanComplete {
        generation: 0,
        scan: demo_scan(),
    });
    s
}

/// A bare `Runtime` does not apply the `AppSpec` hooks
/// `rune::run` installs, and focus starts unset (the real app
/// autofocuses); mirror both here.
fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, SEARCH_WINDOW, env());
    rt.on_key = Some(on_key_preview);
    rt.state.query.edit_mut().focused = true;
    rt
}

fn key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

#[test]
fn typing_filters_the_real_scan() {
    let mut rt = runtime(scanned_state());
    rt.state
        .apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
    rt.state.query.set("cal");
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.rows().len(), 2, "Calculator + Calendar");
    assert!(rt.find("calculator").is_some(), "first match rendered");
    assert!(rt.find("calendar").is_some(), "second match rendered");
    assert!(rt.find("camera").is_none(), "non-match not rendered");
}

#[test]
fn arrow_keys_move_the_launcher_selection() {
    let mut rt = runtime(scanned_state());
    rt.frame(0.0);
    assert_eq!(rt.state.launcher.selected(), 0);

    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.launcher.selected(), 1);

    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.launcher.selected(), 2);

    rt.key(key(Key::Up));
    rt.frame(0.0);
    assert_eq!(rt.state.launcher.selected(), 1);
}

#[test]
fn files_mode_lists_entries_and_filters_folders() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenFiles));
    // Let the detached index's empty search land (40 ms
    // debounce) so it cannot clobber the injected entries.
    std::thread::sleep(Duration::from_millis(120));
    rt.state.drain_completions();
    rt.state.launcher.set_file_entries(demo_files());
    rt.state
        .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.mode(), Mode::Files);
    assert_eq!(rt.state.launcher.rows().len(), 4, "all demo files listed");
    let report_key = rt.state.launcher.file_search().entries()[0]
        .path_key()
        .to_owned();
    let photos_key = rt.state.launcher.file_search().entries()[1]
        .path_key()
        .to_owned();
    assert!(rt.find(&report_key).is_some(), "first file rendered");

    rt.state.apply(Message::Ui(AppAction::FileFilterChanged(
        FileFilter::Folders,
    )));
    // Let the removed rows' exit transition settle before
    // probing the presented tree.
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.launcher.rows().len(), 1, "only the photos folder");
    assert!(rt.find(&photos_key).is_some());
}

#[test]
fn file_extension_badges_are_short_or_file() {
    assert_eq!(
        file_extension_label(&demo_file(r"C:\x\a.pdf", false, 0, 0)),
        "PDF"
    );
    assert_eq!(
        file_extension_label(&demo_file(r"C:\x\a.verylong", false, 0, 0)),
        "FILE"
    );
    assert_eq!(
        file_extension_label(&demo_file(r"C:\x\folder", true, 0, 0)),
        "DIR"
    );
}

#[test]
fn files_empty_hint_waits_for_typing_to_settle() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenFiles));
    rt.state
        .apply(Message::Ui(AppAction::QueryChanged("zzzz".to_owned())));
    rt.state.query.set("zzzz");
    rt.frame(0.0);

    assert!(
        rt.find("empty-files-waiting").is_some(),
        "no-match hint is held back while typing"
    );
    assert!(rt.find("empty-files-no-match").is_none());

    std::thread::sleep(Duration::from_millis(300));
    rt.update(|s, _tx| {
        assert!(s.refresh_file_hint_deadline());
    });
    rt.frame(0.0);

    assert!(
        rt.find("empty-files-no-match").is_some(),
        "hint appears after the query settles"
    );
}

#[test]
fn files_tab_click_switches_filter_without_exit_transition() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenFiles));
    std::thread::sleep(Duration::from_millis(120));
    rt.state.drain_completions();
    rt.state.launcher.set_file_entries(demo_files());
    rt.state
        .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
    rt.frame(0.0);

    let report_key = rt.state.launcher.file_search().entries()[0]
        .path_key()
        .to_owned();
    let photos_key = rt.state.launcher.file_search().entries()[1]
        .path_key()
        .to_owned();
    assert!(rt.find(&report_key).is_some(), "all-filter row rendered");

    click(&mut rt, "file-filter-Folders");
    assert_eq!(
        rt.state.launcher.file_search().filter(),
        FileFilter::Folders
    );
    // Instant commit: removed rows are gone in the same frame instead
    // of lingering through an exit fade.
    assert!(
        rt.find(&report_key).is_none(),
        "removed row must not exit-fade after a tab click"
    );
    assert!(rt.find(&photos_key).is_some(), "folder row rendered");
    assert!(!rt.animating(), "tab switch must not start an animation");

    // Keyboard cycling (Ctrl+W) is the same tab switch: also instant.
    rt.key(KeyEvent {
        key: Key::Text("w".to_owned()),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.launcher.file_search().filter(),
        FileFilter::Documents
    );
    assert!(rt.find(&report_key).is_some(), "document row rendered");
    assert!(
        rt.find(&photos_key).is_none(),
        "folder row must not exit-fade after Ctrl+W"
    );
}

#[test]
fn files_toolbar_sort_button_toggles_sort() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenFiles));
    std::thread::sleep(Duration::from_millis(120));
    rt.state.drain_completions();
    rt.state.launcher.set_file_entries(demo_files());
    rt.state
        .apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
    rt.frame(0.0);

    assert!(rt.find("file-sort-size").is_some(), "sort control rendered");
    assert_eq!(
        rt.state.launcher.file_search().sort_key(),
        FileSortKey::Time
    );
    click(&mut rt, "file-sort-size");
    assert_eq!(
        rt.state.launcher.file_search().sort_key(),
        FileSortKey::Size
    );
    assert!(rt.state.launcher.file_search().sort_descending());
    click(&mut rt, "file-sort-size");
    assert!(!rt.state.launcher.file_search().sort_descending());

    click(&mut rt, "file-filter-Media");
    assert_eq!(rt.state.launcher.file_search().filter(), FileFilter::Media);
    assert!(rt.state.launcher.rows().is_empty(), "no media demo files");
}

#[test]
fn calculator_mode_evaluates_the_query() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenCalculator));
    rt.state
        .apply(Message::Ui(AppAction::QueryChanged("2+2".to_owned())));
    rt.state.query.set("2+2");
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.mode(), Mode::Calculator);
    let primary = rt
        .state
        .launcher
        .calculator()
        .result()
        .map_or_else(String::new, |result| result.primary.clone());
    assert!(primary.contains('4'), "2+2 evaluates, got {primary:?}");
    assert!(rt.find("calc-band").is_some(), "result band rendered");
}

#[test]
fn clipboard_mode_records_captures() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenClipboard));
    rt.state.apply(Message::ClipboardCaptured {
        text: "hello rune".to_owned(),
        sequence: 7,
    });
    rt.state.apply(Message::ClipboardCaptured {
        text: "second copy".to_owned(),
        sequence: 8,
    });
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.mode(), Mode::Clipboard);
    assert_eq!(rt.state.launcher.clipboard().entries().len(), 2);
    assert_eq!(rt.state.launcher.rows().len(), 2);
    assert!(rt.find("clip-0").is_some(), "newest entry rendered first");
}

fn settings_runtime(state: State) -> Runtime<State> {
    Runtime::new(state, settings::view, settings::SETTINGS_WINDOW, env())
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is presented"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn settings_nav_switches_panes() {
    let mut rt = settings_runtime(scanned_state());
    rt.frame(0.0);
    assert!(rt.find("category-Appearance").is_some());

    click(&mut rt, "category-Keybindings");
    assert_eq!(
        rt.state.launcher.settings_ui().category(),
        SettingsCategory::Keybindings
    );
    assert!(
        rt.find("binding-ToggleLauncher").is_some(),
        "keybindings pane rendered"
    );
}

#[test]
fn settings_theme_click_applies() {
    let mut rt = settings_runtime(scanned_state());
    rt.frame(0.0);
    click(&mut rt, "theme-preview-light");
    assert_eq!(rt.state.launcher.theme(), ThemeChoice::Light);
}

#[test]
fn settings_file_result_font_size_row_updates_setting() {
    let mut rt = settings_runtime(scanned_state());
    rt.frame(0.0);
    assert!(
        rt.find("file-font-size-value").is_some(),
        "file result font size control is rendered"
    );
    let before = rt.state.launcher.settings().file_result_font_size;

    rt.state
        .apply_settings(SettingsAction::FileResultFontSizeChanged(before + 1));
    rt.frame(0.0);
    assert_eq!(
        rt.state.launcher.settings().file_result_font_size,
        before + 1
    );
}

#[test]
fn settings_animations_toggle_disables_rune_motion() {
    let mut rt = settings_runtime(scanned_state());
    rt.frame(0.0);
    assert!(!rt.reduced_motion());

    click(&mut rt, "animations-toggle");
    rt.frame(0.0);
    assert!(!rt.state.launcher.settings().animations);
    assert!(rt.reduced_motion());

    click(&mut rt, "animations-toggle");
    rt.frame(0.0);
    assert!(rt.state.launcher.settings().animations);
    assert!(!rt.reduced_motion());
}

#[test]
fn launcher_applies_animations_setting() {
    let mut rt = runtime(scanned_state());
    rt.frame(0.0);
    assert!(!rt.reduced_motion());

    rt.update(|s, _| {
        s.apply_settings(SettingsAction::AnimationsChanged(false));
    });
    rt.frame(0.0);
    assert!(rt.reduced_motion());
}

#[test]
fn settings_recording_captures_a_chord() {
    let mut rt = settings_runtime(scanned_state());
    rt.frame(0.0);
    click(&mut rt, "category-Keybindings");
    click(&mut rt, "record-Refresh");
    assert_eq!(
        rt.state.launcher.settings_ui().recording(),
        Some(BindingAction::Refresh)
    );

    rt.key(KeyEvent {
        key: Key::Text("r".to_owned()),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
    });
    rt.frame(0.0);

    // Refresh is launcher-local, so the binding updates immediately.
    let chord = rt
        .state
        .launcher
        .settings()
        .binding(BindingAction::Refresh)
        .expect("refresh binding exists");
    assert!(chord.key.eq_ignore_ascii_case("r"), "recorded r: {chord:?}");
    assert!(
        chord.ctrl && chord.shift,
        "recorded chord keeps modifiers: {chord:?}"
    );
    assert_eq!(rt.state.launcher.settings_ui().recording(), None);
}

#[test]
fn settings_font_change_updates_rune_families() {
    let mut rt = runtime(scanned_state());
    rt.update(|s, tx| {
        s.apply_font_change(tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.font_families().0, "Cascadia Mono");

    rt.update(|s, tx| {
        s.apply_settings(SettingsAction::FontChanged(FontChoice::Georgia));
        s.apply_font_change(tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.font_families().0, "Georgia");
}

#[test]
fn unicode_mode_searches_and_copies_symbols() {
    let mut rt = runtime(scanned_state());
    rt.state.apply(Message::Ui(AppAction::OpenUnicode));
    rt.state
        .apply(Message::Ui(AppAction::QueryChanged("U+2192".to_owned())));
    rt.state.query.set("U+2192");
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.mode(), Mode::Unicode);
    assert_eq!(rt.state.launcher.rows().len(), 1);
    assert!(rt.find("unicode-2192").is_some(), "arrow row rendered");

    let effects = rt
        .state
        .launcher
        .update(Message::Ui(AppAction::CopyUnicode(0)))
        .into_effects();
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Clipboard(text) if text == "→")),
        "copy effect carries the symbol"
    );
}

#[test]
fn settings_escape_closes_the_settings_window() {
    let mut s = scanned_state();
    let id = WindowId::next();
    s.apply(Message::SettingsOpened(id));
    s.settings_window_id = Some(id);
    let mut rt = settings_runtime(s);
    rt.on_key = Some(settings::settings_on_key);
    rt.frame(0.0);

    rt.key(key(Key::Escape));
    rt.frame(0.0);

    assert_eq!(rt.state.launcher.settings_ui().window(), None);
    assert!(
        rt.state.pending_close_settings,
        "Escape asks the host to close the tracked settings window"
    );
}

#[test]
fn settings_hides_launcher_window_and_restores_it_on_close() {
    let mut s = scanned_state();
    s.apply(Message::Ui(AppAction::OpenCalculator));
    assert_eq!(s.launcher.mode(), Mode::Calculator);

    s.hide_launcher_for_settings();
    assert!(s.launcher_hidden_for_settings);
    assert!(s.launcher.visible(), "state visibility is untouched");
    assert_eq!(s.launcher.mode(), Mode::Calculator);

    s.restore_launcher_after_settings();
    assert!(!s.launcher_hidden_for_settings);
    assert_eq!(s.launcher.mode(), Mode::Calculator);
}

#[test]
fn alt_l_opens_files_mode() {
    let mut rt = runtime(scanned_state());
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Text("l".to_owned()),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    });
    rt.frame(0.0);
    assert_eq!(rt.state.launcher.mode(), Mode::Files);
}
