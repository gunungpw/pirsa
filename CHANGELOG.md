# Changelog

All notable changes to Pirsa are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Files mode reworked to a tabbed file-browser layout: type tabs
  (All, Folders, Documents, Images, Code, Media, Archives, Exec),
  sort controls (Time, Size, Name with descending/ascending arrows;
  clicking the active column flips direction), a vertically centered
  fused flat active tab whose side borders run down a square-bottom
  connector to the results hairline (inactive hover/press washes reach
  the same hairline), a right-aligned
  uppercase extension badge in a compact column (extensions over five
  letters fall back to `FILE`), a wide filename column, parent-folder
  path (home-shortened), file size, and modification date per row. The
  Files window is 1500×820 with a compact filter/sort bar vertically
  centered and equal 4px padding above and below it. Ctrl+S cycles the sort column;
  Ctrl+Shift+S flips direction. The file index schema bump triggers an
  automatic rescan so sizes populate. Search input and footer styling
  are unchanged.
- File search result font size is now configurable in Settings →
  Appearance → Fonts (10–24 px, default 14; persisted as
  `[appearance] file-result-font-size` in `settings.toml`).
- Settings Appearance now has an Animations toggle (`[appearance]
  animations`, default true). Turning it off routes Rune's UI through
  its reduced-motion path so transitions, hover fades, and scroll glides
  land instantly.
- Clipboard capture can be paused from Settings → Maintenance
  (persisted as `[clipboard] paused`); while paused, copies are skipped
  without being read, and resuming never backfills paused content.

### Fixed

- Files search no longer flashes a “No files match” / empty state while
  typing fast: previous rows stay visible during the debounced search,
  and the no-match hint waits 250 ms after the last keystroke.
- Window corners now follow the system setting instead of the
  corner-radius preset: both windows paint square and opaque while DWM
  rounds/clips them to the system shape, so background and border colors
  are no longer sliced by mismatched app-vs-system corner arcs (and
  ClearType subpixel text rendering is back).
- Slow-but-healthy index builds (cold HDD, huge snapshot writes) are no
  longer marked `Failed` after 60 s: stall detection now ages on a
  worker heartbeat bumped throughout the scan, and a live worker keeps
  being polled so a resumed build clears the failure by itself.
- The App font setting now applies immediately to launcher and Settings
  text (including the search box and dropdowns); app-name and category
  fonts continue to override it for their rows.
- Launcher and Settings windows stay off the Windows taskbar and
  Alt-Tab switcher (`WindowsWindowOptions::tool_window`).

### Changed

- Removed remaining GPUI-era assumptions: the unused `Effect::LoadFont`
  (Rune applies fonts through `apply_font_change`), the write-only
  `Launcher::focused` field, and direct platform window show/hide calls
  inside the state machine (the shell's `SetWindowMode` arm now calls
  them); palette colors decode through Rune's `srgb_decode`.
- Every clickable control now gives hover and press feedback: launcher
  result/history rows, footer hints and icon buttons, filter chips,
  calc band, clear/Esc buttons, and all Settings buttons, nav rows,
  theme/radius cards, font dropdowns, record/reset/remove buttons, and
  the dotfiles toggle.
- Opening Settings now hides the launcher window behind it (any mode);
  closing Settings re-shows the launcher with its mode and query
  preserved.
- Removed dead code left by the GPUI shell: unused `Launcher` setters,
  `pirsa-platform` window helpers (`hide_from_taskbar`,
  `resize_content_centered`, `show_fatal_error`, `clamp_inside`), and
  the duplicate `LocalFonts::files_for` (superseded by
  `files_for_family`).
- Calculator band restyled to match the windows mockup: vertical
  gradient surface, inset center divider with the SVG arrow badge
  centered on it, tracked band/history labels, a selected-row gradient in
  calculator history, and plain accent history results (no pill).
  Footer layout unchanged.
- Removed the `pirsa-activation` crate (Win32 hotkey thread, tray
  window, named-event single instance, request queue): the Rune shell's
  native tray/shortcuts/single-instance transport supersedes it.
  Global hotkey changes in Settings now register immediately through
  the new `Effect::RegisterHotkey` instead of waiting ~1.5 s on the
  legacy hotkey thread (which the Rune shell never started).
- Removed the GPUI shell (`pirsa-gpui` and `pirsa-gpui-components`):
  Pirsa now ships only on Rune (`crates/rune`, binary `pirsa-rune.exe`,
  installed as `pirsa.exe`). The GPUI binary, components, and headless
  GPUI test harness are gone; the framework-free `pirsa` state machine
  and the Rune shell are unchanged.
- Scrollbar thumbs now use the theme's accent color (the selected-row
  highlight color) in the launcher and Settings windows, instead of the
  muted border/muted-foreground grays.
- Removed the XL corner-radius preset: Settings → Appearance now offers
  Square, S, M, or L for cards and controls (a saved `xl` setting loads
  as L). The preset no longer changes the window corners, which always
  follow Windows.
- Windows are no longer user-resizable; sizes stay fixed per mode and
  are only changed programmatically by the launcher itself.
- The local GPUI components (theme, input, select, scrollbar, root,
  smooth scrolling, test support) moved from `crates/gpui/src/` into a
  new `pirsa-gpui-components` crate depending only on `gpui`; no
  behavior change.
- File-index scope changes (roots, exclusions, depth) now apply live:
  the index worker swaps its watcher and rescans under the new scope
  instead of asking for a restart.
- Removed the vendored `gpui-kit` tree. `pirsa-gpui` now depends only
  on the official `gpui`/`gpui_platform` `=0.3.0` crates and owns the
  small UI layer it used from the kit: `Theme` state, vertical
  scrollbar, window `Root`/`open_window`, font `Select`, single-line
  `Input` (with IME/marked text), Settings buttons/icons, and the
  headless test helpers (`TestSupportExt`/`TestWindowExt`). No UI or
  behavior changes; the dependency tree is much smaller and tests run
  on official GPUI's `TestAppContext`/`#[gpui::test]`.

## [0.21.0] - 2026-12-17

