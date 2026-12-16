# Pirsa Design

This document describes how Pirsa is built: its architecture, data flow,
storage, search pipeline, and the tradeoffs behind the implementation.

For user-facing documentation, see [README.md](README.md).

## Goals and constraints

Pirsa is a keyboard-first Windows launcher. The design optimizes for:

- Opening immediately from a global hotkey.
- Showing results before the user finishes typing.
- Staying useful with no network connection, account, or telemetry.
- Shipping as one executable with no WebView and no runtime installer.
- Running on Windows 10 and Windows 11.
- Keeping the UI responsive while files and Start Menu entries are indexed.

Rust 1.100.1 or newer and edition 2024 are required to build it. The release binary
uses the Windows GUI subsystem and statically links the MSVC C runtime.

## High-level architecture

```mermaid
flowchart LR
    Hotkey["Global hotkey"] --> Activation
    Tray["Tray menu"] --> Activation
    Second["Second launch"] --> Activation

    subgraph Windows["Windows integration"]
        Activation["pirsa-activation<br/>hotkeys / tray / requests"]
        Platform["pirsa-platform<br/>apps / drives / fonts / window"]
    end

    Activation --> Requests["Request queue"]
    Requests --> Shell["GPUI shell"]
    Shell --> Launcher["Launcher state"]
    Launcher --> Views["GPUI launcher / settings views"]

    Launcher --> Calc["pirsa-calc<br/>fend-core"]
    Launcher --> Index["pirsa-index<br/>in-memory snapshot"]
    Index --> Store["pirsa-store<br/>snapshot + journal"]
    Index --> Fs["pirsa-fs<br/>walker + watcher"]

    Launcher --> Platform
    Platform --> Win32["Win32 APIs"]
    Activation --> Win32
```

The root `pirsa` library crate owns application state (the `Launcher`
state machine and CLI maintenance commands) with no GUI dependency. The
GPUI shell, views, and the `pirsa.exe` binary itself live in
`pirsa-gpui`; platform-specific code, the index, and the calculator live
in their own crates so focused changes stay fast to compile.

## Crate map

| Crate | Responsibility |
| --- | --- |
| `pirsa` (library) | Launcher state machine and messages, settings wiring, maintenance (CLI) commands. No GUI dependency. |
| `pirsa-gpui` | GPUI shell, launcher/settings views, and the `pirsa.exe` binary (`src/main.rs`). |
| `pirsa-activation` | Global hotkeys, single instance, tray icon, and the process-wide request queue. |
| `pirsa-config` | Single `settings.toml` reader/writer, settings and key-binding types, file-search scope, window placement, and shared utilities. No Windows or GUI deps. |
| `pirsa-rank` | Frecency scoring, match-strength tiers, and stable app/file usage ids. Depends on `pirsa-config`. |
| `pirsa-core` | Platform-independent app models and in-memory app search. Depends on `pirsa-config`, `pirsa-rank`, and `pirsa-search`. |
| `pirsa-search` | Dependency-free in-memory text index, tokenizer, and fuzzy matching. |
| `pirsa-store` | Entry/usage snapshots and journal, schema migrations, and batch writes. Depends on `pirsa-rank`. |
| `pirsa-fs` | Filesystem scan policy, exclusion rules, and watcher setup. Depends on `pirsa-config` and `pirsa-store`. |
| `pirsa-index` | In-memory file snapshot and async index handle over `pirsa-store`, `pirsa-search`, and `pirsa-fs`. |
| `pirsa-platform` | Windows integration: app discovery (Start Menu and `shell:AppsFolder`), drives, folder picker, fonts, scan worker, focus, and window placement. |
| `pirsa-calc` | Calculator wrapper over the dependency-free `fend-core` library. |

Dependency direction is intentionally one-way: `pirsa-config` is the bottom
layer, `pirsa-rank` and `pirsa-core` build on it, `pirsa-store` builds on
`pirsa-rank`, `pirsa-fs` builds on `pirsa-config` and `pirsa-store`, and
`pirsa-index` builds on both. `pirsa-activation` builds on `pirsa-config` and
`pirsa-core`; `pirsa-platform` builds on both. `pirsa-core` has no Windows or GUI dependency, `pirsa-gpui` has no direct
Windows FFI of its own (it goes through `pirsa-platform`/`pirsa-activation`), and `pirsa-calc` does not pull Fend into `pirsa-core`.

