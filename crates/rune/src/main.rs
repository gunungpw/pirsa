//! Pirsa launcher (app-search mode) on the Rune UI framework.
//!
//! Port-in-progress on the `rune-ui` branch, mode by mode. This
//! increment wires the real framework-free `pirsa` state machine
//! (`Launcher`, `Message`/`Task`/`Effect`) into a Rune shell:
//!
//! - boot via `Launcher::boot_with_scope` (real app scan, file index
//!   worker, history loads as `Effect::Perform` futures)
//! - a tokio-backed effect host mirroring the GPUI shell's
//!   (`crates/gpui/src/lib.rs::execute_task`): `Perform` futures run
//!   on a shared multi-thread runtime, completions return through a
//!   channel that `poll` drains into `Launcher::update`
//! - the search box drives `AppAction::QueryChanged`; results are
//!   the launcher's own `rows()` over the scanned apps; Up/Down,
//!   PageUp/PageDown, Home/End, Enter, and Esc dispatch through
//!   `on_key_preview`; row clicks activate by stable search key;
//!   launches run through the launcher's own `Effect::Perform`
//!
//! Not ported yet: files/calculator/clipboard modes, settings
//! window, global hotkey/tray/single-instance (the window is
//! always-on-top-less and closes on Escape for now), fonts, and
//! window show/hide placement. Effects with no single-window
//! meaning yet (settings window, font loading) are acknowledged
//! and dropped; see README.md in this crate.
//!
//! `cargo run -p pirsa-rune` opens the window;
//! `cargo run -p pirsa-rune -- --snap pirsa-rune.png --scene demo`
//! renders the `demo` scene headlessly to PNG.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};

use pirsa::app::{AppAction, Effect, Launcher, Message, Task};
use pirsa_core::model::{AppEntry, LaunchTarget, ScanResult};
use pirsa_core::results::ResultRow;
use rune::tok::{self, type_};
use rune::{
    AppSpec, Cx, El, Key, KeyEvent, ScrollSpec, Spring, TextEdit, TextStyle, Tx, Waker, col, el,
    text, text_input,
};

/// Fixed row geometry: the scroll-keeping math in `scroll_selected`
/// needs a stride without reading layout back.
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
/// Approximate results-viewport height at the default window size,
/// for scroll-keeping before rune exposes viewport reads here.
const VIEW_H: f32 = 340.0;
const PAGE_ROWS: i32 = 10;

/// Shared tokio runtime for `Effect::Perform` futures, mirroring
/// the GPUI shell's host (`crates/gpui/src/lib.rs::runtime`).
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn runtime() -> &'static tokio::runtime::Handle {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("pirsa-ui")
                .build()
                .expect("could not start the UI runtime")
        })
        .handle()
}

struct State {
    launcher: Launcher,
    /// The search field's text; mirrored into the launcher on edit
    /// (see `pending_query`).
    query: TextEdit,
    /// Completions from `Effect::Perform` futures running on `runtime()`.
    completions: Receiver<Message>,
    sender: Sender<Message>,
    /// Set by `setup`; invoked from worker threads so `poll` drains.
    waker: Option<Waker>,
    /// Boot task held until `setup` so spawns can wake the loop.
    boot_task: Option<Task>,
    /// Query text edited in the Rune field, not yet dispatched.
    pending_query: Option<String>,
    /// An `Effect::FocusInput` arrived outside a frame handler.
    want_focus: bool,
    /// `Effect::Exit` or window-close arrived; `poll` quits.
    exited: bool,
    /// Last scroll offset requested for the results viewport.
    scroll_top: f32,
}

impl State {
    /// Production boot: real settings/scope, real index worker,
    /// real app scan (all as launcher tasks once `setup` runs).
    fn boot() -> Self {
        let (settings, scope) = pirsa_config::load_settings_and_scope();
        // No hotkey/tray shell on this branch yet: start visible.
        pirsa_platform::set_start_visible(true);
        let (launcher, task) = Launcher::boot_with_scope(settings, scope);
        let (sender, completions) = channel();
        Self {
            launcher,
            query: TextEdit::default(),
            completions,
            sender,
            waker: None,
            boot_task: Some(task),
            pending_query: None,
            want_focus: false,
            exited: false,
            scroll_top: 0.0,
        }
    }

