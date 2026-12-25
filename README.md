# Pirsa (Blood port)

A port of [Pirsa](https://github.com/gunungpw/pirsa/tree/pirsa-rune) 0.21.0 - a fast, keyboard-first Windows
launcher - from Rust to the Blood language (`package.blood`, `src/*.blood`,
`c/platform_win.c`). The original Rust/Rune implementation lives on the
`pirsa-rune` branch.

The original workspace is split into crates (`pirsa-core`, `pirsa-search`,
`pirsa-rank`, `pirsa-store`, `pirsa-index`, `pirsa-fs`, `pirsa-config`,
`pirsa-calc`, `pirsa-app`, `pirsa-platform`, `pirsa-rune`). The port keeps the
same layering as namespaces in one binary package, plus a native GUI shell:

| Rust crate / module | Blood file | Namespace |
| --- | --- | --- |
| `pirsa-search` | `src/search.blood` | `pirsa.search` |
| `pirsa-rank` | `src/rank.blood`, `src/util.blood` | `pirsa.rank`, `pirsa.util` |
| `pirsa-core` | `src/model.blood` | `pirsa.core` |
| `pirsa-config` (scope) | `src/scope.blood` | `pirsa.scope` |
| `pirsa-config` (keybinds) | `src/keybind.blood` | `pirsa.keybind` |
| `pirsa-config` (settings/themes) | `src/settings.blood` | `pirsa.settings` |
| `pirsa-config` (settings.toml) | `src/config.blood` | `pirsa.config` |
| `pirsa-store` (JSON + Rust bincode) | `src/store.blood`, `src/bincode.blood` | `pirsa.store`, `pirsa.bincode` |
| `pirsa-fs` (walker) | `src/walker.blood` | `pirsa.walker` |
| `pirsa-index` (snapshot/search/scan) | `src/index.blood` | `pirsa.index` |
| `pirsa-index` (background worker) | `src/worker.blood` | `pirsa.worker` |
| `pirsa-calc` | `src/calc.blood` | `pirsa.calc` |
| `pirsa` app state machine | `src/app.blood` | `pirsa.app` |
| `pirsa-platform` (Win32 integration) | `src/platform.blood`, `c/platform_win.c` | `pirsa.platform` |
| Local font discovery (`local_fonts`) | `src/fonts.blood` | `pirsa.fonts` |
| Unicode symbol search | `src/unicode.blood` | `pirsa.unicode` |
| `pirsa` CLI maintenance | `src/cli.blood` | `pirsa.cli` |
| `pirsa-rune` shell (reimplemented on `pkg/ui`) | `src/gui.blood` | `pirsa.gui` |

## Ported and tested

- **Text index** (`pirsa.search.TextIndex`): tokenizer, exact / prefix /
  substring (trigram) / one-edit fuzzy (ASCII variant generation and
  Unicode-aware edit distance), acronym tokens, lazy slot removal, candidate
  saturation optimization, multi-word intersection.
- **Ranking**: frecency (log launch count + exponential decay), normalization,
  bounded boost points, match tiers, combined score, stable item ids and
  `path_key` normalization, empty-query ordering.
- **Core models**: `AppEntry`, `LaunchTarget`, file categories/labels,
  `HotkeyStatus`, `ResultRow`, `AppIndex`, `rank_apps` (including the
  letters-in-order subsequence fallback).
- **Settings and scope**: all 44 themes with exact keys/labels/dark flags and
  palette hex tables generated from the Rust source, fonts (including custom
  local fonts), corner radii, key chords and all 10 binding actions,
  `SearchScope` defaults, root dedupe, exclusions (names / globs / suffixes),
  dot-name list, fingerprint, compiled scope, TOML read/write through the
  Blood `toml` package. Shared `settings.toml` with section-preserving saves,
  atomic writes, corrupt-file `.bad-<secs>.toml` backup + repair.
- **Store**: `EntryMeta`, schema gate (v4, usage survives), generation
  counter, entry/usage/meta separation, replace/insert/remove/usage operations.
  Commits write **both** a JSON snapshot and the original Rust Pirsa **bincode
  v2** generation files (`meta.bin`, `entries-N.bin`, `usage-N.bin`,
  `journal-N.bin`). `open()` reads the JSON snapshot when present and otherwise
  imports an existing Rust `.store` directory, replaying its checksum-framed
  journal (torn tail tolerated). So the port can read Rust Pirsa stores and
  Rust Pirsa can read stores this port writes.
- **Filesystem walker**: scope-driven walk with depth limit, system-directory
  root anchoring, dot/exclusion pruning, symlink skipping, completeness
  report.
- **File index**: dual name/path text indices, tombstones and compaction,
  frecency+recency empty-query ordering, ranked search with tie-breaks,
  synchronous reindex, snapshot load from the store.
- **Background index worker + watcher** (`pirsa.worker` and Win32 watcher):
  a forked `PoolTasks` worker owns the snapshot/store and handles
  `Scan`, `Search`, `RecordUsage` commands over `std.sync.Channel`s, emitting
  `ScanDone`, `SearchDone`, `UsageSaved`, `Stopped` events. A native
  `FindFirstChangeNotification` watcher thread (C shim) reports directory
  changes. `pirsa --watch [SECONDS]` runs the worker + watcher end-to-end and
  rescans on changes.
- **Calculator**: tokenizer + recursive-descent evaluator in pure Blood with
  assignment, variables across evaluations, `to`/`in` conversions, percentages,
  functions (`sqrt`, `log`/`ln`/`log2`, trig, `exp`, `abs`, rounding…), an SI
  unit table (length, mass, time, data, volume, speed, energy, power,
  pressure, temperature K, angle), fend-style trailing-unit binding including
  the denominator-parenthesization fix, fend-like number formatting via
  `std.text.push_f64_trimmed`, and the input-length/`10^10^10` work bounds.
- **Launcher state machine** (`pirsa.app.Launcher`): Search / Files /
  Calculator / Clipboard / Unicode modes, query handling, selection
  navigation, activation results (`Activation`), app/index scans, file
  filtering and sorting, clipboard capture (dedupe, own-write suppression,
  50-entry cap, previews), calculator history (50 entries, navigation, copy),
  history persistence to `clipboard-history.toml` / `calculator-history.toml`,
  settings and scope actions, binding conflict checks and reset, usage rows,
  and `perform_activation` (real launch/open/copy side effects).
- **Win32 platform shim** (`c/platform_win.c` + `pirsa.platform`):
  - Start Menu shortcut scanning from user/common Programs folders
    (`.lnk`/`.url`, six-level depth cap, noise filtering, duplicate
    suppression) plus **`shell:AppsFolder` COM enumeration** for packaged/UWP
    apps, merged and sorted into `ScanResult`.
  - Launching/opening via **`ShellExecuteW`** (UTF-8 in, UTF-16 internally).
  - Clipboard sequence number, Unicode text read, and text write.
  - Recursive directory watcher thread.
  - Hidden tray window thread with `Shell_NotifyIconW` icon and right-click
    menu (Open / Settings / Quit), global hotkeys via `RegisterHotKey` with a
    Win32 modifier/VK mapping for `KeyChord`, and single-instance mutex with
    second-launch wake-up.
  - Native folder picker (`IFileOpenDialog`, pick folders).
- **Local fonts** (`pirsa.fonts`): `<home>/.local/share/fonts` scanning and
  SFNT/TTC `name`-table family parsing (Windows UTF-16BE + legacy Latin-1,
  typographic family preferred, nested files up to depth 3, `.ttf/.otf/.ttc/.otc`).
- **Unicode symbol mode**: the 8,852-symbol table (`assets/unicode-symbols.tsv`)
  with `U+XXXX`/`0xXXXX` lookup, word matching, exact/prefix/word-prefix
  ranking, launcher mode integration, copy-to-clipboard activation.
- **GUI shell** (`pirsa.gui`, built on Blood's `pkg/ui`): native window with
  the settings-driven theme palette, search field, clickable result rows with
  selection highlight, calculator view with history list, settings panel
  (cycle theme/corner radius, file-result font size, animations, clipboard
  capture pause, add search folder via native picker, rebuild index, reset
  usage, clear calculator/clipboard history), keyboard shortcuts (Enter,
  Up/Down, PageUp/Down, Home/End, Esc, F5, Alt+, / Alt+K / Alt+L / Alt+J /
  Alt+U, Ctrl+W/E, Ctrl+S / Ctrl+Shift+S, Ctrl+Q, Ctrl+1-9), global hotkey +
  tray event polling, OS clipboard polling, and filesystem-watcher-driven
  index refresh.
- **CLI** (`src/cli.blood`):
  - `--reindex`, `--top-usage [N]`, `--reset-usage [--yes]`,
    `--add-root PATH`, `--remove-root PATH`, `--list-roots`, `--help`,
    `--version`,
  - `--find TERM`, `--calc EXPR`, `--scan-apps`, `--symbol QUERY`,
    `--launch APP`, `--open PATH`, `--clipboard-get`, `--clipboard-set TEXT`,
    `--local-fonts`, `--watch [SECONDS]`,
  - `--session` — a headless line-oriented shell that drives `Launcher` from
    stdin (including real OS launch/open/clipboard writes, clipboard polling,
    app scan, unicode, usage save, watcher/worker tests).
- **Tests**: 148 Blood tests cover search/fuzzy, ranking, settings/themes,
  config round-trips and corrupt repair, store durability, Rust bincode store
  import/journal replay/dual-format writes, bincode varint/checksum round
  trips, walker exclusions, snapshot search/ordering, calculator
  expressions/units/errors, launcher modes/search/files/clipboard/calculator/
  unicode, history persistence, Start Menu + AppsFolder scanning, ShellExecute
  error path, clipboard round-trip, watcher notification, tray/hotkey thread,
  local font parsing, background worker scan/search/usage, and GUI helpers.

## Remaining differences from the Rust original

- **GUI fidelity**: the Rune shell's exact visual design (fonts per role,
  icons, category badges, animations, settings panes with binding recorder,
  theme palette previews, file tabs, calculator split card) is simplified to a
  functional `pkg/ui` window. Tray/hotkey activation brings the launcher state
  forward but does not hide/show or foreground the OS window (a single window
  stays open).
- **In-GUI keybinding recording**, per-role font pickers, file type tabs and
  the settings "most-used" list are not exposed in the GUI (the underlying
  launcher/settings/scope APIs are all present and tested; the CLI session can
  exercise them).
- **GUI index refresh** rescans synchronously on F5 / watcher change rather
  than using the background `pirsa.worker` (the worker and its tests exist;
  wiring it into the UI state would require linear task handles in `ShellState`).
- **Single-instance** wakes the running tray window but does not transfer the
  invocation's arguments; windows are not hidden from the taskbar or centered
  by our code (handled by `pkg/ui`).
- **Calculator** covers the documented/tested expression, function, and unit
  set rather than fend's full symbolic algebra (e.g. fend's fraction
  pretty-printing like `5i/18 m / s`).
- **Clipboard capture** polls the clipboard sequence number on the GUI timer
  instead of a dedicated watcher thread; paused copies are skipped without
  reading, matching the capture semantics.
- **Store**: the JSON snapshot is an extra file alongside the Rust bincode
  generation files; both are written on each commit.

## Build and run

```powershell
blood check
blood test
blood lint
blood build -o .\pirsa.exe    # unified GUI + CLI; installer flips subsystem to GUI

.\pirsa.exe --help
.\pirsa.exe --scan-apps
.\pirsa.exe --calc "1 inch to cm"
.\pirsa.exe --symbol "heart"
.\pirsa.exe --reindex
.\pirsa.exe --find report
.\pirsa.exe --launch Notepad
.\pirsa.exe --open "."
.\pirsa.exe --watch 10
.\pirsa.exe --session
.\pirsa.exe                    # tray launcher (hidden unless --show)
```