### Crate dependency graph

Arrows point from a crate to the crates it depends on.

```mermaid
flowchart TD
    Config["pirsa-config"]
    Calc["pirsa-calc"]

    Rank["pirsa-rank"] --> Config
    Core["pirsa-core"] --> Config
    Core --> Rank
    Store["pirsa-store"] --> Rank
    Fs["pirsa-fs"] --> Config
    Fs --> Store
    Index["pirsa-index"] --> Core
    Index --> Store
    Index --> Fs

    Activation["pirsa-activation"] --> Config
    Activation --> Core
    Platform["pirsa-platform"] --> Activation
    Platform --> Core

    Gpui["pirsa-gpui<br/>GPUI shell + views + pirsa.exe"] --> Core
    Gpui --> Calc
    Gpui --> App
    Gpui --> Activation
    Gpui --> Platform

    App["pirsa (state library)"] --> Index
    App --> Platform
    App --> Activation
    App --> Config
```

### External dependency notes

The GUI stack comes from `gpui-kit` (gpui-pre backend; tracked to the
latest minor). Pirsa enables only `gpui-pre`, `component`, and `assets`
on it, so gpui-component's optional extras (tree-sitter grammars,
syntect, speech) stay out of the graph. A few duplicate major versions
remain and are forced by upstream pins, not Pirsa's manifests:

- `toml` 0.8 (via `rust-i18n` in gpui-component, unconditional) alongside
  the `toml` 1.x Pirsa uses directly.