### Added

- PageUp/PageDown move the selection by one viewport of rows, and
  Home/End jump to the first/last row, across result lists and
  calculator history.
- Clipboard capture honors the
  `ExcludeClipboardContentFromMonitorProcessing` format (used by
  password managers), skipping such content without reading it.
  Settings → Maintenance can now clear clipboard history; a clear
  before the boot-time load finishes discards the pending file entries
  instead of resurrecting them.
- Calculator history now persists across restarts in
  `%LOCALAPPDATA%\Pirsa\calculator-history.toml` (newest 50 completed
  calculations). It loads off the UI thread at boot, merges behind
  calculations completed before the load lands, drains on graceful quit, and
  can be cleared from Settings → Maintenance.

### Changed

- Empty app queries now report the frecency boost as `AppHit.score`
  (instead of the scan position), matching the score meaning of
  non-empty queries; `crates/config/src/drives.rs` was renamed to
  `index_status.rs`.
- Clipboard history stores a whitespace-collapsed preview capped at
  512 characters instead of a full copy of the text.
- `cargo-audit` is installed and run at release time (first run: no
  vulnerabilities; only unmaintained-crate and yanked-crate warnings).
- Dependencies: gpui-kit bumped 0.13 → 1.0.0, moving the GPUI backend
  from the `gpui-pre` snapshot packages to the official Zed GPUI 0.3.0
  crates (`gpui`/`gpui_platform`); no UI or behavior changes in Pirsa's
  own code. One upstream behavior change is visible: pasting into a
  single-line input now replaces line breaks with spaces instead of
  joining the lines.
- gpui-kit 1.0.0 is now vendored at `vendor/gpui-kit/` on the official
  GPUI 0.3.0 crates and pruned to the parts Pirsa uses (unused
  component/base modules, the `gpui-fast`/speech/tree-sitter features,
  `rust-i18n`, and 1,808 bundled icons removed). No UI or behavior
  changes; see `vendor/gpui-kit/README.md` for provenance and the
  recorded divergences from upstream.
- Follow-up audit cleanups: removed the dead `Message::Event` keyboard
  protocol and wired `SettingsOpened` so the launcher's settings-window
  state is real again; system-directory exclusions now anchor at drive
  roots (a user folder named `windows` deep in a tree is searchable,
  and the scope fingerprint changed so existing indexes rebuild);
  dropped the unused `EntryMeta.size` field and `AppEntry.detail`
  (store format bumped to v4 — pre-upgrade usage history is discarded
  on first run); moved the theme palette table into `pirsa-config` so
  each theme has a single row; non-ASCII fuzzy matching now handles
  adjacent transpositions. Render/service functions were decomposed
  (settings header/detail area, results viewport, footer buttons,
  index usage seeding and watcher-failure reporting).
- Fixes and cleanups from a codebase audit: glob exclusions now match
  uppercase file names; non-ASCII fuzzy matching no longer misses
  one-edit matches over a byte-length guard; copying a calculator
  result no longer records it back into clipboard history, and entries
  deleted during the boot-time history load stay deleted; scope edits
  and index rebuilds refresh Clipboard/Files rows instead of blanking
  them; depth edits commit immediately; file launches count toward
  frecency only on successful open; stale hotkey-change completions
  are ignored; Ctrl+1–12 quick-select works in the launcher and
  keybinding edits apply without a restart; result windowing no longer
  renders the whole list when scrolled far from the selection; empty
  file-query ranking uses bounded heaps instead of collecting the
  index. Removed dead code: the drives module, the parallel `FileEntry`
  model, `CalcKind`/`copy_text`, the mirrored launcher `theme` field,
  write-only index metadata, and assorted unused getters/wrappers.
- Calculator expressions now display the division operator as `÷`
  instead of `/` (in the result band and history rows). The input you
  type and the stored expression are unchanged.
- Calculator: dividing two quantities now cancels/binds units as
  expected — `2 inch / 7 inch` gives `0.2857142857` (dimensionless)
  instead of `inches^2`, and `10 km / 2 h` gives `5 km / h`. Fend binds
  a trailing unit to the whole preceding expression, so denominator
  quantities after `/`/`÷` are parenthesized before evaluation when
  the left side ends in a quantity (including parenthesized or chained
  numerators, multi-unit and exponent denominators).

## [0.20.0] - 2026-12-16

### Added

- Clipboard history mode on **Alt+J** (global, keybindable): text copied while
  Pirsa runs is captured, searchable, and re-copied with Enter; Delete removes
  an entry. The newest 50 entries persist in `clipboard-history.toml`.
- 33 popular VS Code themes: One Dark Pro, One Light, Night Owl, Light Owl,
  Material Theme, Material Palenight, Material Ocean, Ayu Dark, Ayu Mirage,
  Ayu Light, Cobalt2, GitHub Dark, GitHub Dark Dimmed, GitHub Light,
  SynthWave '84, Shades of Purple, Winter Is Coming, Horizon, Everforest
  Dark, Rosé Pine, Rosé Pine Moon, Rosé Pine Dawn, Kanagawa, Monokai,
  Solarized Dark, Catppuccin Frappé, Catppuccin Macchiato, Tokyo Night
  Storm, Dark Modern, Light Modern, Abyss, Tomorrow Night Blue, and Quiet
  Light. Themes are picked from preview cards on the Appearance page —
  one per theme, rendered in that theme's own palette with
  accent/status swatches; clicking a card applies it. The grid is
  exactly three columns inside a fixed-height scrollable area with a
  visible scrollbar; wheeling over the grid scrolls only the grid, not
  the settings page.
- Corner radius setting in Settings → Appearance: Square, S, M, L, or XL
  presets stored as `corner-radius` under `[appearance]` in
  `settings.toml` (default `m`). The preset scales the window corners,
  card corners, and control corners (buttons, inputs, dropdowns)
  together and applies immediately; Medium matches the previous fixed
  radii.
- Next/Previous file filter keybindings in Settings → Keybindings (default
  Ctrl+W forward, Ctrl+E backward) for cycling the Files mode filter chips.
  Each keybinding row also gained a small Reset button (with a more compact
  row layout) that restores the action's default combination.

