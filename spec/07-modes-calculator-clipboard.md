# RFC 0007: Modes — Calculator and Clipboard

**Status:** Living specification — matches code at 0.21.0.
**Scope:** mode machinery in `src/app.rs` + `src/app/{window,calculator,clipboard,files}.rs`,
the `pirsa-calc` wrapper, and the clipboard capture protocol spanning
`pirsa-activation` (tray listener), `pirsa-gpui` (capture + copy-back),
and `pirsa-platform` (sequence numbers). Search/Files mode internals are
in RFC 0002/RFC 0003; the dispatch skeleton is RFC 0001 §2.5.

## 1. Mode machinery

`Mode::{Search, Files, Calculator, Clipboard}` (default `Search`).
Mode switches go through `switch_mode`, which rebuilds the mode's rows
and resizes the window (view side). Entry semantics differ per mode and
are **not** uniform — preserve the asymmetries:

| Action | Behavior |
|---|---|
| `ToggleLauncher` (Alt+Space / tray) | Hidden → `show()` (resets search, see below). Visible → `hide()`. |
| `OpenCalculator` (global Alt+K) | Show if hidden, **enter** Calculator (never toggles out). `ToggleCalculator` (in-app) toggles Calculator ↔ Search. |
| `OpenFiles` (global Alt+L) | Switch to Files mode; repeat while in Files is a no-op. There is no toggle-out action. |
| `OpenClipboard` (global Alt+J) | Show if hidden, enter Clipboard (never toggles out). `ToggleClipboard` toggles Clipboard ↔ Search. |
| `Hide` (Esc) / activation loss | `hide()`: remember calculation, `reset_search()` (mode → Search, query cleared); next show starts in Search (RFC 0005 §4.3). |
| `show()` while already visible | Refocus only — must not wipe the in-progress query (`src/app/window.rs:70-77`). |

`reset_search()` is the single “fresh launcher” transition used by both
`hide()` and hidden→visible `show()`. Leaving Calculator via any path
that calls `remember_calc()` first records the live result (§3.3).

Note: `show()`/`hide()` in the state machine also call
`pirsa_platform::window::show/hide` directly when an HWND is known
(`window.rs:66-68,138-140`), in addition to emitting window effects —
the shell mirrors the native result back via `set_visible`. New code
should prefer effects; do not add more direct platform calls here.

## 2. Calculator (`crates/calc`, `src/app/calculator.rs`)

### 2.1 Engine wrapper (`pirsa-calc`)

- `Calculator` (`crates/calc/src/lib.rs:294`) wraps a persistent
  `fend_core::Context` for the process lifetime — assignments
  (`x = 5`) and units survive mode switches. Created lazily on first
  calculator entry (`ensure_calculator`, `src/app/calculator.rs:241-244`),
  never at boot.
- `evaluate(input) -> CalcOutcome::{Empty, Result, Error(String)}`
  (`lib.rs:319-362`):
  - Trimmed-empty input → `Empty`.
  - Input longer than `MAX_INPUT_BYTES` (512) → `Error` with the
    timeout message (same string as a deadline trip).
  - Evaluation runs under a `DeadlineInterrupt` (`EVALUATE_BUDGET` =
    50 ms, `lib.rs:22,255-269`): fend polls `should_interrupt`; a trip
    yields the fixed “took too long and was stopped” error. This bound
    is load-bearing: evaluation is synchronous on the UI thread
    (pathological-exponent test at `lib.rs:506`).
  - Before evaluation, `parenthesize_division_quantities` rewrites
    compound/quantity divisions (Pirsa-specific adaptation so unit
    division parenthesizes as users expect; division glyph rendering
    `÷` is display-only in `display_expression`, `calc_rows.rs`).
  - Fend's `approx. ` prefix is stripped; the plain value is shown,
    copied, and stored. `output_is_empty()` (assignments) → `Empty`.
