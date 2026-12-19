# Pirsa

<img src="assets/icon.png" alt="Pirsa icon" width="72" align="right" />

Pirsa is a fast, keyboard-first launcher for Windows. Press **Alt+Space**, type
a few letters, and press **Enter**. It opens apps, finds files and folders, and
includes a unit-aware calculator.

Repository: [github.com/gunungpw/pirsa](https://github.com/gunungpw/pirsa)


## What you can do

- **Open apps instantly** — search Start Menu and packaged apps without
  touching the mouse.
- **Find files and folders** — press **Alt+L**, then type part of a name or
  path.
- **Do quick calculations** — including units such as inches, kilometres,
  gigabytes, and temperatures.
- **Let frequent items rise** — apps and files you use often move toward the top.
- **Work from anywhere** — a global hotkey opens Pirsa over whatever you are
  doing.
- **Keep it out of the way** — no taskbar button while hidden; use the tray icon
  when you need it.
- **Make it yours** — choose fonts, themes, keybindings, and the
  calculator shortcut.
- **Stay local** — no account, no telemetry, and no network connection.

## Install

Pirsa runs on Windows 10 and Windows 11.

To install from the repository:

1. Install Rust from [rustup.rs](https://rustup.rs) if it is not already
   installed.
2. Open PowerShell in the project folder.
3. Run:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -Startup
```

The script builds Pirsa, installs it under your user profile, creates a Start
Menu shortcut, and starts it automatically when you sign in. Remove `-Startup`
if you prefer to start Pirsa yourself. Add `-NoLaunch` to install without
starting it immediately. Add `-Dev` to install a dev (debug) build for
testing instead of the release build.

Re-running the script upgrades the existing installation in place. If Pirsa is
already running, the installer asks it to close first.

## First steps

1. Press **Alt+Space** anywhere.
2. Type the name of an app.
3. Press **Enter** to launch it.

You can also click the Pirsa tray icon to open it. The global hotkey can be
changed in Settings.

## Finding apps

Start typing. Pirsa matches app names by prefix, word start, acronym, or letters
in order. For example, `vsc` can find Visual Studio Code.

Pirsa scans both Start Menu folders and the Windows `shell:AppsFolder`, so
packaged apps such as Calculator, Settings, Terminal, and Store apps appear
even when they have no Start Menu shortcut. Apps you launch often appear first
when two results are close. Uninstallers, readmes, licence files, and website
shortcuts are left out of the app list.

## Finding files and folders

Press **Alt+L** to switch to file search, then type part of a file or folder
name:

```text
reports
budget 2026
```

Pressing **Alt+L** again while in file search does nothing — hide Pirsa
(**Esc**) and reopen it to return to app search.

File search uses the scope in **Settings → File search**. Only folders you add
explicitly are indexed; on first run your user profile is added for you. You
can exclude names such as `node_modules`, toggle a built-in list of dot/tool
artifacts (and add your own names to it), and set how deep Pirsa should look.
Windows system folders and recycle bins are always skipped.

The index builds in the background. Press **F5** to refresh it.

## Clipboard history

Press **Alt+J** anywhere to open your clipboard history. Text you copy while
Pirsa is running is remembered (the newest 50 entries); type to filter, press
**Enter** or click an entry to copy it again, and press **Delete** to remove
the selected entry. History is stored in
`%LOCALAPPDATA%\Pirsa\clipboard-history.toml`, so it survives restarts.

## Calculator

Press **Alt+K** anywhere to open Pirsa directly in calculator mode, or open
Pirsa first and press **Alt+K** to switch modes. Type an expression and press
**Enter** to copy the result. The live result is shown in a split card with the
expression on the left and the result on the right; before you type, both halves
show a `...` placeholder. The expression is shown as typed, and the result
uses fend's normalized unit names (`2 inch` becomes `2 inches`). Copied
calculations appear in a history list below it,
newest first, with the formatted expression on the left and its result on the
right. Click a history row to copy that result again. The newest 50 completed
calculations persist across restarts in
`%LOCALAPPDATA%\Pirsa\calculator-history.toml`; clear them from
**Settings → Maintenance**.

```text
2 + 2
sqrt(16)
1 inch to cm
1 m + 2 ft
100 km/h to mph
1 GiB to MB
1 kg to lb
```

You can define values while Pirsa is running:

```text
x = 5
x + 1
```

The calculator uses fend's native syntax. `log(100)` is base 10; `ln(100)` is
the natural logarithm. `in` is the conversion keyword, so write `2 inch` rather
than `2 in`. Currency conversion is not configured, so the calculator never
uses the network.

The calculator shortcut is recorded in **Settings → Keybindings →
Calculator**. Click the command, press a combination, and it is stored under
`[bindings]` in `settings.toml`. It is registered system-wide, so Escape
cancels recording and a new combination replaces the old one.

## Keyboard shortcuts

| Key / action | What it does |
| --- | --- |
| `Alt+Space` (default) | Open or hide Pirsa; keybindable |
| `Alt+K` (default) | Open Pirsa in calculator mode, or switch to it when open; keybindable |
| `Alt+L` (default) | Open Pirsa in file/folder search mode (does not toggle back); keybindable |
| `Alt+J` (default) | Open or switch to clipboard history; keybindable |
| `Ctrl+W` / `Ctrl+E` (default) | In Files mode, cycle the type filter forward/backward; keybindable as Next/Previous file filter |
| `↑` / `↓` | Move the selection |
| `PageUp` / `PageDown` | Move the selection by one viewport of rows |
| `Home` / `End` | Jump the selection to the first / last row |
| `Enter` | Open the selected app, file, or folder; copy a calculator result or clipboard entry |
| `Delete` in clipboard mode | Remove the selected clipboard entry |
| `Ctrl+1` … `Ctrl+9` | Open result 1–9 directly |
| `Ctrl+0`, `Ctrl+-`, `Ctrl+=` | Open result 10, 11, or 12 |
| `Alt+,` (default) | Open Settings; keybindable |
| `Esc` | Hide Pirsa or close Settings |
| `Ctrl+Q` (default) | Quit Pirsa; keybindable |
| `F5` (default) | Refresh the Start Menu and rebuild the file index; keybindable |
| Click a result | Open it |
| Click the calculator result | Copy it |
| Click a calculator history row | Copy that past result |
| Tray icon left-click | Open Pirsa |
| Tray icon right-click | Open, Settings, or Quit |

## Settings

Open Settings with **Alt+,**, the **Settings** button, or the tray menu.
The Settings window opens immediately over the launcher, which stays visible.
Changes apply immediately.

- **Appearance** — fonts, custom local fonts, themes picked from a
  clickable palette preview card per theme in a three-column scrollable
  grid, and a corner radius preset (Square, S, M, or L) for cards and
  controls. The window corners themselves always follow Windows.
- **Keybindings** — record a key combination for Toggle launcher, Calculator,
  File search, Clipboard, Next/Previous file filter, Settings, Quit, and
  Refresh index. Toggle launcher, Calculator, File search, and Clipboard work
  globally; the rest apply while Pirsa is open. Escape cancels, Backspace
  clears local bindings, and Reset restores an action's default combination.
- **File search** — search folders, excluded names, dot/tool artifact
  list, search depth, and index rebuild.
- **Maintenance** — index status, the most-used apps and files, resetting
  launch history, and clearing calculator history.

Themes include Light, Dark, Nord, Dracula, Gruvbox, Catppuccin, Tokyo Night,
Solarized, One Dark Pro, Night Owl, Material Theme, Ayu, Cobalt2, GitHub,
SynthWave '84, Shades of Purple, Winter Is Coming, Horizon, Everforest,
Rosé Pine, Kanagawa, Monokai, and the built-in VS Code themes (Dark Modern,
Light Modern, Abyss, Tomorrow Night Blue, and Quiet Light). The selected
theme is saved automatically and applies to both the launcher and the
settings window. There is intentionally no “follow system” theme.

## Tray and quitting

Pirsa hides instead of closing when you press **Esc** or click elsewhere.
Left-click the tray icon to open it again. Right-click for **Open**,
**Settings**, and **Quit**. You can also quit from the launcher footer or with
**Ctrl+Q**.

## Your data

Pirsa keeps its settings, launch history, file index, clipboard history, and
calculator history in your own user profile under `%LOCALAPPDATA%\Pirsa`. All
user-editable settings live in one `settings.toml`. Nothing is uploaded. The
installer does not touch this folder, so upgrading keeps your settings and
history.

## Why Alt+Space?

Windows reserves **Win+Space** for switching keyboard layouts, so Pirsa uses
**Alt+Space** by default. You can choose another combination in Settings. While
Pirsa is using Alt+Space, it opens the launcher instead of the active window's
system menu.

## Limitations

- Result lists scroll through every match; long lists render only the rows near
  the viewport. Refine the query to narrow the list.
- Calculator mode does not fetch exchange rates or draw plots.
- Installation is per user; there is no MSI installer or auto-updater.

## For developers

Build instructions, testing, storage format, indexing internals, and design
decisions are in the [architecture specification](spec/README.md).

Quick start:

```powershell
cargo build --release
cargo nextest run --workspace
```

## Changelog

Release history is documented in [CHANGELOG.md](CHANGELOG.md).

## License

Distributed under the [MIT License](LICENSE).