### Changed

- The File search chord (**Alt+L**) no longer toggles: it always opens
  Files mode (pressing it there is a no-op), and the toggle action is
  removed. Hide and reopen Pirsa to return to app search.
- Internal structure: launcher message dispatch now delegates to the
  per-mode modules, theme palettes live in `theme_data.rs`, footer
  rendering in `footer.rs`, config choice types in `settings/`
  submodules, and clipboard sequence handling is consolidated in one
  `ClipboardCapture` type. No behavior change.
- Performance: file search now carries shared `Arc<EntryMeta>` entries
  from the index snapshot to the UI instead of cloning up to 5,000
  `FileEntry`s per query; substring lookup uses a character-trigram index
  instead of scanning the whole vocabulary; snapshot compaction runs
  half as often under watcher churn; and clipboard history loads off the
  UI thread at boot so it cannot stall the first frame.
- Dependencies: gpui-kit bumped 0.12 → 0.13 (gpui-pre 0.3.16; window
  opening is now async, adapted in the shell and test harness), and
  Pirsa's file watcher moved from notify 8 to 9 so only one watcher
  stack is linked. Remaining duplicate majors (toml 0.8, windows-sys
  0.61/0.101, syn, bitflags, itertools, getrandom) are forced by
  gpui-component pins — see DESIGN.md.
- Accessibility: Settings controls (category tabs, theme cards, corner
  radius, Record/Reset, remove buttons, the dotfiles switch, close) are
  now keyboard-operable with Tab/Shift+Tab and Enter/Space, carry ARIA
  roles and labels for screen readers, and show a focus ring; the Files
  footer advertises the Next/Previous filter chords. Windows are
  resizable and per-mode sizes clamp to the display work area. A
  contrast test now enforces WCAG-based floors across all bundled
  themes (foreground 4.5:1; muted/accent/danger 3:1), and the palettes
  that fell short had their muted/accent/danger colors adjusted.
- The launcher search row's leading icon now matches the active mode
  (magnifier for search, folder for files, calculator, clipboard)
  instead of always showing the magnifier.
- `scripts/install.ps1` gained a `-Dev` switch that installs a dev-profile
  (debug) build for testing instead of the release build, for much faster
  install-and-test cycles.
- Calculator mode reworked to match the reference mockup: the result is a
  borderless band (labels on one line, expression left and semibold result
  right at the same size, dimmed arrow between) instead of a bordered card
  with tag pills, history rows share the other lists' row style, and
  the search row gains a magnifier icon and a clickable `Esc` chip. The
  `approx.` prefix fend adds to inexact results is stripped, and a small
  arrow sits dead-center on a full-height vertical hairline between the
  expression and result; Up/Down browses calculator history with the band
  previewing the selected entry and Enter copying it. The footer keeps its
  existing design.
- Removed the `:` file-search trigger and its Settings control. File search
  is now only the separate mode toggled with **Alt+L** (keybindable); a saved
  `trigger` value in `settings.toml` is ignored and dropped on the next save.
- Settings sidebar no longer has a category search box, the header's
  decorative back/forward chevrons are gone, and the detail pane is no
  longer wrapped in a bordered container box; the settings page scrolls
  as a whole with a visible scrollbar.
- Calculator mode now uses the dependency-free `fend-core` library instead of
  a vendored Numbat. Expressions use fend's native unit handling, `log` is base
  10 (`ln` is natural), and `x = 5` defines variables. The vendored Numbat tree
  is removed.
- File search now indexes only folders you add explicitly instead of drive
  presets. Existing drive-mode settings are migrated to the user profile as a
  single root.
- Each launcher mode has its own window size: file search is larger,
  calculator is taller, and search keeps the original size. The window stays
  centered and resizes before the next frame, so switching modes does not
  reflow visibly. File names also share the row width with the path instead of
  a fixed column.
- Settings → File search was rebuilt as three equal, scrollable lists
  (included folders, excluded names, and dot/tool artifacts) with inline add
  controls and a toggle for the artifact list, replacing the old drive chips
  and Hidden files checkbox.
- Index memory reduced: entries are shared between the store and search
  snapshot via `Arc`, path keys are derived from item ids, store keys are
  `Arc<str>`, and startup no longer deserializes the whole index on the UI
  thread. Only needed font weights are loaded.
- Settings-changing tests now redirect configuration I/O to a unique temp
  file, so no test can overwrite the installed launcher's settings.toml.
- The installer now refuses to run from an elevated PowerShell. An elevated
  install uses the administrator's LOCALAPPDATA, which makes the app read a
  different settings.toml and appear to reset settings on reinstall. The
  installer never touches the user's existing data directory.
- Default bindings changed: Calculator is Alt+K and Settings is Alt+,.
- Calculator mode removes the gap above the result card, tightens the space
  to the History label, and centres the arrow between the expression and
  result, which now align to the window edges.
- The scrollbar is hidden when there are no results or no calculator history,
  and the empty-state hint is fixed instead of living inside the scroll area.
- Replaced `nucleo-matcher`, `redb`, and Tantivy with a custom in-memory
  index and store. The new `pirsa-search` crate handles tokenization,
  exact/prefix/fuzzy matching, and multi-word queries; `pirsa-store` persists
  entries, usage, and metadata as a compact snapshot plus an append-only
  journal at `index.store`. File contents are not indexed.
- The calculator card no longer shows the "Calculator" / "Type an
  expression" header, and incomplete or invalid formulas no longer surface a
  red calculation error while typing.
- Vendored Numbat 1.24 at `vendor/numbat` as a trimmed copy: unused modules,
  dependencies, features, and REPL-only APIs were removed while keeping the
  calculator's supported expressions and error messages unchanged. Codespan
  diagnostics were replaced with a local source map, and `compact_str`'s unused
  serde feature was dropped. Datetime support and its `jiff` dependency were
  removed as well, along with the remaining datetime VM, typechecker, and FFI
  plumbing.
