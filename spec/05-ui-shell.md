# RFC 0005: UI Shell (`pirsa-rune`)

**Status:** current. Supersedes the former GPUI shell RFC of the same
number; the GPUI crates (`pirsa-gpui`, `pirsa-gpui-components`) were
removed once the Rune shell reached parity.
**Scope:** `crates/rune` — `src/main.rs` (binary `pirsa-rune`),
`src/settings.rs`, `src/activation.rs`, `src/icons.rs`, `build.rs`.
The compiled binary is installed as `pirsa.exe` by
`scripts/install.ps1`.

## 1. Responsibilities

- Own the two Rune windows (launcher + settings), the tray icon,
  global shortcuts, and single-instance gating.
- Translate Rune events into `AppAction`/`SettingsAction` and execute
  the `Effect`s the state machine returns.
- Own no application logic: search, ranking, persistence, and mode
  behavior live in the framework-free `pirsa` state machine (§1) and
  the crates below it (§9 dependency rules).

## 2. Process entry (`crates/rune/src/main.rs::main`)

1. `pirsa::cli::run_from_args` runs first (maintenance commands exit
   before any GUI/single-instance logic).
2. Unless headless tooling (`--snap`) is active, `rune::single_instance`
   gates startup; a second launch brings the running instance forward.
3. Settings + scope load; the launcher starts hidden unless `--show`
   (or headless) forces start-visible.
4. `rune::run` drives an `AppSpec` whose `setup`/`poll`/`on_key`
   callbacks own the shell `State`; the window is borderless,
   non-resizable, centered, and anchored so programmatic resizes keep
   it centered. `crates/rune/build.rs` embeds the icon + version
   resources into the exe via `winresource`.

## 3. Host loop (effect execution)

`Launcher::update` returns a `Task` of `Effect`s. `Perform` futures run
on a shared tokio runtime (spawned explicitly, mirroring the state
machine's expectations for blocking work); their `Message` completions
return through a channel that Rune's `poll` drains each frame. Clipboard
writes go through `Tx::copy`; the copied sequence is recorded so capture
ignores its own echo. Async completions re-enter through `AppSpec::poll`
and stale generations are discarded by the state machine (§1).

Keyboard input arrives via capture-phase `on_key_preview` (with an
unfocused fallback handler that cannot double-fire a consumed preview):
navigation, activation, hide, configured chords (rebound live when
settings keybindings change, with conflict rollback), file-filter
cycling, and clipboard delete. Mouse wheel over results glides through
the scroller instead of jumping.

## 4. Launcher view (`main.rs`)

One assembly for all modes, at per-mode window sizes (search/clipboard
780×480, files 1280×600, calculator 780×560):

- Search row: 20px mode icon, semibold text field (placeholder
  "Type to search…"), clear button when the query is non-empty, Esc
  keycap.
- Per-mode body: section label (search), filter chips (files),
  calculator band + history header (calculator), or bare lists
  (clipboard/Unicode), with a centered empty state when there are no
  rows.
- virtualized result rows (32px; name/kind, name/path/type, preview/age,
  or glyph/name/code-point for Unicode) with striped/selection styling
  and scroll edge fades; the selected row is scrolled into view.
- Footer hints per mode with keycap combos, plus settings/quit icon
  buttons.

Losing focus or Escape hides the launcher (settings-open and
hide-in-flight guards mirror the state machine's `visible` flag).

## 5. Settings view (`settings.rs`)

A shared secondary window over the same `Launcher` state
(`Tx::open_shared_window`): 230px category nav, 56px header with close
button, scrolling detail pane, and a bottom danger notice banner.
Opening Settings hides the launcher window behind it (any mode);
closing Settings re-shows it with mode/query preserved — only the
native window is hidden, the state machine's visibility is untouched,
and the focus-loss guard (§4) already suppresses the usual hide.
Pages: appearance (per-theme preview cards in each theme's palette,
corner-radius picker, font dropdowns), keybindings (click-to-record
capture; Esc cancels, Backspace clears), file search (included-folder,
excluded-name, and dot-artifact lists with add/remove, skip toggle, and
depth stepper; fill-height tables, no page scroll), and maintenance
(index status, most-used list with reset confirm, history clears,
clipboard-capture pause). Every control dispatches `SettingsAction`s;
persistence stays in the state machine/config crates.

## 6. Activation (`activation.rs`)

Built on Rune's native APIs, not `pirsa-activation`'s transport:
tray via `rune::Tray` (left click shows; menu Open Pirsa / Settings… /
Quit Pirsa), global shortcuts via `AppHandle::register_shortcut` for
ToggleLauncher/Calculator/FileSearch/Clipboard (rebindable from Settings
through unregister/register with rollback), single instance via
`rune::single_instance`. Clipboard capture keeps running while hidden:
a watcher thread wakes the app on Win32 clipboard sequence changes and
`poll` reads/suppresses captures exactly as the state machine directs.
The former `pirsa-activation` crate was removed once this transport
landed: the state machine dispatches global actions directly, and
hotkey changes round-trip through `Effect::RegisterHotkey` (§3) instead
of the old Win32 hotkey thread.

## 7. Theming, fonts, and icons

- Palettes come from `ThemeChoice::palette_hex` (`pirsa-config`); the
  shell converts them to Rune colors. Corner-radius presets update
  every component tier live; window corners follow Windows (see
  CHANGELOG Unreleased).
- Fonts apply live: app font via `Tx::set_font_families`, custom local
  families via off-thread `Tx::add_font`, app-name/category fonts via
  `Family::Named`.
- Material SVGs (`assets/material/*.svg`) are rasterized once through
  Rune's `ImageCache` and drawn as theme-tinted alpha masks
  (`icons.rs`).

## 8. Testing and snapshots

Headless Runtime tests live in `crates/rune/src/{main,activation}.rs`
(`cargo test -p pirsa-rune`, part of the workspace nextest gate).
`--snap <png> --scene <demo|files|calculator|clipboard|unicode|settings>`
renders a deterministic demo scan for visual checks; never launch a
window from tests.
