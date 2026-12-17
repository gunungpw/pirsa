# Pirsa Improvement Plan

Prioritized improvement opportunities from the 2026-12-17 codebase review
(graph-assisted, analysis only). Items are ordered by impact-to-effort
within each group. Effort: **quick win** = hours, **medium** ≈ a day,
**large** = multi-day or incremental.

## Quick wins

- [x] **PageUp/PageDown/Home/End navigation for long lists**
  (Done: `NavigatePageUp/PageDown/Top/Bottom` actions + default keys in
  `crates/gpui/src/lib.rs`, handlers in `rows.rs`, `LauncherView::page_rows()`;
  GPUI test `page_home_and_end_keys_jump_the_selection`; README shortcut
  table and RFC 0005 §4.2/§8 updated.)
  Problem: result lists include every match (potentially thousands of
  rows), but keyboard movement is one row at a time (↑/↓), plus
  Ctrl+1…12 to open rows 1–12 directly. Evidence: only
  `NavigateUp`/`NavigateDown` GPUI actions exist
  (`crates/gpui/src/lib.rs:93-110`, handlers `crates/gpui/src/rows.rs:69-74`);
  README shortcut table (`README.md:153`) documents only ↑/↓.
  `AppAction::Navigate(delta)` already saturates/clamps
  (`src/app.rs:1173-1193`).
  Change: bind `pageup`/`pagedown` (delta = visible rows from
  `scroll.bounds()` height / row stride) and `home`/`end` in the GPUI
  view; GPUI test pressing `pagedown`/`end`.
  Benefit: fast navigation of long lists. Effort: quick win.

- [x] **Clipboard privacy: honor the exclusion format; add Clear history**
  (Done: `pirsa_platform::clipboard::excluded_from_monitoring` +
  skip-without-reading in `ClipboardCapture::take_new_text`;
  `SettingsAction::ClearClipboardHistory` → `clear_clipboard_history`
  with `discard_loaded` boot-window handling + Maintenance button;
  tests in `clipboard.rs`, `src/app/tests.rs`; RFC 0004 §3.4 and
  RFC 0007 §3 updated.)
  Problem: every clipboard text change is captured and persisted in
  plaintext to `clipboard-history.toml`, including texts that password
  managers flag with `ExcludeClipboardContentFromMonitorProcessing`.
  No clear-all or pause setting exists.
  Evidence: `ClipboardCapture::take_new_text`
  (`crates/gpui/src/clipboard_capture.rs:41-60`) reads any clipboard
  text; `pirsa-platform::clipboard` exposes only `sequence()`;
  `SettingsCategory` has no clipboard pane (`src/app.rs:107-113`) and
  `crates/gpui/src/settings/` has no clipboard references. Pattern to
  copy: `ClearCalculatorHistory` (`src/app/settings.rs:347`,
  `crates/gpui/src/settings/maintenance.rs:103`).
  Change: (a) Win32 check for the exclusion format in
  `pirsa-platform::clipboard`, skip capture when present;
  (b) "Clear clipboard history" in Settings → Maintenance mirroring
  the calculator clear, including the not-yet-loaded discard case
  (cf. `CalculatorState::discard_loaded`, `src/app.rs:480`).
  Optional: pause-capture toggle. (Done later:
  `SettingsAction::ClipboardCapturePausedChanged` + Maintenance toggle
  button; paused copies are advanced past unread, persisted as
  `[clipboard] paused`.)
  Benefit: passwords from managers never reach the plaintext history;
  obvious erase path. Effort: (a) quick win, (b) quick–medium.

- [x] **Fix documentation drift in the former DESIGN.md / PERFORMANCE.md**
  (Done: icon worker/cache, window placement, drives, CalcSpan,
  gpui-kit version, rank_apps bench, layout tree, store→core /
  gpui→store graph edges; `drives.rs` renamed to `index_status.rs`.
  Both files were subsequently consolidated into `spec/` and deleted;
  see the “Already addressed” section below.)