- Disabled Windows-irrelevant fontdb features, removed the unused
  `CalcResult::detail` field, and replaced `heck`, `strsim`, `num-format`, and
  `strfmt` in the vendor with small local helpers, keeping Numbat's
  interpolation output unchanged.

### Performance

- The in-memory file index is updated incrementally instead of being rebuilt
  after every watcher batch, so searches stay cheap while files change.
- Directory removals are resolved in one store scan and one commit per batch,
  and empty file queries select the top rows instead of sorting every entry.
- Broad file queries collect a bounded candidate set before ranking.

### Fixed

- App and file search now match substrings inside a token, so typing
  `slinger` finds TaskSlinger and `linger` finds it too.
- A configured file-search root that is offline during a scan no longer
  disappears from every later start: the partial index stays marked incomplete
  and is rescanned on the next launch, and its launch history is kept.
- A structurally corrupt index snapshot now forces a rescan instead of
  disabling file search until the store folder is deleted by hand. Index
  format upgrades write the new generation before deleting the old one.
- File watcher changes are flushed within 500 ms even when changes keep
  arriving, and exact-token searches stop at the requested candidate limit.
- Changing a global shortcut now also unregisters the clipboard chord, and the
  in-app Settings, Quit, and Refresh keys follow the configured bindings
  (Alt+, for Settings by default).
- Clipboard history records an external re-copy of the same text, and failed
  launches or opens are shown in the launcher instead of only being logged.
- The Settings depth buttons keep working after the first click, and opening
  Settings no longer hides the launcher.
- Revealing a file in Explorer handles paths with commas or spaces, and
  ShellExecute failures report the real Windows error.
- Config saves sync to disk before the atomic rename, and an empty
  file-search include list falls back to the user profile.
- Quit now drains gracefully: the file-index worker flushes pending launch
  usage and stops before exit, and in-flight settings/clipboard writes finish
  first. Quit paths in the launcher, shortcuts, tray, and footer all use the
  same state-machine path.
- Index-status polling is single-flight with a no-progress timeout: a stalled
  or dead index worker marks the build failed and stops ticking instead of
  multiplying 400 ms timer chains.
- Store mutations are transactional: a failed journal append truncates the
  frame back to its starting length and leaves memory unchanged, compaction
  failures are logged without failing an already-journaled mutation and clean
  up partial generation files, and `ensure_schema`/`replace_entries` roll back
  on persist failure. One-shot fault injection covers each mutation.
- The Settings window shares the main launcher state instead of owning a
  second fallback `Launcher`; settings and file-search scope are borrowed per
  render rather than cloned each frame.
- Clipboard capture uses a Win32 clipboard-format listener on the tray window
  (`WM_CLIPBOARDUPDATE`) instead of a 750 ms polling loop, so copied text is
  captured promptly without idle wakeups.

## [0.19.5] - 2026-12-08

### Added

- `scripts/check.ps1` runs the local quality gate (formatting, lints, and the
  test suite), with an optional MSRV check, since the GitHub CI workflow was
  removed.

### Changed

- Every crate now uses the single workspace version; the per-crate version
  overrides are gone.
- The largest modules were split by concern: `app` into calculator, files,
  keys, results, settings, and window modules; the GPUI launcher into `theme`
  and `rows` modules plus one Settings module per pane; and the drive models
  out of `search_scope`.
- Launcher visibility is decided only by the state machine; the GPUI shell
  executes its commands instead of duplicating show/hide/toggle logic.
- `pirsa-platform` returns a typed `PlatformError` instead of `String`
  errors.
- Shared helpers replaced copies: one `wide()` for Win32 strings, one
  test-support module for config temp paths, and `window_memory` was renamed
  to `window_placement`.

### Fixed

- Removed the last `#[allow(dead_code)]` sites by gating test-only helpers and
  naming the held configuration lock field.

### Performance

- Result rows resolve their target on click instead of allocating a key or
  path for every row on every frame.
- File categories and type labels match extensions case-insensitively without
  allocating.
- The file index refreshes search results when its build finishes instead of
  on every 400 ms tick.

## [0.19.4] - 2026-12-07

### Changed

- Files mode now follows the three-column launcher layout: inverted filter
  tabs, alternating row tints, and a selected row with an accent border. The
  Name/Path/Type header and the Apps footer chip were removed. Type labels
  align right, footer shortcuts sit on the left, and filter tabs are smaller.
- File rows are full-bleed edge to edge with a visible scrollbar, and the
  Settings and Quit icons are grouped at the far right of the footer, and
  row highlights have square corners. App search uses the same full-bleed,
  alternating-row style while keeping its Applications/Results label.
- Calculator mode uses a fixed result card with expression/result badges and
  a full-bleed scrolling history list; its footer keeps only Copy Answer.
- The Calculator label now sits above the result card, and the History label
  is fixed while only its rows scroll.
- Drive labels and free space load off the UI thread at boot; root expansion
  uses a cheap drive-type-only list, so the window appears sooner.
- App ranking uses precomputed usage ids and lowercase names, and results
  carry their app index so the launcher no longer rescans every app per query.
- File indexing checks exclusions once per path using precompiled rules,
  removing repeated lowercasing and suffix allocation on every ancestor.
- File search requests only the rows it can show (24, or 96 in a filtered
  mode) instead of always fetching 200.

## [0.19.3] - 2026-12-06

### Added

- Settings → Keybindings now uses a card layout: each action row shows its
  chord as individual keycap chips plus a Record button.
- Launcher footer hints use GPUI Kit's `Kbd` component for Open Application
  (`Enter`), Hide (`Esc`), and Calc/Search (the configured calculator chord).
- Arrow-key navigation scrolls the result list to keep the selection visible.

### Changed

- App results are more compact and show up to 24 rows.
- Theme and font dropdowns are right-aligned; the default font is Cascadia
  Mono.
- Windows are always centered, and the launcher hides when it loses focus.
- The GPUI UI, Settings window, shell, and `pirsa` binary now live in the
  `pirsa-gpui` crate (`crates/gpui`). The `pirsa` library is the
  UI-agnostic state machine and CLI and no longer depends on GPUI.