- `CalcResult { expression, primary }` (`lib.rs:273-277`) — there is no
  span/highlight type in current code (the former `CalcSpan` type was
  deleted; see §6).
- Fend semantics preserved: `log` is base-10, `4K` is 4 kelvin, `in` is
  the conversion keyword (write `2 inch`), no currency/exchange rates,
  plotting, or date/time evaluation (no network, by design).

### 2.2 Mode behavior (`src/app/calculator.rs`)

- Typing evaluates synchronously per keystroke; errors are kept in
  state (`CalculatorState::error`) but not displayed while typing — the
  result band shows the `...` placeholder until a valid result exists.
- **History recording** (`remember_calc`, `:156-179`): the live result
  moves to the front of history (newest 50, deduped against the current
  head) when the result is **copied** or the mode is **left/hidden** —
  never per keystroke, so partial expressions are not stored.
- **History navigation:** Up/Down walks entries with the live result
  “one step above” the newest entry (`history_selected: Option<usize>`;
  `None` = live). The band previews the selected entry; Enter copies it
  (`copy_calc_history`); typing a new expression clears the selection.
  Scroll-into-view uses the calculator row geometry in
  `scroll_selected_into_view` (RFC 0005 §4.2, no gap).

### 2.3 History persistence

`calculator-history.toml` beside the index data (RFC 0006 §2), loaded
off-thread at boot (`load_calculator_history`, batched into the boot
task, RFC 0001 §3) and written through the coalesced `PersistState`
writer. Merge rules (`apply_loaded_calculator_history` +
`CalculatorState` flags): entries completed before the load lands merge
ahead of file entries; a save requested before load sets `pending_save`
instead of overwriting the file with a partial list; clearing from
Settings before load sets `discard_loaded` so the file's entries are
not resurrected. Clear (Settings → Maintenance, `clear_calculator_history`)
empties memory and persists the empty list. Unreadable files load as
empty with a log line (`load_calculator_from`, `:291+`).

## 3. Clipboard mode

### 3.1 Capture protocol (end-to-end)

1. The tray window (`pirsa-activation`) registers
   `AddClipboardFormatListener` at startup (RFC 0004 §4.4).
2. `WM_CLIPBOARDUPDATE` posts the `clipboard_changed` request flag.
3. The shell drains it on the UI thread (`handle_requests`,
   `crates/gpui/src/shell.rs:152-158`) and calls
   `ClipboardCapture::take_new_text` (`crates/gpui/src/clipboard_capture.rs:41-60`):
   reads `pirsa_platform::clipboard::sequence()`, skips if unchanged,
   skips (and advances past the sequence without reading the text) while
   capture is paused (`settings.clipboard_paused`, §3.4) or if
   `pirsa_platform::clipboard::excluded_from_monitoring()` is true -
   content carrying the `ExcludeClipboardContentFromMonitorProcessing`
   format (e.g. password-manager copies) is never captured — otherwise
   reads text via GPUI, then **re-checks the sequence** — a copy landing
   mid-read fails the capture (retried on the next notification) rather
   than recording text under the wrong sequence.
4. The shell delivers `Message::ClipboardCaptured { text, sequence }`
   via `LauncherView::apply_captured_clipboard` (no window borrow;
   query unchanged).
5. `record_clipboard` (`src/app/clipboard.rs:121-158`) applies the
   filters in §3.2 and persists asynchronously.

Capture is reset when the shell attaches (`ClipboardCapture::reset`,
`shell.rs:124`): contents already on the clipboard at startup are not
recorded.

### 3.2 Recording rules

- **Own writes:** Pirsa's own copies are recognized by (text, sequence)
  pair: `clipboard_copy_effect` stores the text and clears the stored
  sequence; `EffectHost::clipboard_written` (shell, RFC 0005 §5) fills
  in the sequence the write produced. A matching capture is dropped and
  the marker cleared. A later *external* copy of the same text (new
  sequence) is recorded normally (moves to front).