- [x] **Tests for zero-test modules: `fs::watcher`, `activation::instance`**
  (Done: watcher failed-root/all-missing tests with tempdirs;
  `claim_named` split + pid-unique mutex contention and event-signalling
  tests in `instance.rs`; RFC 0008 §4 notes helpers.)
  Problem: startup-critical modules have no tests (remnant of
  spec/08-build-test-release.md §4). Evidence: zero `#[test]` in
  `crates/fs/src/watcher.rs` (57 lines) and
  `crates/activation/src/instance.rs` (124 lines).
  Change: test `watcher::start` failed-roots reporting with tempdirs
  (missing root reported; all-missing → Err; `watcher.rs:49-64` —
  no event timing needed). Parameterize the instance mutex/event
  names internally (`claim_named`, `claim()` delegating,
  `instance.rs:19-45`) and test first-claim vs second-claim
  (`ERROR_ALREADY_EXISTS`) with a pid-unique name.
  Benefit: single-instance and watcher-startup regressions caught by
  the gate. Effort: quick win per module.

- [x] **Cap clipboard preview length at capture**
  (Done: `collapsed_preview` capped at `CLIPBOARD_PREVIEW_MAX_CHARS` =
  512 chars, char-boundary safe; `lowercase` stays full; test
  `clipboard_preview_is_collapsed_and_capped`; RFC 0007 §3.2 updated.)
  Problem: `ClipboardEntry::new` (`src/app.rs:159-168`) stores a full
  whitespace-collapsed `preview` copy (up to 256 KiB × 50 entries)
  that is only displayed truncated in a 32px row, and re-owned per
  row per frame (`crates/gpui/src/rows.rs:372`).
  Change: truncate `preview` to ~512 chars at capture
  (char-boundary safe); keep `lowercase` full for search.
  Benefit: bounded memory/CPU for pathological clipboard contents.
  Effort: quick win.

- [x] **Record a `rank_apps` baseline and budget**
  (Done: 2026-12-17 baseline — empty ≈ 20.8 µs, exact word ≈ 730 µs,
  fuzzy ≈ 766 µs at 300 apps; budget ≤ 2 ms recorded in RFC 0002 §6 and
  RFC 0008 §6.)
  Problem: app search runs synchronously on the UI thread per
  keystroke; RFC 0009 §1 (measure-first) gates moving it off-thread on
  a benchmark budget, but no baseline was recorded (baselines at
  cover text-index/snapshot/walker only — the `rank_apps` bench itself already exists).
  Evidence: bench exists (`crates/core/benches/rank_apps.rs`, 300
  apps, cold generation per iteration).
  Change: run the bench once, record numbers + an explicit budget
  next to principle 8.
  Benefit: deferred decision becomes monitored. Effort: quick win.

- [x] **Run `cargo audit` at release time**
  (Done: `cargo-audit` 0.23.0 installed; first run: 0 vulnerabilities,
  11 warnings — 7 unmaintained crates (`bincode` 2.0.1, `instant`,
  `paste`, `rustls-pemfile`, `ttf-parser`, `zbus_names`, `zvariant`,
  `zvariant_derive`) and yanked `serde*` 1.0.229. Release checklist in
  RFC 0008 §3 updated.)
  Problem: `scripts/check.ps1 -Audit` warns-and-skips when
  `cargo-audit` is absent (not installed here), so advisories in the
  large GPUI dependency tree are effectively never checked
  (opt-in decision recorded in spec/08-build-test-release.md §5).
  Change: install `cargo-audit` on the dev machine; add one deliberate
  run to the release checklist.
  Benefit: cheap supply-chain visibility. Effort: quick win.