- Dev builds emit line tables only and skip dependency debug info; release
  builds use 16 codegen units with thin LTO.

### Fixed

- Launching an app no longer panics with "RefCell already borrowed"; launches
  run off the UI thread.
- The footer no longer disappears when the result list is long.
- The search Clear button is now an X icon.

## [0.19.2] - 2026-12-06

### Changed

- The desktop GUI now runs on GPUI + GPUI Kit. The launcher, calculator,
  history, and Settings window live in the binary crate's `gpui` module, with
  headless GPUI tests instead of `iced_tester`.

### Removed

- The iced `pirsa-ui` crate and the `iced` dependency.

## [0.19.1] - 2026-12-05

### Added

- App search now also enumerates Windows `shell:AppsFolder`, adding packaged
  and shell-registered apps such as Calculator, Settings, Terminal, and Store
  apps that have no Start Menu shortcut.
- Calculator mode now uses a split result card: the expression on the left,
  an arrow in the middle, and the result on the right, each with a small
  `Expression` / `Result` tag. Before anything is typed both halves show a
  dot placeholder. A history list sits underneath, and clicking a row copies
  that result.

### Removed

- Keybinding combinations are no longer shown in the launcher footer in app,
  file, or calculator mode. The hotkey health dot remains, and Settings still
  lists and records the bindings.

- The unused `pirsa-icon` crate; its COM apartment guard moved into
  `pirsa-platform`. The decoded `Icon` model was removed too.

### Changed

- App search rows are text-only; shell icons and monogram tiles were removed.
  File rows keep their file-type glyphs.
- Calculator history rows now center their text vertically inside the row.
- Calculator expressions are shown in Numbat's pretty-printed form with
  number, unit, and operator colors. History stores that formatted expression
  instead of the raw input.

## [0.19.0] - 2026-12-04

### Changed

- File search results now use Material Symbols glyphs from `assets/` by file
  type (images, audio, video, code, fonts, archives, executables, documents);
  directories keep the folder glyph. The shared tile tint follows the theme.
- DESIGN.md architecture and crate dependency diagrams now use Mermaid.

## [0.18.0] - 2026-12-03

### Added

- A separate `pirsa-config` crate owns `settings.toml`, settings and key-binding
  types, file-search scope, window placement, and shared utilities.
- Separate `pirsa-rank` and `pirsa-store` crates own frecency scoring, match
  tiers, stable usage ids, and the redb entry/usage tables. App and file search
  now share one ranking implementation.
- A separate `pirsa-fs` crate owns filesystem scan policy, exclusion rules,
  and watcher setup, so they can be tested without the durable index.
- Separate `pirsa-activation` and `pirsa-icon` crates own global hotkeys,
  single instance, tray, the request queue, and shell icon extraction.
- The Calculator binding is global: its chord opens Pirsa directly in
  calculator mode, and toggles the mode when the launcher is already open.
- Global bindings cannot be cleared in Settings; record a different
  combination instead, so Windows never keeps a stale registration.

### Changed

- Settings → Behavior is now **Settings → Keybindings**. Key sequences are
  recorded by pressing keys, and Toggle launcher, Calculator, Settings, Quit,
  and Refresh index are all configurable.
- Legacy configuration and usage migrations were removed; `settings.toml` is
  the only settings file.
- Index searches are coalesced: a newer query cancels the previous one.
- Full rebuilds are transactional, so a failed scan keeps the existing index.
- Configuration save errors are returned and shown in Settings or the CLI.
- All twelve visible result rows are keyboard-selectable: Ctrl+1..9, Ctrl+0,
  Ctrl+-, and Ctrl+=. The unused `max-results` scope field was removed from
  `settings.toml` and the index fingerprint.

### Fixed

- Recorded keybindings now capture combinations pressed while the Settings
  window has focus; Escape cancels recording instead of closing Settings.
- Recording ignores modifier key presses themselves, so Alt+K is stored as
  Alt+K instead of Alt+Alt, and Ctrl+K as Ctrl+K instead of Ctrl+Control.
- A rejected global hotkey no longer leaves the new combination saved while
  Windows keeps the old one registered.

## [0.17.0] - 2026-12-02

## [0.16.0] - 2026-12-02

### Changed

- Launcher rows now show only the icon, name, and type label; the location
  hint is gone. Rows are compact enough to show twelve results at once.
- The settings preview now appears under **Appearance** instead of having its
  own category.
- Opening Settings no longer hides the launcher. The settings window opens
  immediately and keeps focus, while delayed launcher focus checks no longer
  steal it back.
- All user-editable settings now live in one
  `%LOCALAPPDATA%\Pirsa\settings.toml`. Existing `settings.txt` and
  `search.txt` are migrated once and removed.
- Launcher modes now share the same header, content height, outer padding, and
  footer rhythm. Calculator mode has the same section header and result area as
  app and file search.
- Window backgrounds use a solid theme color instead of a gradient, and the
  launcher and settings windows share the same window radius and background.
- Theme selection remains persisted under `[appearance]` in `settings.toml`;
  tests now cover both the stored choice and the live theme update.

## [0.15.0] - 2026-12-01

### Added

- A durable redb file and folder index in `crates/index`, stored at
  `%LOCALAPPDATA%\Pirsa\index.redb`. Paths are keyed by a normalized Windows
  path and loaded into an in-memory nucleo snapshot for search.
- Frecency is stored in the same redb database for both apps and files:
  `ln(1 + launches)` with a configurable half-life, a bounded additive boost,
  and an empty-query list ordered by raw frecency then mtime.
- Maintenance commands in the main `pirsa.exe`: `--reindex`,
  `--top-usage`, `--reset-usage`, `--add-root`, `--remove-root`, and
  `--list-roots`. Pirsa attaches to the invoking terminal and exits instead of
  starting the launcher.
- A bare `:` trigger lists the most-used and most-recent files.
- A dedicated Numbat 1.24 calculator mode, opened with `Alt+C` after the
  launcher is open (after Alt+Space by default). It lives in its own
  `crates/calc` crate so `pirsa-core` stays fast to compile. Calculator
  results are native Numbat values and errors.
