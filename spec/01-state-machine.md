# RFC 0001: Application State Machine (`pirsa` library)

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `src/lib.rs`, `src/app.rs`, `src/app/*.rs`, `src/cli.rs`.
This crate has no GUI dependency; it is the single source of truth for
application behavior. Rendering and OS effects live in `pirsa-rune`
(RFC 0005) and `pirsa-platform` (RFC 0004).

## 1. Responsibilities

- Own all launcher/settings state in one `Launcher` struct and mutate it
  only through `Launcher::update(Message) -> Task` (`src/app.rs:1123`).
- Describe side effects declaratively (`Effect`) instead of performing
  them; the Rune shell executes them (RFC 0005 §3).
- Run asynchronous work (scans, file searches, launches, file writes,
  folder picker, hotkey changes) as `Task::perform` futures whose
  completions re-enter as `Message`s, each generation-stamped so stale
  results are discarded.
- Own CLI maintenance commands (`src/cli.rs`) — parsed before any GUI or
  single-instance logic in `main` (RFC 0005 §2).

Non-responsibilities: rendering, window management, Win32 calls (all via
effects/platform), durable index storage (delegated to `pirsa-index`).

## 2. Key components and relationships

### 2.1 `Launcher` and its sub-states (`src/app.rs:551-603`)

One `Launcher` per process in production, shared between the launcher and
settings windows as `Rc<RefCell<Launcher>>` on the UI thread (RFC 0005 §4).
Field groups:

| Group | Type | Owns |
|---|---|---|
| Core (not yet sub-stated) | inline fields | `apps`, `rows`, `mode`, `query`, `selected`, `visible`, `focused`, `window_id`, `settings`, `scope`, `usage`, `frecency`, `hwnd`, `hotkey`, `error`, `warning`, `indexing`, `scan_generation` |
| Calculator | `CalculatorState` (`app.rs:461`) | lazy fend engine, live result/error, history + selection, loaded/pending-save flags (RFC 0007) |
| Clipboard | `ClipboardState` (`app.rs:440`) | entries, own-write marker + sequence, boot-load merge state (RFC 0007) |
| File search | `FileSearchState` (`app.rs:387`) | entries (`Vec<Arc<EntryMeta>>`), filter, `IndexHandle`, status, generations/cancel/tick state (RFC 0003) |
| Settings UI | `SettingsUiState` (`app.rs:348`) | window id/opening flag, category, usage rows, recording, hotkey-pending, notice, drafts |
| Persistence | 3 × `PersistState` (`app.rs:491`) | coalesced async writers for settings, clipboard history, calculator history (§4.3) |
| Quit | `QuitState` (`app.rs:537`) | `Running → DrainingIndex → DrainingWrites → Exiting` (§4.4) |
| Paths | `config_path`/`clipboard_path`/`calculator_path: Option<PathBuf>` | `Some` only for test/preview launchers (`empty_with_scope`); production uses shared per-user locations (RFC 0006 §4) |

Per-mode logic lives in `src/app/{results,files,calculator,clipboard,keys,settings,window}.rs`
as `impl Launcher` blocks; `update` is one linear dispatch delegating to
them (`app.rs:1120-1167`).

### 2.2 Message taxonomy (`src/app.rs:845-915`)

`Message` is the only input channel. Variants:

- `Ui(AppAction)` — launcher-view actions (§2.3).
- `Settings(SettingsAction)` — settings-window actions (§2.3).
- `SettingsOpened(WindowId)` — shell confirms the settings window exists.
- Async completions: `ScanComplete`, `FileSearchComplete`,
  `LaunchComplete`, `OpenPathComplete`, `UsageResolved`, `FolderPicked`,
  `HotkeyChangeFinished`, `IndexTick`, `IndexShutdownComplete`.
- Persistence completions: `SettingsPersistComplete`,
  `ClipboardPersistComplete`, `CalculatorPersistComplete` (generation +
  `Result<(), String>`).
- Boot/capture: `ClipboardLoaded`, `CalculatorHistoryLoaded`,
  `ClipboardCaptured { text, sequence }`.

### 2.3 Actions

`AppAction` (`app.rs:210-237`): `QueryChanged`, `ClearQuery`,
`Navigate(i32)`, `Activate`, `ActivateFile`, `CopyCalc`,
`CopyCalcHistory`, `OpenSettings`, `Quit`, `Hide`, `ActivateSelected`,
`ActivateNumber`, `ToggleLauncher`, `ShowLauncher`, `OpenCalculator`,
`ToggleCalculator`, `OpenFiles`, `OpenClipboard`, `ToggleClipboard`,
`CopyClipboardEntry`, `DeleteClipboardSelected`, `RevealSelected`,
`FileFilterChanged`, `NextFileFilter`, `PrevFileFilter`,
`FileSortChanged`, `CycleFileSort { flip }`, `Refresh`.

