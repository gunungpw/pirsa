# Pirsa Improvement Plan

Prioritized improvement backlog, ordered by impact-to-effort within
each group. Effort: **quick win** = hours, **medium** ≈ a day,
**large** = multi-day or incremental.

Completed items are removed from this backlog once landed; the
owning RFC records the resulting behavior and git history keeps the
rest.

## Larger investments

- [ ] **Decompose remaining god-objects, opportunistically**
  Problem: `Launcher` still carries ~30 fields (`src/app.rs:551-603`;
  sub-states extracted for calculator/clipboard/file-search/
  settings-ui/persist, core fields — query/mode/rows/window — remain,
  deferred in spec/01-state-machine.md §8).
  `crates/rune/src/settings.rs` is ~1080 lines, and
  `crates/index/src/service.rs::run`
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
  Change: gated on the recorded baseline (budget: RFC 0002 §6): if
  300-app cold ranking exceeds budget, move ranking to the blocking
  pool with generation tokens like file search, keeping the
  generation-cache fast path.
  Benefit: guaranteed per-keystroke latency as app counts grow.
  Effort: large, conditional on measurement
  (spec/09-building-features.md §1, measure-first rule).

## Already addressed / decided — do not redo

Checked during the review; recorded here so they are not
re-investigated:

- Crate graph is one-way with no cycles; `pirsa-rune` has no direct
  Win32 FFI; all `unsafe` is confined to `pirsa-activation` /
  `pirsa-platform` (plus one commented `SetThreadPriority` in
  `crates/index/src/service.rs:815-823`), each block with a
  `// SAFETY:` comment. Single shared effect executor in the shell.
- Persistence: atomic writes with `sync_all` before rename
  (`crates/config/src/util.rs:223-236`), cross-process config lock,
  corrupt-config backup-and-repair (`crates/config/src/config.rs:141-168`),
  coalesced async persist (`PersistState`), store journal
  checksum/torn-tail handling with rollback tests.
- Calculator evaluation bounded (512 B input, 50 ms fend deadline,
  `crates/calc/src/lib.rs:22,27,326,333`); clipboard sequence captured
  before read, paused/excluded copies skipped without reading
  (`poll_clipboard_sequence` in `crates/rune/src/main.rs`);
  log rotates at 512 KiB (`crates/config/src/util.rs:11,171-179`).
- Performance: top-K selection everywhere, leaf-level search
  cancellation, latest-only mailbox, parallel walker (4 threads),
  usage-fsync coalescing, windowed row rendering, notify-based shell
  (no poll loop). Deferred items (SymSpell deletion index, mid-scan
  truncation, streaming scans, FxHash/BTreeMap) were decided with
  rationale in git history (see spec/02 §6).
- Testing: no dead functions per graph search (trait impls/entry
  points only); no TODO/FIXME in code; environment-dependent scans
  are `#[ignore]`d; shell tests headless and deterministic.
- Security basics: `ShellExecuteW` with null params and scan-derived
  targets only, quoting tested; single-instance mutex fails closed
  (`crates/activation/src/instance.rs:34-43`); store decode limit.
- Workflow: no CI is a recorded decision (solo, Windows-only
  tree; `scripts/check.ps1` is the gate); duplicate dependency
  versions are forced by upstream Rune pins/forks and tracked in
  spec/08-build-test-release.md §2.
- Accessibility/UX: per-theme WCAG contrast-floor tests,
  reduced-motion scroll snapping, ARIA labels/roles on rows,
  per-monitor placement with tested clamping.