- A **Calculator key** setting with Alt+C (default), Ctrl+Alt+C, Alt+K,
  Ctrl+Alt+K, and Disabled.
- cargo-nextest CI coverage with `.config/nextest.toml`; doctests run as a
  separate `cargo test --doc` step.

### Changed

- Documentation is split: [README.md](README.md) is user-facing, while
  [the architecture specification](spec/README.md) covers architecture,
  indexing, storage, and design decisions.
- File search moved from Turso FTS to redb plus nucleo. App search also uses
  nucleo and the same frecency table instead of `usage.txt`.
- The index uses the `ignore` walker for `.gitignore`, hidden entries,
  exclusions, and system folders, with a 500 ms watcher debounce.
- The persisted index is reused until the scope changes or **Rebuild** is
  pressed. Scope changes still require a restart.
- File and folder results share one ranked list; folders record usage like
  files. Renames are treated as remove + create, so they reset frecency.
- App search no longer evaluates expressions or shows a calculation card.
  Calculator mode is separate, so app names such as `1Password` and `7-Zip`
  are never interpreted by Numbat.
- Local fonts are discovered without retaining their bytes. Startup loads only
  the configured custom families, and a family selected later in Settings is
  read on demand. A large `~/.local/share/fonts` no longer adds multiple
  gigabytes to the launcher process.
- The in-memory index stores entries and nucleo names in parallel vectors,
  shares item IDs with the lookup map, caps the redb page cache at 32 MiB, and
  releases the previous snapshot when a rebuild starts.

### Fixed

- Watcher events inside excluded or system folders (AppData, Program Files,
  Windows, excluded projects) are filtered by full path, so they no longer keep
  the indexer busy at idle.
- A new **Settings → Maintenance** category shows index status, the ten
  most-used apps and files, a manual refresh, and a confirmed launch-history
  reset. This replaces the maintenance side of the old CLI binary.
- Removing or renaming a directory deletes its indexed descendants by key
  prefix; case-only path changes do not create duplicates.
- The previous six-hour full rescan was removed.

### Removed

- Turso, the ngram/FTS index, and `usage.txt`. Existing app usage is imported
  into redb once and the old file is removed; the old `index.db` is no longer
  read and can be deleted.
- The legacy binary folder index and the folder-only result model.
- The separate `pirsa-cli.exe`. Its commands now live in `pirsa.exe`, and its
  maintenance actions are available in Settings.
- `deny.toml`; cargo-deny configuration and its CI job are no longer part of
  the repository.
- The hand-written expression parser and length-unit table from
  `crates/core/src/calc.rs`. Numbat's native syntax is used in calculator mode:
  `log` is natural log, `log10` is base 10, and `1"`/`1'` are not aliases.
- Numbat exchange-rate fetching and plotting are disabled; calculator mode has
  no network dependency and does not draw plots.

## [0.14.0] - 2026-11-28

### Added

- Startup log records the active `%LOCALAPPDATA%\Pirsa` data directory. The
  installer now warns when run elevated, and the README explains that upgrades
  keep settings, usage history, and the folder index.

### Changed

- Folder rows use a pre-rendered 24×24 RGBA folder icon instead of an SVG, so
  iced's `svg` feature and its `resvg`/`usvg` dependency tree are no longer
  needed.
- The app-search placeholder now reads "Type to Search".

### Removed

- Store/UWP app discovery through the `shell:AppsFolder` namespace. Pirsa now
  indexes only Start Menu `.lnk`/`.url` shortcuts.
- The unused `Win32_UI_Shell_Common` and `Win32_System_WindowsProgramming`
  Windows API features.

## [0.13.0] - 2026-11-28

### Changed

- Folder search is now a separate mode. Start a query with the customizable
  folder trigger (default `:`) to search folders only; plain queries search apps
  only. The trigger is edited in **Settings → Folder search** and stored as
  `trigger=` in `search.txt`.
- Folder search results now use the Material Symbols folder icon from
  `assets/material-symbols--folder.svg` instead of a colored initial tile.

## [0.12.0] - 2026-11-28

### Added

- Font files in `~/.local/share/fonts` (on Windows,
  `%USERPROFILE%\.local\share\fonts`) are loaded at startup and their families
  appear in the UI, app-name, and category font pickers. Custom choices persist
  as `custom:<family>` in `settings.txt`.

### Fixed

- App-name, folder-name, and other emphasized text now keep the selected font
  family. Fonts without a semibold face used to fall back to Segoe UI Semibold,
  so changing the app-name font appeared to do nothing.
- Font pickers only list families installed on the machine. A saved choice whose
  font is no longer installed falls back to an available font when Settings
  opens instead of silently rendering in Segoe UI.

## [0.11.0] - 2026-11-27

### Added

- Configurable folder search scope, edited in **Settings → Folder search** and
  stored in `%LOCALAPPDATA%\Pirsa\search.txt`: profile-only (default), fixed
  drives, all drives, or a selected set; extra folders added with the native
  folder picker; include/exclude rules with whole names, `*` globs and `*\path`
  suffixes; search depth 1–12; hidden folders opt-in.
- Persistent folder index (`%LOCALAPPDATA%\Pirsa\folders.index`) built in the
  background, cached per scope fingerprint, capped at 1.5 million folders, with
  progress in the settings window and a **Rebuild** button. Folder queries use
  the index when it is ready and the bounded live walk while it builds.
- `pirsa_core::search_scope` (scope model, parsing, root expansion, exclusion
  matching, fingerprint) and `pirsa_platform::drives` /
  `folder_index` / `folder_picker` modules.
- The settings categories live in the window state (`SettingsCategory`,
  `SettingsMessage::CategorySelected`), and the borderless header emits
  `SettingsMessage::DragWindow`.
- `pirsa-ui` is split into `launcher`, `settings`, `style`, and `tests`
  modules behind `lib.rs`, and the launcher state into `src/app/` (`view`,
  `tests`).