`SettingsAction` (`app.rs:241-271`): appearance changes
(`FontChanged`, `AppNameFontChanged`, `CategoryFontChanged`,
`ThemeChanged`, `CornerRadiusChanged`), binding recording
(`BindingRecordRequested/Recorded/Cancelled/Cleared/Reset`), `Close`,
folder/scope editing (`AddFolderRequested`, `IncludeAdded/Removed`,
`ExcludeAdded/Removed`, `DepthChanged`, `DotFilesToggled`,
`DotNameAdded/Removed`, …), maintenance (`ResetUsageRequested/Confirmed/
Cancelled`, `RefreshUsage`, `RebuildIndex`, `ClearCalculatorHistory`,
`ClearClipboardHistory`),
`CategorySelected`.

### 2.4 Effects and tasks (`app.rs:278-343`)

`Effect` variants: `Exit`, `Clipboard(String)`, `OpenLauncherWindow`,
`OpenSettingsWindow`, `CloseWindow`, `FocusWindow`, `SetWindowMode`,
`FocusInput`, `RegisterHotkey`,
`Perform(Pin<Box<dyn Future<Output = Message>>>)`.
`Task` is a `Vec<Effect>` builder (`none`, `batch`, `perform`, `future`).
The state machine never performs IO; `Perform` futures are the only async
vehicle, executed by the shell on the explicit Tokio runtime handle
(RFC 0005 §3 — futures run on the shell's explicit Tokio runtime).

### 2.5 Modes

`Mode::{Search, Files, Calculator, Clipboard}` (`app.rs:27-33`, re-exported
as `LauncherMode`), default `Search`. `rows: Vec<ResultRow>` is rebuilt by
`recompute()`/`refilter_*` per mode and is the single list every mode's UI
renders; `selected` indexes it and is clamped by `clamp_selected`
(`src/app/results.rs`). Mode-switch rules (enter/toggle asymmetries,
hide→Search, typing-clears-calc-selection, …) are specified in RFC 0007 §2.

## 3. Construction paths

All paths funnel through one private constructor, `Launcher::bare`
(`app.rs:980`), fed by a `BareIndex` (usage map + optional `IndexHandle` +
status) and `PersistPaths`:

- `empty(settings)` / `empty_with_scope(settings, scope)` — detached index,
  temp-file persistence paths; for tests/previews.
- `boot_with_scope(settings, scope) -> (Launcher, Task)` (`app.rs:1059`) —
  production: starts `pirsa_index::start` at `%LOCALAPPDATA%\Pirsa\index`
  if a data directory exists (otherwise detached with an empty usage map),
  takes the shared usage map from the handle, assigns the launcher
  `WindowId`, and returns a boot `Task` batching: open-window effect,
  app scan, index tick arming, clipboard-history load, calculator-history
  load. Window creation does not wait for the Start Menu scan.

## 4. Control and data flow

### 4.1 Query → rows (per mode)

- **Search:** `QueryChanged` → `recompute()` → `pirsa_core::rank_apps`
  synchronously (RFC 0002); `selected` resets/clamps.
- **Files:** `QueryChanged` → debounced (40 ms) worker search with a
  synchronously-created cancellation token (`src/app/files.rs:96-103`);
  completion applies hits only if the generation is still current.
- **Calculator:** `QueryChanged` → synchronous bounded evaluation
  (RFC 0007 §3); a valid result clears history selection.
- **Clipboard:** `QueryChanged` → `refilter_clipboard()` over in-memory
  entries (pre-lowercased at capture).

### 4.2 Navigation and activation

`Navigate(delta)` saturating-adds/subtracts and clamps to
`[0, selectable_count-1]` (`app.rs:1173-1193`); in Calculator mode it walks
history instead (`navigate_calc_history`, RFC 0007 §3).
`ActivateSelected`/`ActivateNumber` dispatch by `ResultRow` kind to
launch (off-thread `ShellExecuteW`, completion `LaunchComplete`), file
open (`OpenPathComplete`), calc/clipboard copy (`Effect::Clipboard`), or
reveal (`RevealSelected`, files.rs:274). Launch usage is recorded through
the index handle, not by the UI.

### 4.3 Persistence coalescing (`PersistState`, `app.rs:491-533`)

One writer per file (settings, clipboard history, calculator history).
`request()` bumps the generation; if a write is in flight the change is
marked dirty instead of starting a competing write. `complete(generation)`
starts at most one follow-up write with the latest snapshot. Invariant:
writes never overlap and never land out of order; rapid changes coalesce
to ≤1 extra write. A failed write logs and surfaces a settings notice
(per-resource `finish_*_persist` handlers); the next change retries.

### 4.4 Graceful quit drain (`QuitState`, `src/app/window.rs`)

`Quit` → `DrainingIndex`: index handle `shutdown()` is requested and the
worker exit (or a timeout) completes as `IndexShutdownComplete` →
`DrainingWrites`: waits for in-flight persist writes →
`Exiting`: emits `Effect::Exit` exactly once; further quit requests are
no-ops. Timeout constant: `SHUTDOWN_TIMEOUT` (`app.rs:377`, 2 s).

### 4.5 Generation-stamped async results

Every supersede-able async path carries a generation that is bumped when
the work is superseded; completions with an older generation are dropped:
app scan (`scan_generation`), file search (`file_search.generation` +
`AtomicBool` cancel token checked inside the text index), index-status
tick (`tick_generation`, single-flight), usage-label resolution
(`usage_generation`), persist writes (above), empty-hint timer in the
view (RFC 0005). Hotkey changes are the exception pattern: the *platform*
queues them FIFO, and the state machine rejects a second recorded change
while one is `hotkey_pending`, verifying the finishing chord matches the
pending one (`src/app/keys.rs:6-17`).

## 5. Invariants and edge cases

- Exactly one `Launcher` exists in production; both windows borrow the
  shared handle. There is deliberately **no** second/sync copy of state.
- `update` is the only mutator; views read via accessors/snapshots.
- `selected` is always clamped into range after any rows-affecting change
  (`clamp_selected`); empty rows ⇒ `selected == 0` and activation no-ops.
- Stale async results never mutate state (generation checks); timed-out
  or dropped futures must still leave the UI out of any “loading” state
  (scan failure surfaces `warning`, not a spinner forever).
- Scope changes that alter index behavior are saved immediately but only
  take effect after restart (`SCOPE_RESTART_NOTICE`, `app.rs:188`;
  RFC 0003 §6, RFC 0006 §3) — `scope_dirty()` guards rebuild paths.
- Test/preview launchers must never touch real user files: explicit temp
  `PersistPaths` (production: all `None`). Integration tests that boot the
  real shell use `pirsa_config::config::set_test_config_path` instead
  (RFC 0006 §4).

## 6. Error handling

State-level errors are strings, not panics: `error` (blocking, e.g.
no-apps-found, reveal failure) and `warning` (scan problems) render in the
launcher; `settings_ui.notice` renders in Settings. Persist failures log
via `pirsa_config::util::log` and set the notice. Platform failures arrive
as typed `PlatformError` codes in completion messages (`LaunchComplete`/
`OpenPathComplete`) and are formatted into `error`. No `unwrap`/`expect`
on user-data paths (the few `expect`s in the workspace are startup
invariants: Tokio runtime creation, built-in default binding).

## 7. Performance constraints

- App search and calculator evaluation are synchronous on the UI thread
  and must stay allocation-bounded per keystroke (RFC 0009 §1 principles 1–2; RFC 0002 §6). File search is the only debounced/
  off-thread search, with cancellation reaching the leaf
  (`TextIndex::search_with_cancel`).
- No filesystem/font IO on the UI thread: loads run via
  `Task::perform` + `spawn_blocking` (RFC 0005 §5).
- Index-status polling is single-flight (400 ms, `INDEX_TICK_INTERVAL`).
  It stops when the build ends, or when the worker is dead; a
  heartbeat-stalled but live worker keeps being polled (§4.5; heartbeat
  semantics in RFC 0003 §7).

## 8. Known limitations / open questions

- Remaining core `Launcher` fields (query/mode/rows/window identity) are
  not yet a sub-state; recorded as deferred (see `PLAN.md`)
  because every shell view reads them per frame.
- Scope changes apply live to the running index worker (§5; RFC 0003
  §7); the restart notice appears only when no worker is reachable.
- The `update` dispatch and several `finish_*` handlers are long linear
  matches; adding a `Message` variant requires touching dispatch +
  handler + tests (see RFC 0009 §4.3).