- [x] **(Incremental) Assert emitted effects in state-machine tests**
  (Done: every discarded `update`/action call in `src/app/tests.rs` now
  goes through `assert_no_effects` or `assert_has_effects`; no
  `let _ = launcher...` sites remain besides `std::fs::remove_file`.)
  Problem: 97 sites in `src/app/tests.rs` discard effects via
  `let _ = launcher.update(...)`, so effect-wiring regressions
  (persist, quit-drain, focus) can pass silently. Already flagged in
  spec/08-build-test-release.md §4.
  Change: convert sites opportunistically when touching those tests
  (quit/persist paths first), no dedicated sweep.
  Benefit: better regression coverage. Effort: quick per site, ongoing.

## Larger investments

- [x] **Index stall detector: heartbeat-based progress (correctness)**
  (Done: `IndexStatus.heartbeat` bumped time-throttled during the walk,
  at every 4,096-entry publish, and bracketing `replace_entries`;
  `handle_index_tick` ages heartbeat-less ticks (150 × 400 ms), fails a
  dead worker outright, and keeps polling a live-but-stalled one so a
  resumed heartbeat self-heals. Tests: `advancing_heartbeat_prevents_the_stall_failure`,
  updated stall test, scan heartbeat assertion; RFC 0001/0003 updated.)
  Problem: the UI marks a build `Failed` after 150 ticks (60 s) of
  unchanged status and then stops polling
  (`src/app/files.rs:106-119` re-arm gate, `142-156` stall →
  `Failed`; `INDEX_TICK_STALL_LIMIT` at `src/app.rs:382`). But scan
  progress publishes only every 4,096 entries
  (`crates/index/src/scan.rs:177-179`) and the long
  `replace_entries` write publishes nothing (`scan.rs:184`) — a
  slow-but-healthy scan (cold HDD, AV-scanned first files, empty-dir
  trees, huge snapshot write) is indistinguishable from a stuck one.
  The worker finishes in the background while the UI stays `Failed`
  until Rebuild/restart (recovery: `src/app/settings.rs:85-91`).
  Evidence: `StatusBoard` (`crates/index/src/service.rs:150-182`) has
  no heartbeat/progress field; test
  `stalled_index_build_stops_ticking_and_marks_failed`
  (`src/app/tests.rs:1374-1403`) encodes current behavior.
  Change: add a heartbeat/progress counter to `StatusBoard`, bumped
  during the walk (time-throttled) and around `replace_entries`;
  stall decision based on heartbeat age; keep polling while the
  worker is alive. Update the stall test to the new semantics.
  Benefit: no stuck-`Failed` UI on large/slow indexes.
  Effort: medium. Highest correctness priority.

- [x] **Live file-index scope reload (remove restart requirement)**
  (Done: `Command::UpdateScope` + `IndexHandle::update_scope` with
  fingerprint dedup; worker swaps config, clears queued applies, drops/
  respawns the watcher on the new roots, rescans (rebuild requeued
  behind a running scan), and `ApplyPaths` batches are filtered to the
  current roots. `scope_changed`/`rebuild_index` apply live and update
  the tracked fingerprint; restart notice remains only with no live
  worker. Tests: service rescan+watcher-restart, Launcher live-apply,
  no-worker fallback; RFC 0001/0003/0009 updated.)
  Problem: scope changes (roots/exclusions) save immediately but
  require a restart (`SCOPE_RESTART_NOTICE`, `src/app.rs:188`;
  watcher started once with boot roots,
  `crates/index/src/service.rs:499`). Deliberate tradeoff recorded at
  spec/09-building-features.md §5.
  Change: handle scope change as a worker command — stop watcher,
  rebuild compiled scope, respawn scan+watch inside the service loop.
  Benefit: no surprising restart. Effort: large. Revisit only if
  restart friction bites, per the recorded rationale.

