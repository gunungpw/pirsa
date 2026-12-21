# RFC 0004: Platform and Activation

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/platform` (`pirsa-platform`) and `crates/activation`
(`pirsa-activation`). These are the only crates permitted to call Win32
directly; shells must go through them for native operations
(RFC 0005 §2), with one narrow exception noted in §3.4.

## 1. Responsibilities

- **Platform:** everything Windows-specific the state machine needs but
  must not do itself — app discovery/launch, window show/hide/focus,
  fonts, folder picker, file open/reveal, clipboard sequence numbers,
  console attachment for CLI commands.
- **Activation:** process-singleton concerns — global hotkeys, tray icon,
  single-instance mutex/events, and the process-wide request queue.
  (The Rune shell owns live transport — tray/shortcuts/single-instance
  via Rune APIs, RFC 0005 §6; this crate remains for the state
  machine's request/hotkey-status surface.)

## 2. Startup wiring

Current shell startup lives in `crates/rune/src/main.rs` (RFC 0005 §2):
CLI maintenance runs first, then the single-instance gate
(`rune::single_instance`), then `Launcher::boot_with_scope` starts the
scan/index workers the state machine needs. The launcher starts hidden
unless `--show` forces start-visible.

`pirsa_platform::init(toggle, calculator, files, clipboard)`
(`crates/platform/src/lib.rs:53-63`) — which called
`pirsa_activation::start(..)` (§4.1, claims the single instance, starts
tray + hotkey thread) and eagerly spawned the Start Menu scan worker
(§3.2) — is retained library surface from the former GPUI shell and is
no longer called by any shell; whether it (and activation's transport)
can be retired is tracked in RFC 0005 §6.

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

## 4. `pirsa-activation` components

### 4.1 Process start (`crates/activation/src/lib.rs:26-54`)

`start(toggle, calculator, files, clipboard) -> HotkeyStatus`:

1. `instance::claim()` — if another instance owns the mutex, signal it
   (`signal_existing`) and `process::exit(0)`. **This library function
   exits the process**; call it exactly once at startup.
2. `tray::start()` — hidden message window + tray icon (§4.4).
3. Named show/quit events created and watched on threads → request flags.
4. `hotkey::start(GlobalBindings)` — spawns the hotkey thread, waits up
   to `CHANGE_TIMEOUT` (1.5 s) for readiness, returns its status.
5. Tray tooltip set to the toggle chord label.

`set_hotkey(action, chord)` (`lib.rs:57-68`) is the async runtime-change
path (§4.3); `status()`/`hotkey_status()` exposes the last known status
for boot (`HotkeyStatus::{Ready, Unavailable, Pending}` in
`pirsa_core::model`, atomic-backed).

### 4.2 Single instance (`crates/activation/src/instance.rs`)

- Mutex `Local\Pirsa.SingleInstance.v1` (`:25`): `claim()` clears last
  error first so `ERROR_ALREADY_EXISTS` can only come from its own call.
  The handle is **intentionally never closed** (documented at `:30-31`)
  — Windows releases it at process exit. Creation failure fails closed
  (returns `false` → caller signals + exits) rather than risking a
  second concurrent instance.
- Events `Local\Pirsa.Show.v1` / `Local\Pirsa.Quit.v1` are the installer
  and second-instance signalling channel (`create_events` `:49`,
  `signal_event` `:108` with balanced open/set/close). `watch` (`:62`)
  blocks a thread on `WaitForSingleObject(INFINITE)` per event and
  invokes a plain `fn()` callback (the request-flag setters). Any
  process in the session can signal these `Local\` events; that is the
  accepted trust boundary for a per-user tray app.

### 4.3 Hotkey thread and chord changes (`crates/activation/src/hotkey.rs`)

- One dedicated thread (`pirsa-hotkeys`, `hotkey_thread` `:160`) owns
  all `RegisterHotKey`/`UnregisterHotKey` calls (`MOD_NOREPEAT`) for the
  four global chords in `GlobalBindings` (toggle, calculator, files,
  clipboard — `hotkey.rs:66-71`). The thread primes its message queue
  (`PeekMessageW`, `:162-166`) so `PostThreadMessageW` can reach it.
  **Rule: registration changes never happen on the calling thread.**
- Runtime changes (`set()`, `:100-141`): queued FIFO in `PENDING`
  (`VecDeque<(action, chord, oneshot)>`, `:61-62`), then a thread
  message wakes the hotkey thread, which unregisters/re-registers
  through the `HotkeyRegistrar` trait seam (`:329`, production
  `WinHotkeyRegistrar` `:334`, fake in tests `:429`) and replies.
  Rollback on registration failure restores the previous chord.
  The async caller bounds the wait (`CHANGE_TIMEOUT`); on timeout or
  post failure it **cancels the queued request** (`cancel_pending`,
  `:146-153`) — leaving it queued would execute a change the caller
  already rolled back. A request the thread already popped still runs;
  its reply goes nowhere (documented at `:143-145`).
- Chord parsing: `virtual_key` mapping (`:380+`, incl. pageup/pagedown
  0x21/0x22) is shared with `KeyChord` canonicalization in
  `pirsa-config` (RFC 0006 §3). Keystroke *recording* for bindings
  happens in the shell's settings window; only registration lives here.
- Unavailable hotkey (registration refused, e.g. chord taken) is a
  status, not an error path: startup visibility is decided in `main`
  (RFC 0005 §2).

### 4.4 Tray (`crates/activation/src/tray.rs`)

- `start()` (`:77`) creates a hidden window on its own thread
  (`run`, class registration `:113`, icon add `:281` via
  `Shell_NotifyIconW(NIM_ADD)` with `NIF_ICON|NIF_MESSAGE|NIF_TIP`),
  and registers it as a clipboard-format listener
  (`AddClipboardFormatListener`, `:148`).
- `window_proc` (`:180-215`): `TaskbarCreated` broadcast → re-add icon
  (Explorer restart); callback message: left-click/double-click →
  `request_show()`, right-click → popup menu (`show_menu`, `:219`:
  Open Pirsa / Settings… / Quit Pirsa, destroyed on every path,
  `WM_NULL` post trick to dismiss); `WM_CLIPBOARDUPDATE` →
  `request_clipboard_changed()` (§7/RFC 0007); `WM_DESTROY` →
  `PostQuitMessage`.
- `set_tooltip` (`:46`) updates the tip on toggle-chord changes.

### 4.5 Request queue (`crates/activation/src/requests.rs`)

Process-wide flags (`Requests`, `:27`: toggle, show, calculator, files,
clipboard, settings, clipboard_changed, quit) plus producers
`request_*` (`:38-79`), each setting its flag and notifying waiters.
`subscribe()` (`:82`) returns the shared `tokio::sync::Notify`;
`wake_waiters()` (`:88`) lets a shell wake its drain loop for
locally queued commands without a platform event.
`take_requests()` (`:93`) atomically swaps the flags out (tested:
exactly-once). **Coalescing semantics:** flags are booleans — two
toggles before one drain collapse into one toggle. Drain precedence is
defined by the shell, not here (RFC 0005 §3).

## 5. Control/data flow (activation → UI)

hotkey/tray/second-instance → flag set + `Notify` → shell loop wakes →
`take_requests()` → `AppAction` dispatch into `Launcher` (RFC 0005 §3).
Clipboard changes take the same path with `clipboard_changed`, carrying
no payload — the shell reads the text itself (RFC 0007 §4).

## 6. Invariants and edge cases

- Registration, tray window, and clipboard listener are each owned by
  exactly one long-lived thread for the process lifetime.
- `claim()` failure = exit, never “run anyway” (§4.2).
- Hotkey-thread messages carry no pointers; chord data travels via the
  `PENDING` queue (SAFETY comments at `:111-113` are load-bearing —
  keep them accurate when editing).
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
- `activation::start` calling `process::exit(0)` for second instances
  makes it unusable in contexts that need a recoverable error — by
  design for a single-instance tray app, but worth knowing before
  embedding.
