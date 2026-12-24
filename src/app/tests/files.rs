//! Headless tests for the launcher state machine.

use crate::app::*;
use pirsa_config::search_scope::{IndexPhase, IndexStatus};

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