    /// Test boot: detached index, temp persistence, no tasks.
    #[cfg(test)]
    fn for_test() -> Self {
        let (sender, completions) = channel();
        Self {
            launcher: Launcher::empty(pirsa_config::settings::Settings::default()),
            query: TextEdit::default(),
            completions,
            sender,
            waker: None,
            boot_task: None,
            pending_query: None,
            want_focus: false,
            exited: false,
            scroll_top: 0.0,
        }
    }

    fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
        if let Some(task) = self.boot_task.take() {
            self.execute(task);
        }
    }

    /// Feed one message to the state machine and host its effects.
    fn apply(&mut self, message: Message) {
        let task = self.launcher.update(message);
        self.execute(task);
    }

    /// The Rune counterpart of the GPUI `EffectHost`: run `Perform`
    /// futures off-thread and route completions back through the
    /// channel; fold the rest into flags `poll` acts on.
    fn execute(&mut self, task: Task) {
        for effect in task.into_effects() {
            match effect {
                Effect::Perform(future) => {
                    let sender = self.sender.clone();
                    let waker = self.waker.clone();
                    runtime().spawn(async move {
                        let message = future.await;
                        if sender.send(message).is_ok()
                            && let Some(wake) = waker
                        {
                            wake();
                        }
                    });
                }
                Effect::FocusInput => self.want_focus = true,
                // Single-window prototype: hide (CloseWindow) == quit
                // until the tray/hotkey shell exists.
                Effect::Exit | Effect::CloseWindow(_) => self.exited = true,
                Effect::Clipboard(text) => {
                    pirsa_config::util::log(format!(
                        "rune shell: clipboard write not wired yet ({} chars)",
                        text.chars().count()
                    ));
                }
                // No second window, no GPUI fonts on this branch yet.
                Effect::OpenLauncherWindow { .. }
                | Effect::OpenSettingsWindow { .. }
                | Effect::FocusWindow(_)
                | Effect::SetWindowMode(..)
                | Effect::LoadFont(_) => {}
            }
        }
    }

    /// Drain finished `Perform` futures into the state machine.
    /// Returns true when anything was applied.
    fn drain_completions(&mut self) -> bool {
        let mut pending = Vec::new();
        while let Ok(message) = self.completions.try_recv() {
            pending.push(message);
        }
        let changed = !pending.is_empty();
        for message in pending {
            let task = self.launcher.update(message);
            self.execute(task);
        }
        changed
    }
}

fn setup(s: &mut State, waker: Waker) {
    s.attach(waker);
}

/// Runs at frame start: async completions, query edits queued by
/// the text field, deferred focus, and quit requests.
fn poll(s: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain_completions();

    if let Some(query) = s.pending_query.take()
        && query != s.launcher.query()
    {
        let task = s
            .launcher
            .update(Message::Ui(AppAction::QueryChanged(query)));
        s.execute(task);
        changed = true;
    }

    if s.want_focus {
        s.want_focus = false;
        tx.focus("query", false);
        changed = true;
    }

    if s.exited {
        tx.quit();
    }

    changed
}

/// Keep the selected row inside the results viewport.
fn scroll_selected(s: &mut State, tx: &mut Tx) {
    let top = s.launcher.selected() as f32 * (ROW_H + ROW_GAP);
    let bottom = top + ROW_H;
    let to = if top < s.scroll_top {
        top
    } else if bottom > s.scroll_top + VIEW_H {
        bottom - VIEW_H
    } else {
        return;
    };
    s.scroll_top = to;
    tx.scroll_to_with("results", 0.0, to, Spring::new(0.18, 0.0));
}