- `windows-sys` 0.61 (via the `windows` 0.62 bindings) and 0.101 (via
  gpui-base's smol/polling chain).
- `syn` 2 + 3, `bitflags` 1 + 2, `itertools` 0.11 + 0.14, and `getrandom`
  0.3 + 0.4 from the proc-macro/plugin ecosystems under gpui-component.

Pirsa's own `notify` was moved to 9.x to match gpui-component's pin, so
the watcher stack exists once (used by `pirsa-fs`). Revisit the rest
when gpui-kit moves its backend to official `gpui`.

## Startup sequence

1. `main` checks for maintenance arguments. If one is present, Pirsa attaches to
   the invoking console, runs the command, and exits without starting the GUI.
2. Otherwise it loads `settings.toml`, initialises the global hotkey, and decides
   whether the launcher should start visible.
3. Local custom fonts are discovered, but only the families already selected in
   settings are read and loaded into GPUI.
4. The GPUI shell opens the launcher window and calls `Launcher::boot`.
5. `Launcher::boot` loads the search scope, starts the file-index worker, and
   opens the window before the Start Menu scan finishes.
6. Background work proceeds independently:
   - the shell worker scans both Start Menu roots and `shell:AppsFolder`;
   - the index worker loads the file snapshot or starts a full scan;
   - the icon worker extracts missing application icons;
   - the tray icon and global hotkey become available.

A second launch of `pirsa.exe` does not start another instance. A named mutex
identifies the running process, and named events request show, settings, or
quit. The tray and hotkey use the same request queue.

## Search pipeline

### App search

Start Menu shortcuts are collected from:

1. `%APPDATA%\Microsoft\Windows\Start Menu\Programs`
2. `%ProgramData%\Microsoft\Windows\Start Menu\Programs`

Packaged and shell-registered apps are then added from the virtual
`shell:AppsFolder` namespace through `IShellItem`/`IEnumShellItems`. Filesystem
entries become executable targets; AppUserModelIDs launch through
`shell:AppsFolder\<id>`. Web links and `.url` files are skipped.

Entries are de-duplicated by display name. Uninstallers, readmes, licence files,
help files, release notes, and website shortcuts are filtered out by whole-word
matching. Each remaining `AppEntry` stores its display name, detail text, launch
target, and precomputed normalized search text.

App ranking uses an in-memory text index over app names. Every query word
must match an exact token, a prefix, or a one-edit prefix; `pirsa-core`
combines the text score with the match tier and frecency and returns the best
rows.
The launcher lists every ranked result in a scrolling list (rendering is
windowed to the viewport). Ctrl+1..9, Ctrl+0, Ctrl+-, and Ctrl+= select
rows 1..12 directly.

### File search

File search is a separate mode, entered with the File search binding
(default `Alt+L`, enter-only: repeating it in Files mode is a no-op;
hiding and reopening returns to app search). Queries in that mode search
files and folders only; app search never matches files.

File search does not query the durable index for every keystroke. At startup
the entries are loaded into an in-memory snapshot with a matching in-memory
text index, and searches run against that snapshot on a blocking worker. This keeps
the UI independent of disk latency and writer locks.

### Match quality and frecency

Match tiers are one million ranking points apart:

| Tier | Match |
| --- | --- |
| 5 | Exact name |
| 4 | Name starts with the query |
| 3 | A word in the name starts with the query |
| 2 | Name contains the query |
| 1 | Path contains the query |

Within a tier, the best text score wins, then frecency adds a bounded boost.
An exact match always outranks a weaker match, even if the weaker item has a
large launch history.

## File index design

### Storage

The durable store is a directory at `%LOCALAPPDATA%\Pirsa\index.store`
(the configured base name `index` is resolved by `pirsa_store::open`):

- `meta.bin`: magic, format version, generation, schema version, scope
  fingerprint, completion flag, roots, and last full scan time.
- `entries-<generation>.bin`: bincode `EntryMeta` records with a header.
- `usage-<generation>.bin`: bincode `UsageStats` records.
- `journal-<generation>.bin`: length- and checksum-prefixed incremental records.
- `LOCK`: exclusive writer lock.

Snapshots are written to a temporary file, synced, and renamed, then `meta.bin`
is replaced atomically. The journal records inserts, removals, usage updates,
and metadata changes; replay ignores a torn tail, and compaction writes a new
generation when the journal exceeds 1 MiB or a tenth of the snapshot.

`EntryMeta` stores the display path, name, normalized path key, directory flag,
mtime, size, indexed timestamp, and an `ItemId`. Paths are keyed in
lower case with backslash separators, so a case-only rename cannot create a
duplicate. The original spelling is retained for display.

### In-memory snapshot

`pirsa-index::search::Snapshot` stores:

- `Vec<Option<EntryMeta>>` with stable slots and tombstones;
- a `HashMap<ItemId, u32>` that maps item ids to slots;
- two `pirsa-search::TextIndex` values, one for names and one for path keys.

Item ids are `pirsa_rank::ids::ItemId` (an `Arc<str>` newtype whose
`serde` encoding is identical to a plain string, so existing stores
stay readable) and are shared between the entry and the map instead of
copied. Inserts
and removals update the text indexes in place; removed slots are tombstoned and
compacted when they exceed a quarter of the live entries. Batched store writes
and snapshot updates are independent of the search path, so a watcher batch
does not rebuild the index. Clears replace the snapshot, releasing the old
capacity, and the index worker is the only writer.

Memory therefore scales linearly with the number of indexed entries. This is a
deliberate tradeoff: it makes every query an in-memory scan and keeps the UI
responsive without a database read per keystroke.

### Full scans and rebuilds

A full scan:

1. Marks the index incomplete.
2. Clears the entries table and the live snapshot.
3. Walks every configured root into one entry list.
4. Replaces the store entries and rebuilds the snapshot and its search index.
5. Marks the index complete and stores the scope fingerprint.

If a scan fails or is interrupted, the completion flag remains false and the
next start rescans instead of trusting a partial table.

Only folders added explicitly are indexed; the first run seeds the user profile
as the single root. Drive presets no longer exist, and legacy drive-mode
settings are migrated to that profile root.

Scope changes are saved immediately but require a restart because the running
index keeps the roots it loaded. **F5** and **Rebuild** rescan with the current
running scope. A disconnected drive does not wipe a usable index.

### Walker

The index uses the `ignore` crate so that:

- `.gitignore`, global git ignore, and git exclude files are honoured;
- dot/tool artifact names can be skipped through an editable list;
- explicit exclusions win over includes;
- Windows system directories are skipped;
- symlinks and junctions are not followed.

Exclusions can be whole names (`node_modules`), `*` globs (`temp*`), or path
suffixes (`*\bin`). The walker checks ancestors as well as the entry itself, so
a file inside an excluded tree is never indexed.

### Watcher

A `notify` watcher follows the same roots. Events are debounced for 500 ms and
then reconciled by re-statting each changed path:

- Create/Modify inserts or replaces the entry.
- Remove deletes the path and, for directories, all descendants sharing the key
  prefix.
- Rename is treated as remove + create to avoid fragile platform-specific event
  pairing.

Events inside excluded or system folders are dropped before they reach the
indexer. This was important for idle CPU: writing AppData or Program Files can
otherwise generate endless events.

### File ranking details

The file snapshot uses the same tier model as app search. A name match uses
the text index; a path-only match enters at tier 1. Usage is looked up by item id and
converted to a ranking boost. Empty queries are ordered by raw frecency first,
then by modification time.

## Frecency

Frecency combines frequency and recency:

```text
raw   = ln(1 + launch_count) * 0.5 ^ (age / half_life)
norm  = clamp(raw / 5.0, 0, 1)
boost = norm * freq_boost * 10_000 ranking points
```

The default half-life is 30 days, the saturation constant is 5.0 (about 150
launches “today”), and the maximum boost is 5,000 points. The boost is additive
inside a match tier; tiers are a million points apart, so an exact match cannot
be defeated by usage.

Apps and files share the same usage table and formula. The tunables live in
`settings.toml` under `[file-search]`:

| Key | Default | Meaning |
| --- | --- | --- |
| `frecency-half-life-days` | `30` | Time for the recency factor to halve |
| `frecency-boost` | `0.5` | Maximum additive boost |
| `empty-query-top-n` | `20` | Rows shown for an empty file query |

Changing these values affects ranking only; it does not rebuild the index.

## Calculator architecture

The calculator lives in `crates/calc` and wraps `fend-core`, a dependency-free
unit-aware calculator library. Fend supplies units, arbitrary-precision
arithmetic, trigonometric and logarithmic functions, variables, and complex
numbers; Pirsa only adds the result model and the persistent context. Keeping
Fend out of `pirsa-core` means ordinary app and file search builds do not pay
its compile cost.

The calculator is created lazily on the first calculator-mode entry. It keeps a
persistent Fend context for the lifetime of the launcher, so assignments such as
`x = 5` remain available across entries.

Fend semantics are preserved:

- `log` is base 10; `ln` is the natural logarithm.
- `4K` means 4 kelvin.
- `in` is the conversion keyword, so write `2 inch` instead of `2 in`.
- Errors are kept in state but not displayed while typing; the card stays in
  its placeholder state until a valid result is available.
- Currency exchange rates are not configured, so there is no network dependency.

Calculator mode is separate from app/file search. App names such as
`1Password`, `7-Zip`, `4K`, and `5G` are never parsed as expressions.

Clipboard mode (`src/app/clipboard.rs`) is the fourth mode, opened by the
Clipboard binding (default `Alt+J`, global). The tray window registers a
Win32 clipboard-format listener (`AddClipboardFormatListener`) and posts a
shell request on `WM_CLIPBOARDUPDATE`; the shell reads the clipboard sequence
number (`pirsa-platform::clipboard::sequence`) and new text on the UI thread
via GPUI, with no polling loop. The state machine dedupes (re-copying moves an
entry to the front), caps history at 50 entries / 256 KB per entry, suppresses
Pirsa's own writes, and persists to `clipboard-history.toml` beside the index
data. Selecting an entry copies it back through the existing
`Effect::Clipboard` path.

The result band sits at the top of calculator mode with no inner box:
`EXPRESSION` (muted) and `RESULT` (theme accent) labels share one horizontal
line, and below them the expression aligns left and the result (semibold)
aligns right at the same font size, with a small arrow centered on a
full-height vertical hairline between them and a hairline divider below. With no live
result, both halves show a `...` placeholder instead of a separate
empty-state card. `CalcResult` keeps the typed expression and the plain result
string for history and copied text; `CalcSpan` runs remain in the model for
syntax coloring, but fend currently yields none. Fend's `approx.` marker on
inexact results is stripped when the result is built, so the plain value is
what is shown, kept in history, and copied. Completed calculations are
kept in a history below it, newest first; copying a result or leaving
the mode records it, while partial expressions typed along the way are never
stored. Each history row uses the same style as the other result lists (32px rows,
alternating stripes, accent-barred selection) and can be clicked to copy
that result. Up/Down walks the history with the live result one step
above the newest entry: the selected row gets the other lists' highlight
(accent left bar, full-bleed to the right edge) and is scrolled into
view, the band previews that entry, and Enter copies it; typing a new
expression clears the selection. History is not written to `settings.toml`;
  the newest 50 completed calculations persist in
  `%LOCALAPPDATA%\Pirsa\calculator-history.toml`, loaded off the UI thread at
  boot and written through the same coalescing async `PersistState` writer as
  clipboard history. Entries completed before the boot load lands merge ahead
  of the loaded file entries, and clearing from Settings discards a pending
  load and writes the empty list.

## Platform integration

`pirsa-platform` owns Windows-specific behavior:

- **Global hotkeys** — launcher and calculator chords are registered with
  `RegisterHotKey` on one thread with separate ids and are changeable at runtime.
- **Single instance** — named mutex plus named show/settings/quit events.
- **Tray icon** — notification-area icon with Open, Settings, and Quit; it is
  restored after Explorer restarts.
- **Start Menu and icons** — dedicated shell workers with an STA COM apartment.
  Icons are extracted through `IShellItemImageFactory` and cached on disk under
  `%LOCALAPPDATA%\Pirsa\icons`.
- **Focus and placement** — the launcher returns focus to the previous window
  when hidden, and remembers per-monitor placement in `[window]` inside
  `settings.toml`.
- **Fonts** — local fonts are discovered without keeping their bytes. Startup
  loads only configured custom families; other families are loaded when chosen.
- **Drives and folder picker** — drive enumeration and the native Windows folder
  picker for extra search roots.

The hotkey defaults to Alt+Space. Win+Space is reserved by Windows for keyboard
layout switching, and intercepting it with a low-level hook fights the shell, so
Pirsa does not try.

## Settings and persistence

Pirsa stores its state under `%LOCALAPPDATA%\Pirsa`:

| File | Contents |
| --- | --- |
| `settings.toml` | All user-editable settings: fonts, theme, keybindings, file-search scope, frecency tunables, and window placement |
| `index.store` | Durable entries, usage, metadata, and journal for the file index |
| `clipboard-history.toml` | Persisted clipboard history (newest 50 entries) |
| `calculator-history.toml` | Persisted calculator history (newest 50 calculations) |
| `icons` | Cached application icons |
| `launcher.log` | Startup, index, and error diagnostics |

Settings changes apply immediately. The corner radius preset
(`[appearance].corner-radius`: `square`, `s`, `m`, `l`, `xl`) scales the
window, large-surface, and control radii together — `m` matches the
previous fixed radii — and applies immediately like the theme. Scope changes that alter the index are
saved immediately but require a restart, and the settings window says so.

The settings window opens without hiding the launcher. Both windows share the
single `Launcher` state handle (`Rc<RefCell<Launcher>>` on the UI thread); the
settings view borrows settings, scope, and other fields for each render
instead of cloning them or keeping a second launcher copy. An open request is
tracked before the window id arrives so focus events from the new window do
not close the launcher, and delayed launcher focus checks are skipped while
Settings is open.

Test isolation matters here: tests must never overwrite the installed app's
real `settings.toml`. Test/preview launchers built with
`Launcher::empty_with_scope` carry explicit temporary `config_path` and
`clipboard_path` values, so their settings, scope, and clipboard saves go to
`save_to` temp files; production launchers leave both paths unset and use
the shared file (which also honours `pirsa_config::config::set_test_config_path`
for integration tests that boot the real shell).

## Maintenance interface

Maintenance commands live in the main binary; there is no separate CLI
executable. Commands are parsed before the GUI starts. When one is present,
Pirsa attaches to the invoking terminal, runs the command, and exits.

```text
pirsa.exe --reindex
pirsa.exe --top-usage [N]
pirsa.exe --reset-usage [--yes]
pirsa.exe --add-root <PATH>
pirsa.exe --remove-root <PATH>
pirsa.exe --list-roots
```

The release binary uses the Windows GUI subsystem. A shell that needs to wait
for completion should use `Start-Process -NoNewWindow -Wait`. The index directory
holds a writer lock, so index and usage commands require Pirsa to be closed. Root edits change
`settings.toml` and take effect on the next start.

The same operations are exposed in Settings:

- **File search** — search folders, excluded names, dot/tool artifact list,
  depth, index state, and rebuild.
- **Maintenance** — index state, most-used apps/files, refresh, a confirmed
  launch-history reset, and clearing calculator history.

## Build, release, and testing

The workspace contains eleven crates (`activation`, `calc`, `config`, `core`,
`fs`, `index`, `platform`, `rank`, `search`, `store`, and `gpui`) plus the
`pirsa` library/binary crate in `src/`. The shipped executable is the
`pirsa-gpui` binary (`crates/gpui/src/main.rs`), which depends on the `pirsa`
library for application state and maintenance commands.

Release builds (`cargo build --release`, as used by `scripts/install.ps1`):

- statically link the MSVC C runtime via `.cargo/config.toml` (`+crt-static`);
- use `panic = "unwind"` (the default), thin LTO, 16 code-generation units,
  and symbol stripping. A separate `release-opt` profile (fat LTO, one
  code-generation unit) exists for experiments but is not the shipped build;
- have no dependency on `VCRUNTIME140.dll` or the UCRT;
- use `wgpu` for rendering, with Direct3D 12 or Vulkan.

Tests run with cargo-nextest:

```powershell
cargo nextest run --workspace
```

There are no doctests; nextest is the whole suite. Builds are
incremental, but `target/` grows to tens of GB with the GPUI graph:
run `cargo clean` when disk pressure matters, or set
`RUSTC_WRAPPER=sccache` (with sccache installed) to share the
dependency cache across checkouts. GPUI tests use
`gpui-kit`'s headless `TestAppContext` to exercise the launcher and settings
views. GUI tests
must not launch the app, drive its windows, or take screenshots.

The install script builds the release binary (or, with `-Dev`, a dev-profile
binary for faster test cycles), copies it to
`%LOCALAPPDATA%\Programs\Pirsa`, creates a Start Menu shortcut, and optionally
creates a startup shortcut. It asks a running instance to quit through its named
quit event and builds before touching the running copy, so a failed build leaves
the existing installation intact.

## Project layout

```text
crates/
  config/              settings.toml, types, and shared utilities
    src/
      lib.rs           public config models and re-exports
      config.rs        one settings.toml reader/writer and window state
      search_scope.rs  includes/excludes/dot names/depth/frecency, [file-search]
      keybind.rs       recordable key chords and bindable commands
      settings.rs      font/theme/corner-radius choices and [bindings]
      util.rs          normalization, SearchText, noise filter, logging
  rank/                frecency, match tiers, and stable usage ids
    src/
      lib.rs           public ranking re-exports
      frecency.rs      usage stats, decay, normalization, boost
      matching.rs      shared match-strength tiers
      ids.rs           app/file item ids and normalized path keys
  core/                platform-independent logic (no GUI or Windows deps)
    src/
      lib.rs           public models and module re-exports
      model.rs         AppEntry, FileEntry, LaunchTarget, ScanResult, Icon, HotkeyStatus
      results.rs       result row model
      search.rs        in-memory app search with the shared rank crate
      text.rs          re-exported query tokenizer
  calc/                calculator wrapper over fend-core
    src/lib.rs         Calculator, CalcResult, CalcKind, native fend output
  search/              dependency-free in-memory text index
    src/lib.rs         tokenizer, inverted index, exact/prefix/fuzzy matching
  store/               durable snapshot + journal storage
    src/
      lib.rs           Database handle, public API, in-memory Store state
      model.rs         EntryMeta and the on-disk file layouts
      journal.rs       append-only journal framing, replay, application
      snapshot.rs      atomic snapshot writes/reads, generation loading
      tests.rs         store round-trip, torn-journal, and locking tests
  fs/                  filesystem scan policy and watching
    src/
      lib.rs           public scan and watch re-exports
      walker.rs        ignore-based scan, system/exclusion filters
      watcher.rs       notify setup and event filtering
  index/               file index over pirsa-store, pirsa-search, and pirsa-fs
    src/
      search.rs        in-memory snapshot, tiers, empty-query list
      service.rs       writer thread, debounce, usage, async handle
      scan.rs          full scans, incremental path application, CLI reindex
      service/tests.rs index worker and usage-flush tests
  activation/          global activation and request queue
    src/
      lib.rs           startup, hotkey changes, public re-exports
      hotkey.rs        RegisterHotKey thread and chord changes
      instance.rs      named mutex and show/quit events
      requests.rs      process-wide request flags and notifier
      tray.rs          notification-area icon and menu
  platform/            Windows integration (no GUI)
    src/
      lib.rs           startup and platform re-exports
      apps.rs          Start Menu + shell:AppsFolder scanning, ShellExecute,
                         icon extraction via IShellItemImageFactory
      clipboard.rs     clipboard sequence-number helper (listener in activation/tray)
      com.rs           RAII STA COM apartment guard
      console.rs       console attachment for maintenance commands
      drives.rs        drive enumeration
      error.rs         typed platform errors
      folder_picker.rs native folder picker for the file-search scope
      folders.rs       ShellExecute open/reveal for files and folders
      local_fonts.rs   discovers custom fonts without retaining every file
      shell.rs         dedicated app scan and icon workers
      window.rs        show/hide, focus, monitor enumeration
      window_placement.rs per-monitor placement memory
  gpui/                GPUI shell, launcher/settings views, and the binary
    build.rs           embeds icon and version metadata (Windows resources)
    src/
      main.rs          GPUI bootstrap: console CLI first, then the GUI
      lib.rs           public view types, actions, effects, palette
      shell.rs         window lifecycle and platform bridge
      rows.rs          launcher result rows, calculator card, footer
      theme.rs         VS Code theme palettes and font application
      settings/
        mod.rs         settings window chrome and action dispatch
        appearance.rs  theme picker, corner radius, and fonts
        file_search.rs search roots, exclusions, and index controls
        keybindings.rs keybinding recording UI
        maintenance.rs index status and usage list
    tests/             headless GPUI launcher/settings integration tests
src/                     the pirsa library crate (no binary of its own)
  lib.rs               re-exports app and cli
  app.rs               launcher state, settings window, query modes, view state
  app/                 per-mode logic under the state machine
    calculator.rs      calculator mode
    clipboard.rs       clipboard history capture, filtering, persistence
    files.rs           file-search mode and reveal
    keys.rs            keyboard handling
    results.rs         app/file result computation and launching
    settings.rs        settings actions and usage rows
    window.rs          show/hide/focus handling
    tests.rs           state-machine unit tests
  cli.rs               --reindex, usage, and root maintenance commands
.config/nextest.toml        nextest timeout and failure-reporting policy
.cargo/config.toml          static MSVC CRT for the release binary
scripts/check.ps1             local quality gate: fmt, clippy, nextest
                              (no CI by design; this script is canonical)
scripts/install.ps1         release or -Dev build/install/startup helper
scripts/make-icon.ps1       regenerate icon assets from the source SVG
assets/                     icons and generated image assets
DESIGN.md                   this document
README.md                   user documentation
PERFORMANCE.md              performance rules, benches, and deferred items
```

## Design decisions and tradeoffs

- **Custom in-memory index + snapshot store.** The launcher already keeps every
  entry in memory, so a small inverted index handles exact, prefix, and fuzzy
  matches without a search-engine dependency. The durable store is a compact
  snapshot plus an append-only journal, which removes Tantivy and its feature
  compatibility surface.
- **Frecency inside tiers.** Tiers are far enough apart that an exact match
  always wins, while usage still breaks ties among similar matches.
- **Fend instead of a full language.** `fend-core` is a dependency-free,
  unit-aware calculator library, so the calculator keeps unit math and
  variables without a vendored parser, typechecker, or module system, and
  `pirsa-core` and normal search iteration stay fast.
- **Lazy local fonts.** A font directory can contain gigabytes of files. Keeping
  only paths and family names avoids a multi-gigabyte startup cost.
- **One binary, no CLI executable.** Maintenance commands live in `pirsa.exe`
  and the main actions are available in Settings, so there is no second artifact
  to install or keep in sync.
- **Scope changes require a restart.** The running snapshot and watcher are tied
  to the roots they loaded. Restarting is simpler and safer than reconciling an
  in-flight scope change.
- **No “follow system” theme.** Themes are explicit so the launcher's appearance
  is stable across Windows theme changes.
- **Solid surfaces and one mode shell.** App search, file search, and calculator
  share the same header, content height, padding, and footer. Window backgrounds
  use solid theme colors rather than gradients, and the theme choice is stored as
  `[appearance].theme` in `settings.toml`.
- **Scrolling results with windowed rendering.** Every ranked result is listed
  in a scrolling list; only the rows near the viewport are built each frame,
  with spacer heights preserving scroll geometry. Ctrl+1..9, Ctrl+0, Ctrl+-,
  and Ctrl+= jump directly to rows 1..12.

## Known limitations

- The file snapshot scales with the number of indexed entries.
- Calculator mode does not fetch exchange rates, plot, or evaluate date/time
  expressions.
- There is no MSI installer, auto-updater, or multi-user service mode.
- The release binary uses the Windows GUI subsystem, so maintenance commands
  need a waiting shell when invoked from PowerShell.
