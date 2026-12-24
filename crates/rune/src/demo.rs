//! Deterministic demo data and snapshot scenes (--snap). These
//! swap in a detached test launcher so rendered PNGs and headless
//! tests are reproducible regardless of the host machine.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pirsa::app::{AppAction, FileFilter, Launcher, Message};
use pirsa_config::settings::Settings;
use pirsa_core::model::{AppEntry, LaunchTarget, ScanResult};
use pirsa_rank::ids::file_item_id_from_display;
use pirsa_store::EntryMeta;

use super::State;

/// Deterministic stand-in scan for the `demo` snapshot scene and
/// the headless tests (real launches never run from these).
pub(crate) fn demo_scan() -> ScanResult {
    let names = [
        "Calculator",
        "Calendar",
        "Camera",
        "Terminal",
        "Text Editor",
        "Visual Studio Code",
        "Firefox",
        "File Explorer",
    ];
    ScanResult {
        apps: names
            .iter()
            .map(|name| {
                AppEntry::new(
                    (*name).to_owned(),
                    LaunchTarget::Shell(format!("test:{name}")),
                )
            })
            .collect(),
        warning: None,
    }
}

pub(crate) fn demo_file(display: &str, is_dir: bool, size: u64, mtime: i64) -> Arc<EntryMeta> {
    Arc::new(EntryMeta {
        item_id: file_item_id_from_display(display),
        name: Path::new(display).file_name().map_or_else(
            || display.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        display: display.to_owned(),
        is_dir,
        size,
        mtime,
        indexed_at: 0,
    })
}

pub(crate) fn demo_files() -> Vec<Arc<EntryMeta>> {
    vec![
        demo_file(
            r"C:\Users\me\Documents\report.pdf",
            false,
            2_516_582,
            1_780_000_000,
        ),
        demo_file(r"C:\Users\me\Documents\photos", true, 0, 1_770_000_000),
        demo_file(r"C:\Users\me\code\main.rs", false, 24_576, 1_785_000_000),
        demo_file(
            r"C:\Users\me\Pictures\cat.png",
            false,
            421_888,
            1_760_000_000,
        ),
    ]
}

/// Snapshot scenes swap in the detached test launcher so PNGs are
/// deterministic regardless of the host's real scans/index.
pub(crate) fn demo_scene(s: &mut State) {
    s.launcher = Launcher::empty(Settings::default());
    s.apply(Message::ScanComplete {
        generation: 0,
        scan: demo_scan(),
    });
    s.apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
    s.query.set("cal");
}

pub(crate) fn files_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenFiles));
    s.apply(Message::Ui(AppAction::QueryChanged(String::new())));
    s.query.clear();
    // Let the detached index's empty searches land (40 ms
    // debounce) so they cannot clobber the injected entries,
    // then inject and refilter last.
    std::thread::sleep(Duration::from_millis(150));
    s.drain_completions();
    s.launcher.set_file_entries(demo_files());
    s.apply(Message::Ui(AppAction::FileFilterChanged(FileFilter::All)));
}

pub(crate) fn calculator_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenCalculator));
    s.apply(Message::Ui(AppAction::QueryChanged(
        "2 inch to cm".to_owned(),
    )));
    s.query.set("2 inch to cm");
}

pub(crate) fn clipboard_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenClipboard));
    s.apply(Message::Ui(AppAction::QueryChanged(String::new())));
    s.query.clear();
    for (sequence, text) in [
        (1, "release notes draft"),
        (2, "https://example.com/rune"),
        (3, "fn main() { rune::run(spec) }"),
    ] {
        s.apply(Message::ClipboardCaptured {
            text: text.to_owned(),
            sequence,
        });
    }
}

pub(crate) fn unicode_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenUnicode));
    s.apply(Message::Ui(AppAction::QueryChanged(
        "rightwards arrow".to_owned(),
    )));
    s.query.set("rightwards arrow");
}

/// Snapshot scene: request Settings through the real action path
/// so `poll` opens the shared settings window.
pub(crate) fn settings_scene(s: &mut State) {
    demo_scene(s);
    s.apply(Message::Ui(AppAction::OpenSettings));
}
