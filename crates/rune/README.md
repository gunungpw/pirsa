# Pirsa on Rune (prototype)

Experimental `rune-ui` branch: Pirsa's launcher rebuilt on
[Rune](https://github.com/anomalyco/rune), the GPU-rendered Rust UI
framework from the OpenCode team (Anomaly), instead of GPUI. The
port proceeds mode by mode on top of the same framework-free
`pirsa` state machine the GPUI shell drives.

## Port status

- [x] **App search mode** — real `Launcher` boot (`boot_with_scope`:
  Start Menu scan, usage/frecency, file-index worker started),
  search field dispatching `AppAction::QueryChanged`, rows rendered
  from `Launcher::rows()`, Up/Down + PageUp/PageDown + Home/End +
  Enter + Esc via capture-phase `on_key_preview`, row clicks
  activate by stable search key, launches run through the
  launcher's own `Effect::Perform` on a tokio host mirroring the
  GPUI shell's. Async completions re-enter through `AppSpec::poll`.
- [x] **Files mode** — debounced index search through the launcher,
  filter chips (All/Folders/Documents/Images/Code) with
  Ctrl+W/Ctrl+E cycling (settings-configured), open on Enter/click,
  reveal in Explorer on Ctrl+Enter, GPUI-style rows (name, parent
  path with `~` shortening, kind label)
- [x] **Calculator mode** — expression/result band (÷ display
  conversion, history-selection preview), Up/Down history
  navigation, accent result chips, Enter/click copies the answer
  (then the copied sequence is recorded so capture ignores the echo)
- [x] **Clipboard mode** — capture by Win32 sequence polling in
  `poll` (excluded-format and paused skips mirror the GPUI shell),
  preview rows with relative times, Enter/click copies back,
  Delete removes the selected entry
- [x] **Unicode symbol search mode** — Alt+U global hotkey; search the
  embedded Unicode 17 symbol table (8,852 symbols: symbol categories +
  Greek, letterlike, number forms) by official name words or
  `U+XXXX` code point; Enter/click copies the symbol and hides;
  virtualized rows with symbol glyph, name, and code point
- [x] **Settings window** — shared secondary window over the same
  state (`Tx::open_shared_window`): category nav, appearance
  (per-theme preview cards in each theme's own palette, corner
  radius picker, font dropdowns via popup menus), keybinding
  list with click-to-record capture (Esc cancel, Backspace
  clear), file-search scope lists (add/remove folders, excluded
  names, dot artifacts + skip toggle, depth stepper), and
  maintenance (index status, usage list with reset confirm,
  history clears, clipboard-capture pause)
- [x] **Activation shell** — built on Rune's native APIs instead of
  `pirsa-activation`: system tray via `rune::Tray` (icon from
  `assets/icon.png`; left click shows, menu Open Pirsa / Settings… /
  Quit Pirsa), global shortcuts via `AppHandle::register_shortcut`
  for ToggleLauncher / Calculator / FileSearch / Clipboard
  (rebindable from Settings through Rune's unregister/register with
  conflict rollback), single-instance via `rune::single_instance`
  (second launch reopens the launcher). Starts hidden unless
  `--show` (or the toggle hotkey fails to register), hides on focus
  loss or Escape, quits via tray/Quit/Ctrl+Q with graceful drain.
  Clipboard capture keeps running while hidden through a watcher
  thread that wakes the app on Win32 clipboard sequence changes.

UI parity: bundled Material SVG icons are rasterized through Rune's
`ImageCache` and drawn as tinted alpha masks, result lists are
virtualized (`virtual_rows`) with content-aware scroll edge fades
(`scroll_edge_fade`), corner-radius presets update every component
tier live, and font settings
apply live (app font via `Tx::set_font_families`, local custom
families via `Tx::add_font` loaded off-thread, app-name/category
fonts via `Family::Named`), clipboard writes go through `Tx::copy`,
and launcher/settings windows are centered on the active monitor.
Screenshots (`--snap`) use a deterministic demo scan. `crates/gpui`
stays in the workspace; default-members build this crate instead of
the GPUI binary, which remains named `pirsa`.

## Run / verify

```sh
cargo run -p pirsa-rune                  # starts in the tray; hotkey/tray shows it
cargo run -p pirsa-rune -- --show        # opens immediately
cargo run -p pirsa-rune -- --snap pirsa-rune.png --scene demo
cargo run -p pirsa-rune -- --snap settings.png --scene settings --window settings
cargo test -p pirsa-rune                 # headless Runtime tests
cargo check -p pirsa-rune
```

Default global chords (from `settings.toml` bindings): Alt+Space
toggle, Alt+K calculator, Alt+L find files, Alt+J clipboard,
Alt+U Unicode symbols. Local
chords include Ctrl+Q quit, Ctrl+W/Ctrl+E file filters, F5 rescan,
Alt+, settings.

## Rune pin

Pinned to an Anomaly `dev` revision (pre-release; `dev` is never
rewritten):

- `rune` dependency: workspace `Cargo.toml` `[workspace.dependencies]`
- `[patch.crates-io]` in the workspace root: Rune forks `winit`,
  `sctk-adwaita`, `parley_engine`, `wgpu-hal`, `naga`, and
  `accesskit_*`; every entry must share one git URL and `rev` with
  the `rune` dependency or Cargo builds two copies / warns
  `Patch ... was not used`.

Current pin: `888cd328d92e44de06ba3dcda369ac1e4743d973`
(2026-12-02). To bump: read the new rev's root `Cargo.toml`
(`git show <rev>:Cargo.toml`) for the current patch list, update
`rev` everywhere together, then `cargo check` and confirm zero
"Patch not used" warnings. Upstream `dev` moves fast — expect API
churn while pre-release.

Windows note: build with the MSVC toolchain
(`x86_64-pc-windows-msvc`, this repo's default). The GNU toolchain
needs MinGW-w64 binutils for `windows-link`; see Rune's README.
