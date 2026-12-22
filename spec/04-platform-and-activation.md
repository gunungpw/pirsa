# RFC 0004: Platform and Activation

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/platform` (`pirsa-platform`) — the only crate
permitted to call Win32 directly; the shell must go through it for
native operations (RFC 0005 §2), with one narrow exception noted in
§3.4. Activation transport (tray, shortcuts, single instance) lives in
the shell on Rune native APIs (§4).

## 1. Responsibilities

- **Platform:** everything Windows-specific the state machine needs but
  must not do itself — app discovery/launch, window show/hide/focus,
  fonts, folder picker, file open/reveal, clipboard sequence numbers,
  console attachment for CLI commands.
- **Activation transport** (in the shell, §4): process-singleton
  concerns — global shortcuts, tray icon, and single-instance gating
  via Rune native APIs (RFC 0005 §6). The former `pirsa-activation`
  crate implementing these on raw Win32 was removed.

## 2. Startup wiring

Current shell startup lives in `crates/rune/src/main.rs` (RFC 0005 §2):
CLI maintenance runs first, then the single-instance gate
(`rune::single_instance`), then `Launcher::boot_with_scope` starts the
scan/index workers the state machine needs. The launcher starts hidden
unless `--show` forces start-visible.

The former `pirsa_platform::init(..)` /
`pirsa_activation::start(..)` startup path (single-instance claim, tray
+ hotkey thread, eager scan-worker spawn) was removed with the
activation crate; the scan worker now starts lazily on first `scan()`
(§3.2).

## 3. `pirsa-platform` components

### 3.1 App discovery and launch (`crates/platform/src/apps.rs`)

- `scan()` (`apps.rs`, via the worker in §3.2) collects:
  1. Shortcuts under `%APPDATA%\Microsoft\Windows\Start Menu\Programs`
     and `%ProgramData%\...\Start Menu\Programs` (`shortcut_roots`, `:101`),
     walked recursively by `collect_shortcuts` (`:129`). Filesystem
     entries become `LaunchTarget::Shortcut`/`Executable`.
  2. Packaged/shell apps from the virtual `shell:AppsFolder` via
     `IShellItem`/`IEnumShellItems` (`:215-271`), as
     `LaunchTarget::Shell(id)`. Web links and `.url` files are skipped
     (`apps_folder_target` scheme check: a single letter is a drive,
     not a protocol — `apps.rs:304,318`).
- Entries are deduplicated by display name; support-material names
  (uninstallers, readmes, help, websites…) are filtered by whole-word
  matching against compile-time noise phrases
  (`pirsa_config::util::is_noise_name`). Per-entry failures accumulate
  into `ScanResult::warning` (`core/src/model.rs:231`) instead of
  failing the scan. Each `AppEntry` precomputes its search key and
  lowercase name (RFC 0002 §2.4).
- `launch(app)` (`apps.rs:67-99`): `ShellExecuteW` with verb `open`,
  parameters **null** — there is no argument-injection surface; the
  target string comes only from scan results. Return code ≤ 32 maps to
  `PlatformError::Shell { operation, code, message }`
  (`crates/platform/src/error.rs:11-32`). Callers must run this
  off the UI thread (it pumps a nested message loop; the state machine
  does so via `spawn_blocking`, RFC 0001 §4.2).

### 3.2 Shell scan worker (`crates/platform/src/shell.rs`)

One long-lived thread (`pirsa-scan`, started lazily via `OnceLock`
channel, `:30-43`) executing scans serially from a std `mpsc` queue of
oneshot reply senders. `scan()` (`:15-28`) is async: send a reply
channel, await the result; a dead worker yields `failed_scan`.
`run_scans` wraps `apps::scan` in `catch_unwind` — a shell/COM panic
returns an empty index with a warning so the UI leaves its indexing
state instead of hanging. Thread-safety relies on the STA COM guard
(`crates/platform/src/com.rs`: `CoInitializeEx(APARTMENTTHREADED)` RAII,
nested-init tolerant) on shell-touching threads.

### 3.3 Windows, focus, placement (`crates/platform/src/window.rs`)

- Every public entry point takes a raw `isize` hwnd and immediately
  validates it through the private `ValidatedHwnd::new` (null +
  `IsWindow` check, `window.rs:42-60`) — the single validation site;
  callers (the shell) pass `0` in tests, where show/hide count as
  succeeded (no native window exists to fail).
- `show(hwnd) -> bool` (`:103`): records the current foreground window
  in `PREVIOUS_FOREGROUND` (only if it isn't Pirsa), places the window
  centered on the foreground monitor's work area (`place` →
  `foreground_area`, `:273-275`, pure math in `window_placement.rs`:
  `WorkArea`, `centered`, `clamp_inside` — the only tested part),
  raises it briefly topmost, shows, then activates. Returns the real
  `IsWindowVisible` result; callers mirror it into state.
- `activate` (`:160-191`): `SetForegroundWindow`, escalating through
  `force_foreground` (`AttachThreadInput` pairing, `:407-430`) →
  `SwitchToThisWindow` → synthetic Alt keypress (`alt_focus`). Windows
  foreground rules make this ladder necessary; each step is logged.
- `hide(hwnd) -> bool` (`:194-240`): hides via `SetWindowPos`
  (`SWP_HIDEWINDOW`) — more reliable than `ShowWindow` while the shell
  processes window state — and returns focus to the recorded previous
  window **only if Pirsa still owned the foreground** (the usual
  auto-hide-on-click-elsewhere path must not steal focus back).
- `resize_content_centered(hwnd, (w,h), scale)` (`:291`): native resize
  keeping the window centered (used by the former GPUI deferred-resize
  path; the Rune shell resizes via its own center anchor, RFC 0005 §2);
  dimensions clamp to the monitor work area.
- `hide_from_taskbar` (`:61`), `is_visible`, `is_foreground`,
  `show_fatal_error` (the release panic dialog, RFC 0005 §2).
- **Placement is computed, not remembered**: there is no persisted
  window position in current code (see §7).

### 3.4 Fonts, folders, misc

- `local_fonts()` (`crates/platform/src/local_fonts.rs:110`): process-
  wide `fontdb` discovery returning a `LocalFonts` that keeps only
  family names + file paths; `files_for_family`/`files_for` (`:42,59`)
  read bytes on demand. Callers **must** run reads off the UI thread
  (the Rune shell does, via off-thread loading + `Tx::add_font`,
  RFC 0005 §7). The shell obtains the raw native window handle via
  Rune's `raw_window_handle` re-export (`hwnd_of` in
  `crates/rune/src/main.rs`) — the one sanctioned shell-side Win32
  touchpoint, called only to obtain the handle for platform APIs.
- `open_path` / `reveal_path` (`crates/platform/src/folders.rs:13,50`):
  `ShellExecuteW` open, and Explorer reveal via `/select,` with
  argument quoting for spaces/commas (`reveal_argument`, tested `:68`).
- `pick_folder` (`folder_picker.rs`, re-exported `pick_async`): native
  `IFileOpenDialog` on a spawned STA thread; result returns through a
  channel the caller awaits off the UI thread.
- `clipboard::sequence()` (`clipboard.rs:26`): `GetClipboardSequenceNumber`
  and `clipboard::excluded_from_monitoring()` (`clipboard.rs:47`): checks
  `IsClipboardFormatAvailable` for the registered
  `ExcludeClipboardContentFromMonitorProcessing` format id (capture
  protocol in RFC 0007 §3.1).
- `attach_console()` (`console.rs`): lets the GUI-subsystem binary run
  maintenance commands against the invoking terminal.

## 4. Activation transport (moved to the shell)

The former `pirsa-activation` crate (Win32 `RegisterHotKey` thread, tray
window, named-event single instance, and the request-flag queue) was
removed once the Rune shell superseded it. Live transport now lives in
`crates/rune/src/activation.rs` on Rune native APIs (RFC 0005 §6):
- **Tray:** `rune::Tray` — left click shows; menu Open Pirsa /
  Settings… / Quit Pirsa; tooltip tracks the toggle chord.
- **Global shortcuts:** `AppHandle::register_shortcut` for the toggle,
  calculator, files, clipboard, and Unicode chords; settings-driven
  rebinds go through `Effect::RegisterHotkey` with unregister/
  register rollback to the previous chord on conflict.
- **Single instance:** `rune::single_instance` (a second launch brings
  the running instance forward instead of exiting).
- **Clipboard watcher:** a thread polls `clipboard::sequence()` (§3.4)
  off the UI thread and wakes capture handling while hidden
  (RFC 0007 §3.1).

The state machine no longer references any activation crate: global
requests arrive as `AppAction`s dispatched by the shell, and
`Message::HotkeyChangeFinished` is produced by the shell executor's
`RegisterHotkey` arm. The installer's legacy `Local\Pirsa.Quit.v1`
quit event is no longer listened to by any shell (install falls back
to stopping the process).

## 5. Control/data flow (activation → UI)

hotkey/tray/second-instance → Rune shortcut/tray/single-instance
callbacks → `AppAction` dispatch into `Launcher` (RFC 0005 §3, §6).
Clipboard changes: watcher thread notices the sequence change →
capture handling reads the text itself (RFC 0007 §3.1).

## 6. Invariants and edge cases

- The clipboard watcher is the only long-lived polling thread the
  shell adds; it carries no payload, only sequence numbers.
- HWNDs cross into platform only as raw `isize` and are re-validated at
  every entry (`ValidatedHwnd`); a stale handle is a `false` return,
  never UB.
- COM must be initialized (STA) on threads calling shell APIs; the
  scan worker and folder picker do this via `com.rs`.

## 7. Known limitations / undocumented / contradictory

- **No icon extraction**: there is no icon-extraction worker and no
  `%LOCALAPPDATA%\Pirsa\icons` cache (the only icon rendering is the
  shell's `icons.rs` rasterizing bundled Material SVGs via Rune's
  `ImageCache`; the platform worker in `shell.rs` is scan-only).
  App rows are text-only by design.
- **Window placement is computed, not persisted**: center on the
  foreground monitor at show/resize time (§3.3, RFC 0006 §6). There
  is no `[window]` settings section.
- **No drive enumeration exists**; search roots come solely from
  configured scope (RFC 0006 §3). `IndexPhase`/`IndexStatus` live in
  `crates/config/src/index_status.rs`.
- Tray left-click *shows* (does not toggle-hide); hiding is via Esc,
  hotkey toggle, or window deactivation (RFC 0005 §4).