- [ ] **Decompose remaining god-objects, opportunistically**
  Problem: `Launcher` still carries ~30 fields (`src/app.rs:551-603`;
  sub-states extracted for calculator/clipboard/file-search/
  settings-ui/persist, core fields — query/mode/rows/window — remain,
  deferred in spec/01-state-machine.md §8).
  `crates/gpui/src/settings/mod.rs` is 819 lines (two
  `too_many_lines` allows), and `crates/index/src/service.rs::run`
  is a ~280-line command loop (allow + rationale at `service.rs:410-413`).
  Change: extract only when touching these areas — remaining
  `Launcher` field groups when a feature needs them; settings panes
  following the `appearance.rs`/`file_search.rs` split pattern;
  `run()` command handlers as methods on a small worker struct in
  the same module (preserving loop ordering), not a rewrite.
  Benefit: change locality/testability without big-bang risk.
  Effort: large, incremental.
  (Progress: `service.rs::run` scan spawns/watcher starts deduplicated
  behind `ScanContext` + a shared start closure when the live-scope work
  touched the loop. Remaining field-group extraction stays opportunistic
  per this item's own terms; `Launcher` core fields remain deferred in
  spec/01 §8.)

- [ ] **Off-thread app search — only if the bench budget is blown**
  Problem: `rank_apps` (`crates/core/src/search.rs:124-221`) runs
  synchronously in `Launcher::update` on the UI thread. File search
  already has the worker + generation-cancellation pattern to copy
  (`src/app/files.rs:96-103`).
  Change: gated on the recorded baseline (see the `rank_apps` budget
  item above): if 300-app cold ranking exceeds budget, move ranking
  to the blocking pool with generation tokens like file search,
  keeping the generation-cache fast path.
  Benefit: guaranteed per-keystroke latency as app counts grow.
  Effort: large, conditional on measurement
  (spec/09-building-features.md §1, measure-first rule).

## Already addressed / decided — do not redo

Checked during the review; recorded here so they are not
re-investigated:

- Crate graph is one-way with no cycles; `pirsa-gpui` has no direct
  Win32 FFI; all `unsafe` is confined to `pirsa-activation` /
  `pirsa-platform` (plus one commented `SetThreadPriority` in
  `crates/index/src/service.rs:815-823`), each block with a
  `// SAFETY:` comment. Single shared `EffectHost` executor.
- Persistence: atomic writes with `sync_all` before rename
  (`crates/config/src/util.rs:223-236`), cross-process config lock,
  corrupt-config backup-and-repair (`crates/config/src/config.rs:141-168`),
  coalesced async persist (`PersistState`), store journal
  checksum/torn-tail handling with rollback tests.
- Calculator evaluation bounded (512 B input, 50 ms fend deadline,
  `crates/calc/src/lib.rs:22,27,326,333`); clipboard sequence race
  re-checked after read (`crates/gpui/src/clipboard_capture.rs:54`);
  log rotates at 512 KiB (`crates/config/src/util.rs:11,171-179`).
- Performance: top-K selection everywhere, leaf-level search
  cancellation, latest-only mailbox, parallel walker (4 threads),
  usage-fsync coalescing, windowed row rendering, notify-based shell
  (no poll loop). Deferred items (SymSpell deletion index, mid-scan
  truncation, streaming scans, FxHash/BTreeMap) were decided with
  rationale in git history (former PERFORMANCE.md deferred list; see spec/02 §6).
- Testing: 308 tests green at the review commit; no dead functions
  per graph search (trait impls/entry points only); no TODO/FIXME in
  code; environment-dependent scans are `#[ignore]`d; GPUI tests
  headless and deterministic.
- Security basics: `ShellExecuteW` with null params and scan-derived
  targets only, quoting tested; single-instance mutex fails closed
  (`crates/activation/src/instance.rs:34-43`); store decode limit.
- Workflow: no CI is a recorded decision (solo, Windows-only GPUI
  tree; `scripts/check.ps1` is the gate); duplicate dependency
  versions are forced by upstream GPUI pins and tracked in
  spec/08-build-test-release.md §2.
- Accessibility/UX: per-theme WCAG contrast-floor tests,
  reduced-motion scroll snapping, ARIA labels/roles on rows,
  per-monitor placement with tested clamping.