- `rustfmt.toml` (edition 2024) and `deny.toml` (cargo-deny licence, advisory,
  and source policy), plus CI jobs for the 1.88 MSRV and the supply-chain
  check.
- A `Release` workflow that builds the Windows binary and publishes it when a
  `v*` tag is pushed.

### Changed

- Folder search now walks every selected root instead of only the profile, and
  the depth limit applies per root.
- Folder search is no longer behind a `~` / `>` prefix. Every query ranks apps
  and folders together in one list (`pirsa_core::results::merge`, `ResultRow`),
  with folder rows marked **Folder** and apps winning score ties. An empty query
  searches no folders, and `pirsa_core::folders::FolderQuery` / `parse_query`
  are gone.
- `pirsa_core::search::rank_scores` and `pirsa_core::folders::rank_scores`
  return `(score, index)` pairs on one shared scale; `rank_with_usage` keeps its
  old signature.
- System locations (`Windows`, `Program Files`, `ProgramData`, `$Recycle.Bin`,
  `System Volume Information`) are never searched regardless of scope.
- The settings window is borderless like the launcher: it draws its own frame
  and header, the header drags the window, and a **×** button sits beside the
  title.
- Settings use two columns: the categories **Appearance**, **Behavior**,
  **Folder search**, and **Preview** on the left, and the settings of the
  selected category on the right, where every field carries a one-line hint.

## [0.10.1] - 2026-11-26

### Changed

- The `~` / `>` search now lists folders only. Files are still walked for the
  index but never returned, so every result opens in Explorer and the row no
  longer has to distinguish file from folder. The feature is named "folder
  search" throughout (`pirsa_core::folders`, `pirsa_platform::folders`,
  `Message::ActivateFolder`).

## [0.10.0] - 2026-11-26

### Added

- File and folder search. Prefixing the query with `~` or `>` searches the
  files and folders in the Windows profile instead of the Start Menu, ranked by
  name. Results show the trailing path and whether the entry is a file or a
  folder; **Enter** or a click opens it with its default handler. The walk is
  bounded (six folder levels, 20,000 entries, 250 ms), debounced, and the newest
  query always wins.
- **Ctrl+1** … **Ctrl+8** launch the nth visible app row, or open the nth file
  result while in file mode.
- **Tab** opens the Settings window from the launcher.
- The launcher remembers its position per monitor in
  `%LOCALAPPDATA%\Pirsa\window.txt` and restores the last-used monitor. A
  missing monitor falls back to the monitor under the foreground window.
- Start Menu support entries — uninstallers, readmes, help files, release notes,
  licence files, and website shortcuts — are filtered out of the app list by
  whole-word match.
- Tests for file-query parsing and ranking, the bounded-walk helpers, the noise
  filter, per-monitor placement math, file-row rendering, and file-mode state.

### Changed

- `pirsa-core` gained a `files` module and `util::is_noise_name`;
  `pirsa-platform` gained `files` (bounded walk and `open_path`) and
  `window_memory` (placement) modules.
- Showing the launcher no longer re-centers it on every open, so a position the
  user dragged the window to survives hide/show and restarts.

## [0.9.0] - 2026-11-26

### Added

- On-disk icon cache under `%LOCALAPPDATA%\Pirsa\icons`. Only apps whose target
  changed are re-read from the shell, and the cache is pruned automatically
  (entries older than 30 days, or beyond 512 files).
- Continuous integration workflow running `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, the test suite, and a benchmark
  build on Windows.
- Criterion benchmark for the search ranking.
- Tests for queued rescans, batched platform requests, accepted and rejected
  hotkey changes, icon pruning, icon-cache encoding, and the partial-index
  warning.

### Changed

- Changing the global hotkey no longer blocks the UI thread: the round-trip to
  the hotkey thread now runs as a task.
- The launcher view borrows one `ViewState` struct instead of implementing a
  16-method trait, so adding a field no longer touches the trait, its
  implementation, and the test fixture.
- A settings window that fails to open no longer leaves a stale window id
  behind; the id is recorded when the window reports that it opened.
- Pressing **F5** during a scan queues one rescan instead of being ignored.
- Partial-index warnings now show their actual message in the footer, and
  **Esc** closes the Settings window.
- The Settings window scrolls its fields, keeping **Close** reachable on small
  or high-DPI displays.
- Icons are keyed by an app's stable search key rather than its display name.
- Shared dependency versions live in `[workspace.dependencies]`.

### Removed

- The synthetic mouse click used as the last-resort foreground fallback. It
  teleported the cursor and could click the wrong target; the Alt-press fallback
  and the focus retry remain.

### Fixed

- Clicking a result activates the app by its stable search key, so a scan that
  lands between rendering and clicking can no longer launch a different app.
- Icons of apps that disappear from the Start Menu are dropped instead of
  lingering in memory.

## [0.8.0] - 2026-11-26

### Added

- Global hotkey setting. The settings window offers Alt+Space (default),
  Ctrl+Space, Ctrl+Alt+Space, Alt+Shift+Space, Ctrl+Shift+Space, Alt+`,
  Ctrl+`, Alt+Q, Ctrl+Alt+Q, and Ctrl+Alt+P. The binding is re-registered
  immediately; if Windows rejects it, the previous hotkey stays active.
- The footer and tray tooltip show the selected hotkey.

### Fixed

- Deeply nested expressions no longer overflow the calculator's parser stack.
  The recursive-descent parser now caps nesting depth, so a pasted query such
  as thousands of nested parentheses is rejected instead of aborting the
  launcher.

## [0.7.0] - 2026-11-26

### Added

- Settings window, opened with **Ctrl+,**, the footer **Settings** button, or the
  tray menu. It offers separate fonts for UI, app names, and category text, plus
  Light, Dark, Nord, Dracula, Gruvbox, Catppuccin, Tokyo Night, and Solarized
  themes. There is intentionally no "follow system" option.
- Appearance settings persist in `%LOCALAPPDATA%\Pirsa\settings.txt`.
- `Ctrl+,` opens settings from the launcher.
- `iced_tester` dev-dependency with headless widget tests for launcher rows, the
  Settings button, and the settings view.
- App-name and category fonts are stored as separate settings. Legacy
  `settings.txt` files with one `font=` entry apply that font to all three.

### Changed

- Launcher colours are now derived from the active iced theme palette instead of
  hardcoded dark colours. Dark remains Pirsa's original custom palette.
- Text in the launcher and settings views uses the selected font.
- Removed the top-right `ALT + SPACE` keycap and close button from the search
  row. The footer still shows the hotkey status; **Esc** hides the launcher.

### Removed

- Removed the unused icon-variation assets and their generator script. The
  Teal Light app icon itself is unchanged.

## [0.6.0] - 2026-11-26

### Added

- Notification-area tray icon. Left-click opens Pirsa; right-click offers
  **Open** and **Quit**. The icon is re-added automatically when Explorer
  restarts.

### Changed

- The app and tray icon now use the transparent, larger **Teal Light**
  (`#5EEAD4`) window glyph instead of the blue rounded-square icon.
