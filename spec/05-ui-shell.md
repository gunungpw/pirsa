# RFC 0005: UI Shell (`pirsa-gpui`)

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/gpui` — `src/main.rs` (binary), `src/shell.rs`,
`src/lib.rs` (`LauncherView`, actions, effect execution), `src/rows.rs`,
`src/calc_rows.rs`, `src/footer.rs`, `src/theme.rs`, `src/smooth_scroll.rs`,
`src/clipboard_capture.rs`, `src/settings/**`. State semantics: RFC 0001.
Platform services: RFC 0004.

## 1. Responsibilities

- Own the two GPUI windows (launcher + settings), the platform request
  loop, and all rendering.
- Translate GPUI events into `AppAction`/`SettingsAction` and execute
  `Effect`s returned by the state machine. The view layer contains **no**
  application logic of its own beyond scroll/input presentation state.
- Never call Win32 directly (except obtaining the raw HWND, §3.4) and
  never block the UI thread on IO (font reads, launches, loads all run
  via `spawn_blocking`, §5).

## 2. Process entry (`crates/gpui/src/main.rs`)

Order is load-bearing:

1. `pirsa::cli::run_from_args()` — maintenance commands run and exit
   before anything else (GUI subsystem binary: attach console first).
2. Panic hook: logs version/profile + forced backtrace to
   `launcher.log`; in release builds also shows a modal fatal-error
   dialog (`platform::show_fatal_error`). Debug builds keep the
   terminal backtrace instead.
3. `load_settings_and_scope()` — one parse of `settings.toml` (RFC 0006).
4. Toggle-binding fallback: if the hand-edited file dropped the toggle
   chord, fall back to the built-in default (`expect` — invariant by
   construction, the file always produces one via `Settings::default`).
5. `platform::init(...)` (RFC 0004 §2) + `--show`/hotkey-unavailable →
   `set_start_visible`.
6. `pirsa_gpui::run_app(settings, scope, show_on_start)`.

The binary is `[[bin]] name = "pirsa"` in `crates/gpui/Cargo.toml`;
`src/lib.rs` of the root crate is library-only (no second binary).

## 3. Shell (`crates/gpui/src/shell.rs`)

### 3.1 Window lifecycle

`run_app` (`shell.rs:328-399`): `Launcher::boot_with_scope` → GPUI
`application().run(...)` → `init(cx)` (default Pirsa keybindings,
`lib.rs:128-143`) → `bind_configured_keys`, `apply_theme`,
`apply_corner_radius`, async custom-font load, background font-cache
warm (`pirsa-fonts` thread calling `available_fonts()` so the first
Settings open doesn't parse every local font on the UI thread) → async
`open_window` for the launcher (Pirsa's local root helper wraps the
window in `Root` and resolves once the window exists) → `Shell::attach`.

Window options (`window_options`, `:426-454`): centered bounds clamped
to the primary display (`clamped_window_size`, `lib.rs:55-67`),
transparent titlebar, client decorations, **opaque** background
(ClearType subpixel text). The window corners always follow the system
setting: content fills the window square and
`pirsa_platform::window::follow_system_corners` sets
`DWMWA_WINDOW_CORNER_PREFERENCE` to `DWMWCP_DEFAULT` on both HWNDs, so
DWM's rounded clip is the only corner clip and background/border colors
are never sliced by a mismatched app-painted arc. Not user-resizable
(programmatic per-mode sizing only),
not minimizable. The launcher window is always *created* visible (so
GPUI applies bounds — with `show:false` Win32 keeps GPUI's default
size), then `attach` hides it natively when start-hidden (`:408-420`).

### 3.2 Attach and the request loop

`Shell::attach` (`:62-127`): records launcher HWND, sets it into the
shared `Launcher` (`set_hwnd`), sets initial visibility, runs the boot
task (`view.start`), hides from taskbar, shows/hides natively to match
`start_visible`, resets clipboard capture (pre-existing clipboard
contents are not captured), then spawns the permanent drain loop:

```
loop { subscribe().notified().await; update(|shell| { drain_commands; handle_requests }) }
```

plus a 5 s safety-poke task (`wake_waiters`) as a lost-wakeup net — the
only timer in the activation path (RFC 0009 §1 no-polling rule). Because
the launcher can be hidden and render no frames, this loop must not
depend on rendering.

Locally queued `ShellCommand`s (`:15-27`: `OpenSettings(id)`,
`HideLauncher`, `FocusLauncher`, `CloseSettings`) go through a
`Mutex<Vec<_>>` + `wake_waiters()`.

### 3.3 Request handling order (`handle_requests`, `:140-177`)

Fixed precedence when several flags are set in one drain: `quit`
(early-return) → `settings` → `clipboard_changed` (capture + dispatch) →
`toggle` **else** `show` → `calculator` → `files` → `clipboard`.
Mode requests dispatch `AppAction`s; note the asymmetry found in code:
`open_calculator` calls `show()` first, while `open_files`/
`open_clipboard` go straight to `dispatch` and rely on the action's
window effects (`FocusLauncher`) to show — both paths work, but they
are not structured identically.

### 3.4 Show/hide mirroring and settings window

`show`/`hide` (`:194-215`) call `nudger::*` (thin wrappers over
`pirsa_platform::window`) and mirror the **native result** into
`Launcher::set_visible` (HWND 0 in tests counts as success). `show`
also calls `resize_to_current_mode` so a shell-driven show that reset
the mode to Search restores the Search window size (recent bugfix).
Settings: `open_settings` (`:252-313`) is single-flight
(`settings_opening` guard), reuses the existing window if present, and
notifies the state machine via `Message::SettingsOpened(id)` once the
async open completes; on failure it clears the pending-open flag (so
the launcher doesn't stay un-hideable on focus loss) and sets a notice.
`CloseSettings` hides (not destroys) the settings window;
`hide_settings` only hides natively.

## 4. `LauncherView` (`crates/gpui/src/lib.rs:246-656`)

Holds the shared `LauncherState = Rc<RefCell<Launcher>>`, the search
`InputState` entity, one `SmoothScroller` for results, focus/visibility
flags, and empty-hint timer state. It is the only writer of
`focus_input`/`hiding` view-local flags.

### 4.1 Action application pipeline

`apply_action` (`lib.rs:513-531`) runs, in order: capture previous mode →
`launcher.update(Message::Ui(action))` → `scroll_selected_into_view()` →
execute task effects → `sync_input` (only if text differs, borrowed
comparison) → `refresh_empty_hint` (250 ms debounce for the file
no-match hint) → resize if the mode changed → `cx.notify()`.
`apply_message` (`:650-655`, used for task completions via
`EffectHost`) is the same minus input sync/resize/hint.
`apply_captured_clipboard` (`:624-636`) is the no-window-borrow variant
for clipboard captures (query text unchanged).

### 4.2 Rendering (`crates/gpui/src/rows.rs`)

`Render::render` (`rows.rs:27-206`) is the single root layout. Before
building elements it: applies pending input focus, refreshes
reduced-motion from `cx.reduce_motion()`, starts the scroll tick loop
if `request_tick()` wins, computes edge fades from the scroll handle
(only edges that actually hide content fade), and defers one re-notify
after first layout so the bottom fade can appear. The root carries all
`on_action` listeners (`NavigateUp/Down` → `AppAction::Navigate(∓1)`;
`NavigatePageUp/PageDown` → `∓page_rows()`; `NavigateTop` → `i32::MIN`
and `NavigateBottom` → `i32::MAX`, both clamped by the saturating
`Navigate` handler; activate/hide/settings/files/clipboard/filter/
reveal/quit) and the Ctrl+1…9, Ctrl+0, Ctrl+-, Ctrl+= direct-open
keydown handler (`:110-132`). `LauncherView::page_rows()` (`lib.rs`)
derives the page size from the results viewport height divided by the
mode's row stride (calculator history rows have no gap), at least 1.

Results are **windowed**: `visible_row_range(total, scroll_pos,
viewport_h, selected)` (`rows.rs:480-513`) renders viewport rows ±
`OVERSCAN_ROWS` (8), with spacer divs preserving total scroll height.
The selected row is force-included only within a bounded reach
(`SELECTION_REACH = 32` rows past the window edge) so keyboard
navigation doesn't lose it mid-animation, but mouse-scrolling far away
doesn't degenerate into rendering the whole list. Row geometry is fixed
(height 32 + gap 1), so no layout reads are needed. Calculator history
(max 50 rows) is not windowed (`calc_rows.rs`).

`scroll_selected_into_view` (`lib.rs:537-570`) computes the selected
row's `[top, bottom)` from the fixed geometry (result lists) or history
index (calculator) and judges visibility against
`scroll.destination_position()` — the in-flight animation target when
one is running, else the current position (`smooth_scroll.rs:84-93`).
Judging against the lagging animated position can leave a row that is
visible *now* but outside the *destination* viewport stranded when the
animation settles (fixed in `350316c`). It only scrolls when the row is
outside the destination viewport: to `row_top` (from above) or
`row_bottom - viewport` (from below) — minimal scrolling, no recentering.

Per-mode window sizes (`lib.rs:41-45`): Search/Clipboard 780×480,
Files 1280×600, Calculator 780×560, clamped to the primary display.
`resize_for_mode` (`:466-492`) defers the native resize
(`resize_content_centered`) until the window borrow is released, keeps
the window centered, then forces GPUI `bounds_changed` so the next
frame lays out at the final size; test windows (no HWND) fall back to
GPUI resize.

Mouse wheel over results is intercepted (`on_results_scroll_wheel`,
`:587-595`): GPUI's built-in handler has already applied the delta, so
`SmoothScroller::wheel_event` undoes it in the same dispatch and
animates to the destination instead (§6).

### 4.3 Focus/visibility edge cases

Window deactivation auto-hides (observed via `observe_window_activation`,
`:394-411`) with guards: not while hidden/hiding, not while Settings is
opening/open — and the `hiding` flag prevents re-entry when hiding
itself reports deactivation. Focus returns to the search input on show
(`focus_input` → applied in render).

## 5. Effect execution (`EffectHost`, `lib.rs:273-354`)

One shared executor serves both views. `execute_task` (`:286-330`) maps
each `Effect`: `Exit`→quit, `Clipboard`→write + record the produced
sequence number on the host, `FocusInput`→host hook, `LoadFont`→
`load_font`, `Perform`→spawn on the explicit Tokio runtime handle and
deliver the completion via `apply_task_message`, window effects→
per-host `WindowCommand` (`FocusLauncher`/`HideLauncher`/`OpenSettings`)
which the launcher host turns into shell requests and the settings host
into close/hide of its own window. `load_font` reads font files via
`runtime().spawn_blocking(...).await` — GPUI's executor is not inside
the Tokio runtime, so `tokio::task::spawn_blocking` would panic there
(comment at `lib.rs:675-678`; preserve this pattern). Dropped-task
errors from `this.update(...).ok()` are intentionally ignored (view may
be gone).

## 6. Smooth scrolling (`crates/gpui/src/smooth_scroll.rs`)

`SmoothScroller` owns a GPUI `ScrollHandle` plus chase state:
`target: Option<Pixels>`, `last_set_position`, `scheduled`,
`reduced_motion`. Each frame moves `STEP_FRACTION` (0.4) of the
remaining distance, capped at `MAX_STEP` (120 px); snaps within 0.5 px.
Used by the results list and by five Settings containers
(`SettingsScroll` enum). Semantics:

- `scroll_to(target)` clamps to `[0, max_position]` (max only once
  bounds exist) and snaps/cancels if within snap distance of the
  *current* position.
- `wheel(delta)`: GPUI already applied the delta to the offset;
  `before_native = position + delta_y` reconstructs the pre-delta
  position, which is restored immediately (same dispatch, unseen), and
  the target accumulates onto any in-flight target. Returns whether
  the delta was consumed (for nested-container chaining at limits).
- `tick()`: if the handle offset deviates from `last_set_position`
  (scrollbar drag, relayout clamp), the external change wins and the
  chase is cancelled. Reduced motion snaps straight to target.
- `destination_position()`: clamped target if animating, else current
  position (§4.2 consumers must use this, not `position()`).
- Tick loops are driven from `render` via `schedule_tick`
  (`on_next_frame` re-queueing while `tick()` returns true) — a
  scroller only animates while its view renders.

## 7. `SettingsView` (`crates/gpui/src/settings/mod.rs`)

Uses the **same** `Rc<RefCell<Launcher>>` as the launcher view
(`with_shared_launcher`, `:117`); `new`/`with_launcher` build a detached
fallback launcher for tests/previews only. Rendering reads a borrowed
per-frame `SettingsSnapshot` (`:27-55`) — no cloned `Settings`/`Scope`.
`apply_action` (`:342-396`) updates the shared state, then applies
view-side effects in a fixed order: theme (immediate), `Close`→shell
request, capture-focus flag, task effects (including `LoadFont`),
corner radius, key rebind (`rebind_all_keys`), input sync,
`notify_launcher` repaint, notify. Panes: `appearance.rs`
(theme/corner/font pickers),
`keybindings.rs` (recording UI), `file_search.rs` (roots/excludes/
depth/index controls), `maintenance.rs` (status, usage list, reset
launch history, clear calculator & clipboard history). Each pane is
`&self` render over the snapshot; focus handles are cached by control
id (GPUI mints a new id per call).

## 8. Theming and keybindings (`lib.rs:93-231`, `theme.rs`)

- `Palette::new(cx)` (`lib.rs:719-738`) snapshots Pirsa's own
  `ThemeState` global (`theme.rs`: colors + corner-radius preset) per
  render; `apply_theme`/`apply_corner_radius` write that global. Custom
  fonts are registered via the `LoadFont` effect (`load_font`), and the
  launcher and Settings root surfaces set `font_family` from
  `settings.font` so all child text (including inputs and popups)
  inherits the app font; app-name and category rows override it with
  their dedicated choices. The theme data table lives in `pirsa-config`
  (RFC 0006 §2).
- Default keys (`bind_default_keys`, `:133-143`): up/down, pageup/
  pagedown, home/end, escape→Hide, alt-l→OpenFiles,
  alt-j→ToggleClipboard, delete→DeleteClipboard,
  ctrl-enter→RevealSelected. Configured chords bind on top
  (`bind_configured_keys`). Any binding change calls
  `rebind_all_keys` (`:150-157`): **clear all key bindings** (GPUI has
  no per-binding unbind), re-run `init`, rebind configured chords,
  re-apply theme/font/corner (init may reset them). This full-rebind
  behavior is observable: other components' bindings are re-created.
- `gpui_keystroke(chord)` (`:159-182`) is the single chord→GPUI-string
  conversion (`esc`→`escape`, lowercase key name).

## 9. Invariants and edge cases

- `LauncherView`/`SettingsView` run on the UI thread; the shared state
  is `Rc<RefCell<>>` — never move it across threads. Only `Task`
  futures and the `Arc`-shared usage map cross threads.
- Effect execution order vs. state update is fixed (§4.1): scroll
  correction happens with the *new* selection, before effects run.
- Window creation is always visible, then natively hidden (§3.1) —
  “fixing” this to `show:false` breaks bounds application.
- First-frame layout: scroll bounds are zero until layout runs;
  `scroll_selected_into_view` no-ops at viewport ≤ 0, `visible_row_range`
  renders everything when the viewport is unknown, and fades re-notify
  after layout. Preserve these guards.
- Test windows have no HWND: show/hide/resize paths must keep their
  `hwnd == 0` fallbacks or headless tests break.

## 10. Testing surface

Headless only (`TestAppContext`, `window.press/render_frame/
simulate_next_frame`): `crates/gpui/tests/gpui_launcher.rs`,
`gpui_settings.rs`, helpers in `tests/common/mod.rs` (`open_window`,
`ConfigTestGuard`). Never launch the real app or screenshot-test
(RFC 0008 §3). Animation assertions must drive `simulate_next_frame`
until settle, as in `arrow_keys_scroll_the_selected_row_into_view`.

## 11. Known limitations / open questions

- No PageUp/PageDown/Home/End navigation (see `PLAN.md`).
- Per-mode window sizes are constants; resizing is center-preserving,
  not placement-memory based (RFC 0004 §7).
- `SettingsView` is 819 lines with two `too_many_lines` allows; panes
  were split out incrementally, `mod.rs` chrome/dispatch remains the
  largest UI file (RFC 0009 §5).
- Unclear in code: `open_files`/`open_clipboard` rely on effect-driven
  showing while `open_calculator` shows first (§3.3) — works, but the
  asymmetry is undocumented in code comments.
