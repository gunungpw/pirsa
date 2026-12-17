# RFC 0009: Building Features in Pirsa

**Status:** Living specification — matches code at 0.21.0.
**Scope:** how to add functionality consistently with the existing
architecture. Read with the subsystem RFCs (index in `spec/README.md`)
and the principles in §1 below.

## 1. Architectural principles (already embedded — preserve them)

1. **State machine first.** All behavior lives in the framework-free
   `Launcher::update(Message) -> Task` (`src/app.rs`). Views translate
   events → actions and execute effects; they contain no application
   logic. If a change needs logic in a GPUI view, it belongs in
   `src/app/` instead.
2. **Effects describe, hosts perform.** IO/platform/window work is
   requested via `Effect` and executed by the one `EffectHost` executor
   (RFC 0005 §5). Never call Win32, spawn threads, or touch the
   filesystem from `src/app/` update paths — return a `Task`.
3. **Generations for every async result.** Anything that can be
   superseded (searches, scans, ticks, persists, labels) carries a
   generation/token checked on completion; stale completions are
   dropped, never merged (RFC 0001 §4.5).
4. **Per-keystroke budget.** App search and calculator evaluation are
   synchronous on the UI thread; nothing per-keystroke may allocate
   proportionally to the index/vocabulary. Precompute at insert/scan
   time (`AppEntry`, `Snapshot`, lowercase caches). Cancellation must
   reach the leaf computation, not just discard stale results
   (§1 principles 1–3 above).
5. **No IO on the UI thread.** Font reads, launches (`ShellExecuteW`
   pumps a message loop), loads, and saves run via `Task::perform` +
   `spawn_blocking` on the explicit Tokio runtime handle (RFC 0005 §5).
   First call of a `OnceLock` cache must not be reachable only from a
   UI handler.
6. **Single writers, coalesced persistence.** One writer per durable
   resource (index worker for the store; `PersistState` per history/
   settings file in the app). Async writes coalesce instead of racing
   (RFC 0001 §4.3).
7. **Bounded everything.** Input sizes (calculator 512 B / 50 ms),
   history counts (50), clipboard bytes (256 KiB), log bytes (512 KiB),
   store decode (1 GiB), journal compaction thresholds — new features
   that accumulate unbounded state need a stated bound.
8. **Fail loudly, degrade gracefully.** Corrupt data forces rescan/
   defaults with log lines; it never silently reports empty-but-ready.
   User-facing failures go in `error`/`warning`/settings `notice`
   strings, not panics (RFC 0001 §6).
9. **One-way dependencies.** Lower crates never depend on higher ones
   (§2). A change that needs an upward edge is an architecture change —
   discuss it in the owning RFC before writing code.
10. **Docs are part of the change.** Update the owning spec RFC,
    the owning RFC where rationale/perf rules move,
    `README.md` for user-visible behavior, and `CHANGELOG.md`
    `## [Unreleased]` for notable changes (§6 checklist).

## 2. Dependency rules (enforced by review + Cargo.toml)

Authoritative source: each crate's `[dependencies]`. The rules they
encode:

- `pirsa-config` is the bottom layer: no Windows, GUI, or Tokio deps.
  Everything may depend on it; it depends on nothing internal.
- `pirsa-search` depends on nothing internal — keep it that way
  (pure text machinery).
- `pirsa-rank → pirsa-config`; `pirsa-core → config + rank + search`.
  Ranking/search primitives that both app and file search share belong
  in `pirsa-rank`, never duplicated (the `combined_score` lesson,
  RFC 0002 §2.2).
- `pirsa-store → config + core + rank`; `pirsa-fs → config + store`;
  `pirsa-index → config + core + fs + rank + search + store`.
  Storage knows nothing about UI or activation.
- `pirsa-calc → fend-core` only. Do not pull fend (or calc types) into
  `pirsa-core` — compile-time isolation is the point.
- `pirsa-activation → config + core` (+ `windows`, `tokio`).
  `pirsa-platform → activation + config + core` (+ `windows`,
  `fontdb`, `tokio`). Platform may use activation's requests; activation
  must never depend on platform.