/// Capture-phase keys on the root element: runs even while the
/// search field has focus (and is skipped during IME composition,
/// so Enter still commits a preedit), then consumes the key.
fn on_key_preview(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let action = match e.key {
        Key::Down => AppAction::Navigate(1),
        Key::Up => AppAction::Navigate(-1),
        Key::PageDown => AppAction::Navigate(PAGE_ROWS),
        Key::PageUp => AppAction::Navigate(-PAGE_ROWS),
        Key::Home => AppAction::Navigate(-1_000_000),
        Key::End => AppAction::Navigate(1_000_000),
        Key::Enter => AppAction::ActivateSelected,
        Key::Escape => AppAction::Hide,
        _ => return false,
    };
    let task = s.launcher.update(Message::Ui(action));
    s.execute(task);
    scroll_selected(s, tx);
    true
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let launcher = &s.launcher;

    let input = text_input(&s.query, TextStyle::new(15.0, 400.0).lh(22.0))
        .key("query")
        .label("Search")
        .w_full()
        .single_line()
        .autofocus()
        .on_edit(|s: &mut State| {
            s.pending_query = Some(s.query.text.clone());
            &mut s.query
        });

    let mut rows = col().key("rows").w_full().gap(ROW_GAP);
    for (position, row) in launcher.rows().iter().enumerate() {
        let label = match row {
            ResultRow::App(index) => launcher
                .apps()
                .get(*index)
                .map_or_else(|| "?".to_owned(), |app| app.name().to_owned()),
            ResultRow::File(_) => "(file result — files mode is not ported yet)".to_owned(),
            ResultRow::Clipboard(_) => {
                "(clipboard entry — clipboard mode is not ported yet)".to_owned()
            }
        };
        let selected = position == launcher.selected();
        let row_el = el()
            .key(format!("row-{position}"))
            .w_full()
            .h(ROW_H)
            .px(12.0)
            .items_center()
            .radius(6.0)
            .fill(if selected { tok::accent(0, true) } else { t.bg })
            .on_press(move |s: &mut State| {
                if let Some(ResultRow::App(index)) = s.launcher.rows().get(position).copied()
                    && let Some(app) = s.launcher.apps().get(index)
                {
                    let key = app.search_key().to_owned();
                    s.apply(Message::Ui(AppAction::Activate(key)));
                }
            })
            .child(text(label).color(if selected { t.bg } else { t.text }));
        rows = rows.child(row_el);
    }

    let status = if launcher.indexing() {
        "Indexing apps…".to_owned()
    } else if let Some(error) = launcher.error() {
        error.to_owned()
    } else if let Some(warning) = launcher.warning() {
        warning.to_owned()
    } else {
        format!(
            "{} app(s) · {} result(s)",
            launcher.apps().len(),
            launcher.rows().len()
        )
    };

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .px(20.0)
        .py(16.0)
        .gap(12.0)
        .on_key_preview(on_key_preview)
        .child(text("Pirsa").font(type_::TITLE).color(t.text))
        .child(input)
        .child(
            col()
                .key("results")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .child(text(status).color(t.text))
}

/// Deterministic stand-in scan for the `demo` snapshot scene and
/// the headless tests (real launches never run from these).
fn demo_scan() -> ScanResult {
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

/// Snapshot-only: swap in the detached test launcher so the PNG
/// is deterministic regardless of the host's real app scan.
fn demo_scene(s: &mut State) {
    s.launcher = Launcher::empty(pirsa_config::settings::Settings::default());
    s.apply(Message::ScanComplete {
        generation: 0,
        scan: demo_scan(),
    });
    s.apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
    s.query = TextEdit::new("cal");
    s.pending_query = None;
}

fn main() {
    if let Some(code) = pirsa::cli::run_from_args() {
        std::process::exit(code);
    }

    rune::run(AppSpec::<State> {
        setup: Some(setup),
        poll: Some(poll),
        // Same handler as the root's `on_key_preview`: preview covers
        // keys while the search field is focused; this fallback
        // covers the unfocused case. A consumed preview never
        // reaches the fallback, so navigation cannot double-fire.
        on_key: Some(on_key_preview),
        scenes: &[("demo", demo_scene)],
        ..AppSpec::new("Pirsa", (720.0, 520.0), State::boot, view)
    });
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn typing_filters_the_real_scan() {
        let mut rt = Runtime::new(scanned_state(), view, (720.0, 520.0), env());
        rt.state
            .apply(Message::Ui(AppAction::QueryChanged("cal".to_owned())));
        rt.state.query = TextEdit::new("cal");
        rt.frame(0.0);

        assert_eq!(rt.state.launcher.rows().len(), 2, "Calculator + Calendar");
        assert!(rt.find("row-0").is_some(), "first match rendered");
        assert!(rt.find("row-1").is_some(), "second match rendered");
        assert!(rt.find("row-2").is_none(), "no third row rendered");
    }

    #[test]
    fn arrow_keys_move_the_launcher_selection() {
        let mut rt = Runtime::new(scanned_state(), view, (720.0, 520.0), env());
        // A bare `Runtime` does not apply the `AppSpec` hooks
        // `rune::run` installs, and focus starts unset (the real
        // app autofocuses); mirror both here.
        rt.on_key = Some(on_key_preview);
        rt.state.query.focused = true;
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 0);

        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 1);

        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 2);

        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.launcher.selected(), 1);
    }
}
