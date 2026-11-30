# Pirsa

<img src="assets/icon.png" alt="Pirsa icon" width="72" align="right" />

A fast, keyboard-first launcher for Windows, built with **Rust** and **iced**.

Repository: [github.com/gunungpw/pirsa](https://github.com/gunungpw/pirsa)

![Pirsa](docs/screenshot.png)

Press **Alt+Space** (the default) anywhere to open it, type a few letters, press
**Enter**. Pirsa searches the Start Menu and gets out of the way.

## Features

- **Open from anywhere** — the app lives in the background with no taskbar
  button. The global hotkey defaults to **Alt+Space** and can be changed in
  Settings.
- **Start Menu search** — indexes both per-user and all-user Start Menu
  shortcuts.
- **Fuzzy matching** — prefix, substring, word-boundary, acronym (`vsc` →
  Visual Studio Code) and subsequence matches, ranked sensibly.
- **Frequently used first** — apps and files you launch most often rise to the
  top of the list and win close search ties. Frecency is stored in the same
  durable redb index as the file paths.
- **Calculator mode** — open Pirsa, then hold Alt and press C to switch to a
  dedicated Numbat calculator. Type
  `2 * (3 + 4)`, `sqrt(16)`, `1 inch to cm`, `100 km/h to mph`, or
  `1 GiB to MB`. Press Enter to copy the result. The calculator is separate
  from app and file search, so app names are never parsed as expressions.
- **Numbat units** — SI, imperial, US customary, data, time, mass, speed,
  temperature, cooking, and more, with native Numbat syntax and semantics.
- **File search** — prefix a query with the trigger (default `:`) to search
  files and folders across the indexed drives, e.g. `:report`. Paths are
  matched with nucleo and ranked by match quality plus frecency. The durable
  redb index is built in the background. Enter opens the selected file or
  folder.
- **Real application icons** — every row shows the app's actual Windows icon,
  read from the shell for Start Menu shortcuts, with a colored initial tile only
  as a fallback. Icons are cached on disk, so later launches only ask the shell
  about new or updated apps.
- **Keyboard-first** — arrow keys to move, Enter to launch, **Ctrl+1…8** to
  launch a row directly, **Tab** for Settings, Esc to hide. Uninstallers,
  readmes, and website shortcuts are filtered out of the app list.
- **One instance** — launching `pirsa.exe` again reveals the running launcher
  instead of starting a second copy.
- **Tray icon** — left-click it to open Pirsa; right-click for **Open**,
  **Settings**, and **Quit**. The icon is restored automatically if Explorer
  restarts.
- **Settings window** — change UI, app-name, and category fonts independently,
  choose Light, Dark, Nord, Dracula, Gruvbox, Catppuccin, Tokyo Night, or
  Solarized themes, and pick the global hotkey. Changes apply immediately and
  persist in `%LOCALAPPDATA%\Pirsa\settings.txt`.
- **Focus-aware** — hiding returns focus to the window you came from; clicking
  elsewhere auto-hides the launcher.
- **Native and small** — one executable, no WebView, no runtime dependencies.
- **GPU-accelerated** — frames are drawn with `wgpu` on Direct3D 12/Vulkan
  instead of a CPU rasterizer, using gamma-space (`web-colors`) blending so the
  palette matches the original design.
- **Fast start** — the window appears immediately while Start Menu indexing
  finishes in the background.
- **Proper Windows icon** — embedded in the executable and shortcuts, with
  product/version metadata shown in Explorer and Task Manager.

## Requirements

- Windows 10 or Windows 11
- A Direct3D 12 or Vulkan capable adapter for the `wgpu` renderer
- Rust 1.88 or newer (edition 2024)

## Build

```powershell
cargo build --release
```

The executable is `target\release\pirsa.exe`.

The project is a Cargo workspace. For quicker focused iterations, build or test
one layer without the others:

```powershell
cargo check -p pirsa-core
cargo check -p pirsa-platform
cargo check -p pirsa-ui
```

### Static build

Release builds statically link the MSVC C runtime via
[`.cargo/config.toml`](.cargo/config.toml) (`+crt-static`), with
`panic = "abort"`, LTO, and symbol stripping enabled. The resulting `pirsa.exe`
has no dependency on `VCRUNTIME140.dll` or the UCRT and needs no Visual C++
Redistributable. Only Windows system DLLs are imported.

For development:

```powershell
cargo run -- --show
```

`--show` starts with the window visible. Without it, Pirsa starts hidden and waits
for the configured global hotkey (Alt+Space by default).

### Testing

Tests run with [cargo-nextest](https://nexte.st/). Install it once:

```powershell
cargo install cargo-nextest --locked
```

Then run the suite from the repository root:

```powershell
cargo nextest run --workspace
cargo test --workspace --doc
```

Nextest runs each test binary in parallel and stops slow tests after a timeout;
the repository settings live in `.config/nextest.toml`. Doctests are run
separately with `cargo test --doc`, because nextest does not execute them.

`pirsa-ui` uses the `iced_tester` dev-dependency to exercise the launcher and
settings views headlessly. GUI tests must not launch the app or use screenshots.

## Install (optional)

The install script builds the release binary, copies it to
`%LOCALAPPDATA%\Programs\Pirsa`, creates a Start Menu shortcut, and can
also start Pirsa automatically at login:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -Startup
```

Remove `-Startup` if you prefer to launch Pirsa manually (this also removes a
previously created startup shortcut). Add `-NoLaunch` to install without
starting it immediately.

Re-running the script upgrades in place. If Pirsa is already running, the
script asks it to quit through its named quit event, waits for the process to
exit, and only falls back to force-stopping it if it does not respond. The build
happens before the running copy is touched, so a failed build leaves the
existing installation running.

Settings, usage history, and the file index live in `%LOCALAPPDATA%\Pirsa`
and are never touched by the installer. Run the script from a normal,
non-elevated PowerShell: an elevated install belongs to the administrator
profile, which has its own `%LOCALAPPDATA%` and therefore its own Pirsa data.
The data directory in use is written to `launcher.log` at startup.

The app lives in the notification area. Left-click the tray icon to open Pirsa,
or right-click it for **Open** and **Quit**. You can also quit from the launcher
footer or with **Ctrl+Q** while it is focused.

## Controls

| Key / action | Result |
| --- | --- |
| `Alt+Space` (default) | Open or hide the launcher; configurable in Settings |
| `Alt+C` after opening (default) | Switch to calculator mode; configurable in Settings |
| `:` (configurable) at the start | Search files and folders |
| `↑` / `↓` | Move the app or file selection |
| `Enter` | Launch the selected app, open the selected file or folder, or copy the calculator result |
| `Ctrl+1` … `Ctrl+8` | Launch the nth app row (or open the nth file result) |
| `Tab` | Open the settings window |
| `Esc` | Hide the launcher |
| `Ctrl+Q` | Quit Pirsa |
| `Ctrl+,` | Open the settings window |
| `Esc` (Settings focused) | Close the settings window |
| `F5` | Rescan the Start Menu and rebuild the file index |
| Click a row | Launch that app or open that folder |
| Click the calculator result | Copy the result |
| Drag the app-list heading | Move the window |
| Tray icon left-click | Open Pirsa |
| Tray icon right-click | Open, Settings, or quit Pirsa |

## File search

File search is a separate mode. Prefix a query with the trigger — `:` by
default — to search files and folders instead of apps:

```text
reports    apps whose name matches
:reports   files and folders whose name or path matches
```

The trigger can be changed in **Settings → File search** to `>`, `::`, or any
other short token (1–8 characters, no spaces or `=`). A plain query never
touches the file index. A bare trigger lists the most-used and most-recent
items, so pressing `:` is also a quick “open recent” view.

File rows show the name and the last two folders of the path, and are marked
**File** or **Folder** on the right. **Enter** (or a click) opens the selected
item, and both kinds contribute to the usage history used for ranking.

### What gets indexed

File search is driven by a scope you configure in **Settings → File search**:

| Setting | Meaning |
| --- | --- |
| **Trigger** | Prefix that switches a query to file search (default `:`) |
| **Scope** | Fixed drives (default) · Profile only · All drives · Selected drives |
| **Drives** | Tick the drives that participate; ticking one switches the scope to Selected |
| **Extra folders** | Additional roots, added with the Windows folder picker |
| **Excluded names or paths** | Whole names (`node_modules`), `*` globs (`temp*`), or path suffixes (`*\bin`) |
| **Search depth** | 1–12 levels below each root |
| **Include hidden files and folders** | Also index names starting with a dot |

Exclusions always win over includes and drives, nested roots are deduplicated
(`C:\` already covers `C:\Users\me\Projects`), and system locations
(`Windows`, `Program Files`, `ProgramData`, `$Recycle.Bin`,
`System Volume Information`) are never searched whatever the scope says.

### How it stays fast

The durable index is a redb database at
`%LOCALAPPDATA%\Pirsa\index.redb`. On first run, or after the scope changes
and Pirsa restarts, the walker scans the roots on a background thread in
batched transactions. The scan uses the `ignore` walker, so `.gitignore`,
hidden entries, explicit exclusions, and Windows system folders are handled
consistently.

At startup the file paths are loaded into an in-memory snapshot. Searches run
against the snapshot on a worker thread with `nucleo-matcher`; the UI never
waits for redb or the filesystem. Entries and their nucleo names are stored in
parallel vectors, item IDs are shared with the lookup map instead of copied, and
the redb page cache is capped at 32 MiB. Rebuilding the index releases the old
snapshot allocations instead of keeping the previous capacity. A filesystem
watcher reconciles events after a 500 ms debounce. It re-stats changed paths, so
Create, Modify, Remove, and the platform-specific Rename variants all converge
on the same insert/delete logic.
Events inside excluded and system folders are dropped, so AppData and Program
Files writes do not keep the indexer busy. Renames are reconciled as
remove + create, so a renamed item starts again at zero frecency; this avoids
fragile pairing of platform-specific rename events.

The index is a snapshot plus live watcher updates; a full reconciliation happens
after a scope change or when you press **Rebuild**. Scope edits are saved
immediately but the running index keeps its old roots until Pirsa restarts; the
settings window shows that reminder, and **Rebuild** uses the scope the running
index loaded.

### Frecency ranking

Frecency combines how often and how recently an item was launched:

```text
raw   = ln(1 + launch_count) * 0.5 ^ (age / half_life)
norm  = clamp(raw / 5.0, 0, 1)
boost = norm * freq_boost * 10_000 ranking points
```

The boost is additive and sits inside a match tier. Tiers are a million points
apart and the maximum boost is 5,000 points, so an exact match always beats a
weaker match even if the weaker one is launched constantly. Apps and files use
the same usage table and the same formula.

For an empty file query, items are ordered by raw frecency first and then by
modification time, so the list is useful even before anything has been launched.
The empty-query list is capped by `empty-query-top-n`.

The tunables live in `%LOCALAPPDATA%\Pirsa\search.txt`:

| Key | Default | Meaning |
| --- | --- | --- |
| `frecency-half-life-days` | `30` | Time for the recency factor to halve |
| `frecency-boost` | `0.5` | Maximum additive boost; 0.5 means up to 5,000 points |
| `empty-query-top-n` | `20` | Number of items shown for an empty file query |

The saturation constant is fixed at `5.0` (about 150 launches “today”). These
are ranking-only settings: changing them does not rebuild the index.

### Usage migration

Older versions stored app history in `%LOCALAPPDATA%\Pirsa\usage.txt`. On the
first start after upgrading, Pirsa imports those rows into redb (as
`app:<search key>`), then removes the old file. The previous Turso
`index.db` is no longer read; you can delete it to reclaim its disk space. The
new index is `index.redb`.

### Command-line maintenance

The maintenance commands live in the main `pirsa.exe`; there is no separate
CLI executable. When a command is present, Pirsa attaches to the invoking
terminal instead of starting the launcher:

```text
pirsa.exe --reindex             rebuild the file index (close Pirsa first)
pirsa.exe --top-usage [N]       show the N highest-frecency items
pirsa.exe --reset-usage [--yes] clear launch history, keep the index
pirsa.exe --add-root <PATH>     add an extra root; restart Pirsa to apply
pirsa.exe --remove-root <PATH>  remove an extra root; restart Pirsa to apply
pirsa.exe --list-roots          show the effective roots
```

The release binary uses the Windows GUI subsystem. From PowerShell, wrap a
command with `Start-Process -NoNewWindow -Wait` when the shell must wait for it
and keep the output in the current terminal:

```powershell
Start-Process .\pirsa.exe -ArgumentList '--top-usage' -NoNewWindow -Wait
```

The same maintenance actions are available in **Settings → Maintenance** and
**Settings → File search**. redb holds a write lock, so `--reindex`,
`--top-usage`, and `--reset-usage` need Pirsa to be closed. Root edits go
through `search.txt` and take effect on the next start. `--reset-usage` asks
for confirmation in a terminal; pass `--yes` in scripts.

### On-disk data

`%LOCALAPPDATA%\Pirsa\index.redb` contains three redb tables:

- `entries` — key `file:<normalized path>`, value bincode `EntryMeta`
  (display path, name, is_dir, mtime, size, indexed_at)
- `usage` — key `app:<search key>` or `file:<normalized path>`, value bincode
  `UsageStats` (launch count, first seen, last used)
- `meta` — schema version, scope fingerprint, completion flag, roots, and
  last full scan

Paths are keyed in lower case with backslash separators so Windows
case-insensitive paths cannot create duplicate entries. The display spelling is
stored in the value. A directory removal deletes its descendants by key prefix.

To clear the whole index, close Pirsa and delete `index.redb`; the next start
rebuilds it. To clear only launch history, use **Settings → Maintenance →
Reset history** or `pirsa.exe --reset-usage`.
redb reuses free pages after deletes but does not necessarily shrink the file;
delete the index for a compact rebuild.

## Calculator mode

The calculator is a separate mode, so app names are never evaluated as
expressions. Open Pirsa with its global hotkey (Alt+Space by default), then
hold **Alt** and press **C**. The launcher switches to a dedicated Numbat
calculator. Press **Enter** to copy the result; **Esc** hides the
launcher; the same chord returns to app search.

The calculator uses **Numbat 1.24** with its native syntax, behavior, and
prelude. Examples:

```text
2 + 2
sqrt(16)
1 inch to cm
1 m + 2 ft
100 km/h to mph
1 GiB to MB
5 kg to lb
50% * 80
1 lightyear
```

Numbat keeps state while the launcher is running, so definitions work:

```text
let x = 5
x + 1
```

Numbat semantics are preserved rather than translated to the old parser:

- `log(100)` is the natural logarithm (4.60517); use `log10(100)` for base 10.
- `1"` and `1'` are not Numbat aliases; use `1 in` and `1 ft`.
- `4K` means 4 kelvin, and other Numbat unit spellings behave natively.
- Exchange-rate fetching and Plotly plotting are disabled. Currency
  conversions and plots are therefore unavailable; there is no network
  dependency.
- Errors and non-finite results are shown as Numbat reports them.

The first calculator entry loads Numbat's prelude (about 100 ms in release).
The engine is created lazily only when calculator mode is first used; normal
app and file search never pay that cost.

The calculator key can be changed in **Settings → Behavior → Calculator key**.
Choices include `Alt+C (after opening)` (default), `Ctrl+Alt+C`,
`Alt+K (after opening)`, `Ctrl+Alt+K`, and **Disabled**. Changes apply
immediately and are stored as `calc-hotkey` in `settings.txt`.

## Settings

Open the settings window with **Ctrl+,**, the **Settings** button in the footer,
or the tray menu. The window is borderless like the launcher: drag it by its
header and close it with the **×** beside the title or the **Close** button. It
has two columns — the categories **Appearance**, **Behavior**,
**File search**, **Maintenance**, and **Preview** on the left, and the settings
of the selected category on the right — and you can change:

- **UI font** — the supported families installed on this machine: Segoe UI,
  Segoe UI Variable, Arial, Calibri, Cambria, Cascadia Code, Cascadia Mono,
  Consolas, Georgia, Microsoft YaHei, Tahoma, Trebuchet MS, or Verdana. Missing
  families are hidden, and a saved choice that is no longer installed falls back
  to an available font.
- **Local fonts** — font files in `~/.local/share/fonts` (on Windows,
  `%USERPROFILE%\.local\share\fonts`) are discovered for all three font pickers.
  Files are read lazily: startup loads only the custom families already
  configured, and selecting another family loads it on demand. Restart Pirsa
  after adding or removing files there.
- **App name font** — a separate font for application names in the result list.
- **Category font** — a separate font for the category/detail text beside app
  names.
- **Theme** — Light, Dark (Pirsa's original dark palette), Nord, Dracula, Gruvbox
  Dark/Light, Catppuccin Mocha/Latte, Tokyo Night/Light, or Solarized Light.
- **Global hotkey** — Alt+Space (default), Ctrl+Space, Ctrl+Alt+Space,
  Alt+Shift+Space, Ctrl+Shift+Space, Alt+`, Ctrl+`, Alt+Q, Ctrl+Alt+Q, or
  Ctrl+Alt+P. The new hotkey is registered immediately. If Windows rejects it
  because another app already owns it, the previous hotkey stays active.
- **Calculator key** — the local chord that enters calculator mode after the
  launcher is open: Alt+C (default), Ctrl+Alt+C, Alt+K, Ctrl+Alt+K, or
  Disabled. Local only; no extra system-wide registration.
- **File search** — trigger, scope, drives, extra folders, exclusions, depth,
  and hidden-entry handling, plus the redb index state and a **Rebuild**
  button. These persist in `%LOCALAPPDATA%\Pirsa\search.txt`. The frecency
  tunables are in the same file and documented below.
- **Maintenance** — index status and rebuild, the ten most-used apps and files,
  a **Refresh** action, and **Reset history** for launch history. Resetting
  asks for confirmation and clears both app and file frecency.

There is deliberately **no “follow system”** theme option. Changes apply to both
windows immediately and are saved to
`%LOCALAPPDATA%\Pirsa\settings.txt`.

## How indexing works

At startup Pirsa scans:

1. `%APPDATA%\Microsoft\Windows\Start Menu\Programs`
2. `%ProgramData%\Microsoft\Windows\Start Menu\Programs`

Shortcuts are de-duplicated by display name. Support entries that are not
applications — uninstallers, readmes, help files, release notes, licence files,
and website shortcuts — are filtered out by whole-word match, so "Helper" and
"Removeable Drive" survive. Apps are launched through their Start Menu shortcut.

On a typical development machine this indexes 140+ apps in well under a second.
The scan runs on a dedicated worker thread, so the window appears while it
finishes; **F5** refreshes it (a refresh requested mid-scan is queued, not
dropped). Extracted icons are cached under `%LOCALAPPDATA%\Pirsa\icons`, so the
shell is only asked about new or updated apps.

## Why Alt+Space by default?

Windows reserves **Win+Space** for switching keyboard layouts. `RegisterHotKey`
rejects it with error 1409, and intercepting it with a low-level keyboard hook
fights the shell (Start menu, language switcher, and stuck Win-key state are all
easy to trigger). Pirsa therefore defaults to the reliable, standard
**Alt+Space** global hotkey. Other Alt/Ctrl combinations are available in
Settings.

While Pirsa is using Alt+Space, it is reserved for the launcher instead of the
active window's system menu.

## Project layout

```text
crates/
  core/                platform-independent logic (no iced or Windows deps)
    src/
      lib.rs           public models and module re-exports
      model.rs         AppEntry, FileEntry, LaunchTarget, ScanResult, Icon, HotkeyStatus
      folders.rs       file-search trigger parsing and path labels
      results.rs       result row model
      search_scope.rs  drives/includes/excludes/depth/frecency, `search.txt`
      search.rs        nucleo app search with frecency
      frecency.rs      usage stats, decay, normalization, boost
      settings.rs      font/theme/hotkey choices and persistent settings
      util.rs          normalization, SearchText, noise filter, logging
  calc/                Numbat-backed calculator, isolated for compile speed
    src/lib.rs         Calculator, CalcResult, CalcKind, native Numbat output
  index/               redb + nucleo file index (background scan and live search)
    src/
      schema.rs        redb tables, EntryMeta/UsageStats, migrations
      search.rs        in-memory nucleo snapshot, tiers, empty-query list
      walker.rs        ignore-based scan, system/exclusion filters
      watcher.rs       notify setup and event filtering
      service.rs       writer thread, debounce, usage, async handle
  platform/            Windows-specific integration (no iced)
    src/
      lib.rs           startup, shared request flags, platform re-exports
      com.rs           RAII STA COM apartment guard
      drives.rs        drive enumeration (letters, kinds, labels, free space)
      folder_picker.rs native folder picker for the file-search scope
      hotkey.rs        global hotkey via RegisterHotKey, changeable at runtime
      local_fonts.rs   discovers custom fonts; loads only selected families
      instance.rs      named mutex + named show/quit events
      shell.rs         dedicated shell workers for scans and icons
      tray.rs          notification-area icon and menu
      apps.rs          Start Menu scanning, ShellExecute
      folders.rs       ShellExecute open for files and folders
      icons.rs         real app icon extraction via IShellItemImageFactory
      window.rs        show/hide, focus, monitor enumeration
      window_memory.rs per-monitor placement memory (`window.txt`)
  ui/                  iced view layer (no direct Windows or FFI code)
    src/lib.rs         launcher/settings views, theme colors, widget styles
src/
  main.rs              iced daemon bootstrap and maintenance entry point
  app.rs               launcher state, settings window, query modes, view state
  cli.rs               --reindex, usage, and root maintenance commands
.config/nextest.toml        nextest timeout and failure-reporting policy
.github/workflows/ci.yml     fmt, clippy, nextest, and doctests
assets/
  andrsrxn--app-window.svg  source window glyph
  material-symbols--folder.rgba  folder result icon (24x24 RGBA)
  pirsa-icon.svg            transparent Teal Light app icon
  icon.png / icon.ico      generated icon assets
  icon-64.rgba              raw pixels used for the runtime window icon
scripts/install.ps1    release build/install/startup helper
scripts/make-icon.ps1  regenerate icon assets from the source SVG
build.rs               embeds the icon and version metadata into the exe
```

The workspace is split so focused changes stay quick: editing `pirsa-core`
does not rebuild iced or Windows FFI code, `pirsa-platform` changes leave the
UI crate alone, and `pirsa-ui` changes leave the platform crate alone.

Regenerate the icon after editing the source SVG (requires ImageMagick 7):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\make-icon.ps1
```

Logs are written to `%LOCALAPPDATA%\Pirsa\launcher.log`.

## Changelog

Release history is documented in [CHANGELOG.md](CHANGELOG.md).

## Limitations

- Up to eight app or file results are shown; refine the query to narrow
  further.
- Calculator mode loads Numbat's prelude on first use (~100 ms) and does not
  fetch exchange rates or draw plots.
- Single-user installation; no MSI installer or auto-updater.

## License

Distributed under the [MIT License](LICENSE).