- Blank/whitespace-only and >256 KiB texts are ignored
  (`CLIPBOARD_MAX_TEXT_BYTES`, `src/app.rs:187`).
- Re-copying an existing text moves it to the front with a fresh
  timestamp; history caps at 50 entries (`CLIPBOARD_LIMIT`, `:184`).
- Each `ClipboardEntry` precomputes `lowercase` (search, full length)
  and `preview` (whitespace-collapsed display, capped at
  `CLIPBOARD_PREVIEW_MAX_CHARS` = 512 chars on a char boundary) at
  capture (`src/app.rs:162-186`); neither is persisted. Filtering is a
  substring match on the pre-lowercased text (`refilter_clipboard`).

### 3.3 Reading back and deleting

Selecting an entry (Enter/click) copies it via `Effect::Clipboard`
(own-write suppression above) and hides. `Delete` in Clipboard mode
(`DeleteClipboardSelected`) removes the selected entry and persists;
deletions before the boot load lands are remembered
(`deleted_before_load`) so a late load cannot resurrect them — the
same merge discipline as calculator history (§2.3).
Persistence (`clipboard-history.toml`) goes through the clipboard
`PersistState` writer; load mirrors the calculator pattern
(`load_clipboard_history`, merge-behind-newer, dedupe by text).

### 3.4 Clearing history and limitations

`ClearClipboardHistory` (Settings → Maintenance, button
`clear-clipboard-history`, `crates/gpui/src/settings/maintenance.rs`)
clears all entries, `deleted_before_load`, and persists the empty
list. If the boot load had not landed yet, `ClipboardState::discard_loaded`
makes the pending load discard its file entries instead of resurrecting
them (the same pattern as `CalculatorState::discard_loaded`, `src/app.rs`);
entries captured after the clear are kept. Persistence goes through the
same coalesced writer as every other clipboard change.

- Text only: images/files on the clipboard are ignored (GPUI text API).
- Capture can be paused from Settings → Maintenance
  (`clipboard-capture-toggle` → `ClipboardCapturePausedChanged`, persisted
  as `[clipboard] paused` in `settings.toml`, RFC 0006 §2): while paused,
  copies are advanced past without being read, so resuming never
  backfills paused content. Exclusion for individual copies still relies
  on the producing application setting
  `ExcludeClipboardContentFromMonitorProcessing`.
- History is plaintext TOML in the per-user data dir (RFC 0006 §2);
  there is no encryption or retention setting.

## 4. Invariants

- Mode switches always rebuild `rows` for the new mode and clamp
  `selected`; the UI never renders another mode's row model.
- Calculator history is written only through the coalesced writer and
  only after boot load (or via the pending-save flag) — a partial
  in-memory list must never overwrite the file at startup.
- Clipboard suppression matches on (text **and** sequence); text-only
  matching would eat legitimate re-copies, sequence-only would
  double-record rapid Pirsa copies.
- Every capture path re-validates the sequence it reports.

## 5. Error handling

History load failures degrade to empty lists with log lines;
persistence failures surface as settings notices and are retried on the
next change (RFC 0001 §4.3). Calculator errors are state, displayed
only as the band placeholder while typing (§2.2). Copy-back failures
(hide-after-copy) are not surfaced beyond the log — the text write is
fire-and-forget through GPUI's clipboard.

## 6. Undocumented / contradictory

- The former design doc claimed `CalcSpan` runs remain in the model for
  syntax coloring; in current code `CalcResult` is only
  `{expression, primary}` and there is no span type (deleted in the
  dead-code pass; docs corrected).
- The entry/toggle asymmetries in §1 are implemented in the `open_*` /
  `toggle_*` pairs but only partially documented elsewhere (this RFC
  is the reference).
- Exclusion-format handling is implemented in
  `pirsa_platform::clipboard::excluded_from_monitoring` and documented
  in `clipboard_capture.rs` (§3.1); no gap remains.