- Split the project into a Cargo workspace: `pirsa-core` holds shared models
  and platform-independent logic, `pirsa-platform` owns all Windows/COM/FFI
  integration, and `pirsa-ui` owns the iced view layer. The root `pirsa` binary
  wires them together.
- The UI now consumes a `ViewModel` trait instead of depending on the
  application state type, keeping the UI crate free of platform code.

## [0.5.0] - 2026-11-25

### Added

- Calculator that evaluates arithmetic written in the search field, including
  parentheses, powers, and common functions such as `sqrt`, `sin`, and `log`.
- Length-unit conversion for `mm`, `cm`, `m`, `km`, `in`, `ft`, `yd`, and `mi`,
  with aliases such as `inch`, `feet`, and `metres`. Typing `1 inch` shows a
  primary conversion plus several equivalents; `1 inch to cm` targets one unit.
- The calculation card is selected first. Enter or a click copies the result
  (unit results copy all shown conversions) and hides the launcher.

### Changed

- Start Menu enumeration and icon extraction now run on dedicated, long-lived
  shell workers that initialize COM as an STA. This keeps blocking shell work
  off executor threads, gives every shell call a consistent apartment, and lets
  scans proceed while an icon batch is still running.
- Search metadata is precomputed when apps are indexed: normalized names,
  character vectors, acronyms, and character lengths are stored in each
  `AppEntry`. Rankings no longer normalize every app on every keystroke or
  allocate temporary name/acronym vectors.
- App lists are sorted by the precomputed search key instead of allocating a
  lowercase string for every comparison.
- Usage ranking now uses one history lookup per matched app instead of two.
- Requested icon size is 64 px so icons stay crisp on higher-DPI displays.
- The search hint now mentions calculation and conversion, and seven app rows
  are shown while the calculation card is visible.

### Fixed

- Scan and icon jobs carry generation tokens. If an older scan or icon batch
  finishes late, it can no longer overwrite newer results.
- F5 is ignored while a scan is already running, preventing duplicate queued
  scans on the shell workers.
- `AppEntry` names and details are read-only with precomputed search text, so
  they cannot drift out of sync with the ranker.
- A failed shell worker now returns a visible indexing warning instead of
  silently leaving the launcher empty.

## [0.4.0] - 2026-11-21

### Added

- Clean-shutdown support: the app now creates a named quit event, and the
  installer uses it to stop a running instance before replacing the binary.

### Changed

- `scripts/install.ps1` now detects a running Pirsa instance, asks it to quit
  cleanly, waits for it to exit, and force-stops it only as a fallback before
  installing the new build. The release build runs first, so a failed build no
  longer leaves the previously installed launcher stopped. Installing without
  `-Startup` now removes a stale startup shortcut, and the script verifies that
  the newly launched instance stays alive.
- Single-instance event handling was generalized so the show and quit events
  share one watcher, and installer/process handling was made more defensive.
- Wake-up signalling between the hotkey thread and the iced subscription uses
  `tokio::sync::Notify` instead of a broadcast channel.
- Start Menu normalization is now shared by indexing and search instead of
  being duplicated, and startup/F5 scan handling uses one code path.
- The F5 rescan runs on the task executor instead of blocking the UI thread.
- Duplicate clear/quit button styles were consolidated into one ghost style.
- Removed the "P" logo from the search row so the field uses the full width.
  The app-list heading is now the drag handle for moving the window.

### Fixed

- Subsequence search no longer panics on app names containing non-ASCII
  characters such as `Über`.
- Keyboard selection is limited to the eight rows that are actually visible.

## [0.3.0] - 2026-11-20


### Changed

- Switched rendering from the CPU rasterizer (`tiny-skia` via `softbuffer`) to
  the GPU (`wgpu`, Direct3D 12/Vulkan). The `web-colors` feature keeps
  gamma-space blending, so the palette and translucent highlights look the same
  as before.

## [0.2.0] - 2026-11-20

### Added

- Real Windows application icons in the result list, read from the shell for
  both Start Menu shortcuts and Store/UWP apps, with a colored initial tile as
  a fallback.
- "Frequently used first" ordering: apps that are launched most often rise to
  the top of the default list and win close search ties. The history persists
  in `%LOCALAPPDATA%\Pirsa\usage.txt`.

### Fixed

- Icon colors no longer appear with red and blue swapped. Windows 32-bit DIBs
  store pixels as BGRA while the renderer expects RGBA; the channels are now
  reordered without changing any values.
- The selected-row highlight is now vertically centered around the app icon and
  label instead of leaving the button padding at the bottom.

## [0.1.0] - 2026-11-20

### Added

- Alt+Space global hotkey and a keyboard-first launcher (arrows, Enter, Esc,
  Ctrl+Q, F5).
- Start Menu and `shell:AppsFolder` indexing, including Store/UWP apps.
- Fuzzy ranking with prefix, substring, word-boundary, acronym, and subsequence
  matches.
- Single-instance handling, focus-aware hiding, and a window icon with product
  and version metadata embedded in the executable.