- Root `pirsa` (state machine) → everything below the UI. It must not
  gain a GPUI/Win32 dependency: platform calls from `src/app/` go
  through `pirsa_platform` functions (the existing `window::show/hide`
  calls in `src/app/window.rs` are legacy — don't add more, §1.2).
- `pirsa-gpui-components` → `gpui` only (the reusable component layer:
  theme/input/select/scrollbar/root/test-support). It must not depend on
  Pirsa app/config crates; app-specific palette conversion stays in
  `pirsa-gpui`.
- `pirsa-gpui` → all of the above + `gpui`/`gpui_platform` +
  `pirsa-gpui-components`. **No direct Win32 FFI**
  except obtaining the raw HWND (`window_hwnd_raw`); all native calls
  go through `pirsa-platform`/`pirsa-activation` public functions.
- New external dependency: justify it against this graph first
  (duplicate-version and binary-size costs are real here — see RFC 0008 §2);
  hoist shared deps into
  `[workspace.dependencies]`.

## 3. Extension points (the sanctioned seams)

| Seam | Where | Notes |
|---|---|---|
| New launcher behavior | `AppAction` + `update_ui` (`src/app.rs:210,1169`) | GPUI action/listener/keybinding in `crates/gpui` (§4.1) |
| New settings behavior | `SettingsAction` + `update_settings` (`src/app.rs:241`, `src/app/settings.rs`) | Persist via `persist_settings()` (§4.2) |
| New async work | `Task::perform(future, Message::…)` + new `Message` variant | Generation-stamp it (§4.3) |
| New side effect | `Effect` variant + `execute_task` arm (`crates/gpui/src/lib.rs:286`) | Consider both `EffectHost` impls (§4.4) |
| New platform capability | `pub fn` in `pirsa-platform`, re-exported in its `lib.rs` | `ValidatedHwnd`/`wide()`/`PlatformError` patterns (§4.5) |
| New global chord | `GlobalBindings` + hotkey thread ids (`crates/activation/src/hotkey.rs`) | Registration only on the hotkey thread (RFC 0004 §4.3) |
| New bindable command | `BindingAction` (`crates/config/src/keybind.rs:214`) | ALL/default_chord/label/key + GPUI binding site (§4.2) |
| New search/ranking tweak | `pirsa-search` / `pirsa-rank` / `pirsa-core::rank_apps` / `Snapshot::search_with_cancel` | Shared formula once; bench it (RFC 0002) |
| New durable data | `pirsa-store` (entries/usage) or a history file via `PersistState` | Format vs schema versions are distinct (RFC 0003 §4) |
| New mode | `Mode` + `switch_mode` + rows/viewport/footer/resize geometry | Full checklist in §4.6 |

## 4. Recipes

### 4.1 Add a launcher action end-to-end

Worked shape (e.g. a new keyboard command):

1. **State:** add `AppAction::…` (`src/app.rs:210`); handle it in
   `update_ui` (`:1169`) delegating to the owning `src/app/*.rs` module;
   return effects for anything external. Clamp `selected`/rebuild rows
   through existing helpers (`clamp_selected`, `recompute`).
2. **Async?** If it does IO: return `Task::perform` with a
   generation-stamped `Message` completion (§4.3).
3. **Platform:** if Win32 is needed, add/extend a `pirsa-platform`
   function (§4.5) — never call Win32 from the state machine or GPUI.
4. **UI:** add the GPUI action (`crates/gpui/src/lib.rs:93-110`
   `actions!`), default/configured binding (`bind_default_keys` /
   `bind_configured_keys`), and the `on_action` listener in
   `crates/gpui/src/rows.rs` render root. Add a footer hint where the
   mode's other keys are listed (`crates/gpui/src/footer.rs`).
5. **Tests:** state-machine test in `src/app/tests.rs` (drive
   `launcher.update`, assert state **and** emitted effects through the
   `assert_no_effects` / `assert_has_effects` helpers — never discard a
   `Task` with `let _ =`); GPUI test in
   `crates/gpui/tests/gpui_launcher.rs` via `window.press(...)` +
   `render_frame` (+ `simulate_next_frame` for animations).
6. **Docs:** README shortcut table if user-visible; CHANGELOG
   Unreleased; owning RFC section.

### 4.2 Add a setting or bindable command

Setting: add the field to `Settings` (or `SearchScope` for file-search)
with a default → parse in `from_table` with logged fallback → write in
`write_table` → mutate via a `SettingsAction` → persist through the
existing coalesced writer (`persist_settings()` — never save inline) →
apply side effects in `SettingsView::apply_action` after the update
(theme/font/corner/rebind pattern, `settings/mod.rs:371-392`) → round-trip
test in `crates/config` (`settings_and_scope_round_trip_in_one_file`).

Bindable command: add `BindingAction` variant + `ALL` +
`default_chord()` (every action currently has one) + `label()` + `key()`
→ if global, extend `GlobalBindings` and the hotkey thread's id mapping
(RFC 0004 §4.3); if launcher-local, map it in
`bind_configured_keys` (`crates/gpui/src/lib.rs:185+`) → the
keybindings settings pane lists `BindingAction::ALL` (verify in
`crates/gpui/src/settings/keybindings.rs`) → existing tests
(`default_local_chords_render_as_valid_gpui_keystrokes`,
`every_action_has_a_unique_key`) cover the seams; add behavior tests.

### 4.3 Add async work correctly

1. Bump-or-create the generation **synchronously at the call site that
   supersedes it** (the lesson of the file-search debounce fix).
2. `Task::perform(async move { … }, Message::…)`; blocking/IO work
   inside via `tokio::task::spawn_blocking` — from GPUI-spawned futures
   use the explicit `runtime()` handle (`crates/gpui/src/lib.rs:81-91`),
   never `Handle::current()`.
3. Completion handler ignores stale generations first, then applies.
4. Test the stale-completion drop explicitly (supersede twice, complete
   out of order).

### 4.4 Add an `Effect`

Add the variant, one arm in `execute_task` (`lib.rs:286-330`), and check
both `EffectHost` impls (`LauncherView` and `SettingsView`): window-ish
effects usually become a `WindowCommand` so each host maps them to its
own window semantics (launcher hides vs settings closes). If the effect
must report back (like clipboard sequence numbers), use the host hook
(`clipboard_written`) rather than a new `Message` unless the state
machine must react.

### 4.5 Add a platform capability

In `pirsa-platform`: take/return only `Send`-safe data (raw HWND as
`isize` in, `bool`/typed results out); validate handles once via
`ValidatedHwnd`; build wide strings with `wide()`; return
`PlatformError` for shell failures; put `// SAFETY:` comments on every
unsafe block (repo rule). Re-export from
`crates/platform/src/lib.rs`. Call sites: from the state machine only
for the legacy window show/hide pattern — new calls go through effects
executed off the UI thread where the API blocks.
For testable protocols (thread handshakes, registrars), extract a trait
seam with a fake, following `HotkeyRegistrar` (`hotkey.rs:329`).

### 4.6 Add a mode

`Mode` variant + `switch_mode` rules (RFC 0007 §1 table — decide
enter/toggle/global-chord semantics explicitly) → rows builder
(`recompute` branch) → window size constant + `resize_for_mode` arm →
render branch in `results_viewport`/`body` (`rows.rs`) including
windowing or its documented exemption → `scroll_selected_into_view`
row geometry → footer hints → global chord if `BindingAction` is
warranted (§4.2) → state tests (enter/leave/hide-reset) + GPUI tests
(render, navigation, activation).

### 4.7 Change ranking or the store format

Ranking: change the shared primitive once (`pirsa-rank`), keep tier
dominance intact (RFC 0002 §4), add/adjust the relevant criterion bench,
and re-check the admissible prune bounds in both `rank_apps` and
`Snapshot::search_with_cancel` if scores change shape.

Store: decide **which** version moves — binary `FORMAT_VERSION`
(reject old files, rescan) vs meta `SCHEMA_VERSION` (migration +
forced incomplete) — bump exactly one, add a rejection/migration test
with an old-format fixture (pattern: `store/tests.rs` format-v2 meta
test), and note the user-visible cost (rescan / discarded usage) in
CHANGELOG (RFC 0003 §4).

## 5. Tradeoffs embedded in the codebase (don't relitigate silently)

- **In-memory snapshot over a queryable DB** — linear memory buys
  lock-free per-keystroke search (RFC 0003 §9).
- **Tiers dominate frecency absolutely** — exact matches always win;
  usage only breaks ties within a tier (RFC 0002 §4).
- **Scope changes apply live** — the worker swaps its config, respawns
  the watcher, and rescans on `Command::UpdateScope` (RFC 0003 §7);
  restart is only the no-worker fallback notice.
- **Unwind panics ship** (~31 MB) so `catch_unwind` worker guards are
  real (RFC 0008 §2).
- **No follow-system theme, no network, no telemetry, no MSI/updater**
  — explicit-appearance and single-executable constraints
  (spec/README §1).
- **App search stays on the UI thread** until a recorded bench budget
  says otherwise (RFC 0002 §6; measure-first rule).

## 6. Verification checklist for any change

1. `cargo check --workspace --all-targets --locked` (before nextest —
   feature-unification gotcha, RFC 0008 §3).
2. Targeted tests for the touched layer (state: `src/app/tests.rs`;
   GPUI: `crates/gpui/tests/`; store: fault-injection tests).
3. Full gate: `scripts/check.ps1` (fmt + clippy `-D warnings` +
   nextest). Headless GPUI tests only — never launch/screenshot.
4. Docs touched in the same change: owning RFC here, README (user
   surface), the owning RFC (rationale/rules), CHANGELOG
   Unreleased. If behavior was unclear, say so in the RFC instead of
   guessing.
5. `git diff --check` clean; working tree contains only intended files.
