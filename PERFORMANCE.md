# Pirsa performance & code-quality guidelines

Status: living guideline. The "Implemented" table records the performance
pass that landed with this document; the remaining sections are rules to
follow in future changes, including known deferred items with rationale.
Line references are to symbols, not line numbers, so they survive edits.

Baseline when this pass landed (all commands from `scripts/check.ps1` /
the Rust verification gate):

- `cargo fmt --all --check` — clean
- `cargo clippy --workspace --all-targets -- -D warnings` — clean
- `cargo nextest run --workspace` — 195 passed (179 before the
  performance passes + 16 new across both passes). This is the historical
  baseline for that pass; the suite has grown since, so run
  `scripts/check.ps1` for the current count.

## Performance principles

1. **Per-keystroke work is the product.** App search runs synchronously on
   the UI thread; file search runs on the index worker but is re-issued per
   keystroke. Nothing in either path may allocate proportionally to the
   vocabulary or the whole index per word. Precompute at insert/scan time
   (the `AppEntry`/`SearchText` and `Snapshot` patterns), never per query.
2. **Top-K selection, not sort-then-truncate.** When only the first N
   results are displayed, use `select_nth_unstable_by` + sort of the
   retained slice. Sorting the full candidate set was measurably wasteful
   for common tokens (`txt`, `desktop`, the username — postings in the
   tens of thousands).
3. **Cancellation must reach the leaf computation.** A generation counter
   that only discards stale *results* still pays for stale *work*.
   Tokens are created synchronously at the call site that supersedes them
   (see `Launcher::file_search_cancel`), checked after debounce sleeps,
   before taking locks in the blocking pool, and periodically inside
   `TextIndex::search_with_cancel`.
4. **No polling loops for events.** The shell waits on
   `pirsa_activation::subscribe()` (`Notify`), woken by every request
   producer and by `wake_waiters()` for locally queued shell commands.
   A slow safety poke (5 s) exists only as a lost-wakeup net. Do not
   reintroduce fixed-interval timers for hotkey/window traffic: they add
   idle wakeups and up to one interval of show/hide latency.
5. **No filesystem or font IO on the UI thread.** Font directory scans are
   prewarmed on a background thread at startup; custom-font file reads run
   in `spawn_blocking`; `ShellExecuteW` launches/opens run in
   `spawn_blocking` (they run a nested message loop). First call of a
   `OnceLock` cache must not be reachable only from a UI event handler.
6. **Worker loops stay responsive.** The index command loop must not pay
   for full-store serialization or deep clones inline. Persist borrowed
   views (`EntriesRef`/`UsageRef`/`MetaRef` in `pirsa-store`) and stream
   with `bincode::serialize_into`; journal `sync_data` stays because
   durability of the journal is the design, but batch callers
   (`insert_entries` chunks) already amortize it.
7. **Cheap math first.** `frecency::raw` returns 0 for never-launched
   items before touching `ln`/`powf`; heap ranking skips candidates that
   cannot beat the current heap minimum even with the maximum boost,
   before their usage lookup. Add similar admissible-prune checks before
   expensive per-candidate work.
8. **Measure before parallelizing.** The walker now walks in parallel
   (capped at 4 threads, bench-guarded below), accepting nondeterministic
   entry order because downstream ranking tie-breaks are order-independent.
   Apply the same bar to moving app search off the UI thread: do it only
   if a benchmark shows `rank_apps` over budget after the fixes below.

## Implemented in this pass

| Finding | Change | Where |
|---|---|---|
| Fuzzy matching allocated a `Vec<char>` + `String` per variant (~73 per query character) plus a cloned-String dedupe set | Variants are generated into one reused byte buffer and looked up directly; dedupe is by token id (`HashSet<u32>`, only on hits); substituting a char with itself is skipped. Standalone `-O` micro-benchmark: 338–678 µs/word (old, incl. clone-dedupe) → 70–102 µs/word (new, incl. a heavier dedupe than production) | `pirsa-search`: `for_each_ascii_variant`, `score_fuzzy` |
| Non-ASCII fuzzy allocated two `Vec<char>` per vocabulary token | Query chars collected once; one-edit check is iterator-based with zero allocation | `pirsa-search`: `within_one_edit` |
| Exact/fuzzy/prefix results fully sorted then truncated | `select_nth_unstable_by` top-K, then sort survivors only (same comparator, same semantics) | `pirsa-search::search_with_cancel`, `pirsa-core::rank_apps` (incl. empty-query path, now single frecency pass per app) |
| `TextIndex::remove` scanned posting lists per token (quadratic folder deletes) | Lazy removal: slot generation bump invalidates stale postings; postings store `(slot, generation)`; snapshot compaction rebuilds cleanly | `pirsa-search`: `remove`, `is_live` |
| Tokens allocated twice (map key + vector copy) | `Arc<str>` shared between `tokens` and `token_ids` | `pirsa-search::TextIndex` |
| Needle lowercased twice (caller + index) | Borrowed needle when already lowercase (`Cow`) | `pirsa-search::search_with_cancel` |
| File ranking allocated `name.to_lowercase()` per candidate per keystroke | Slot-aligned lowercase cache built at insert time, cleared on remove | `pirsa-index::Snapshot::names_lower`, `search_with_cancel` |
| File ranking computed frecency + cloned `Arc<str>` id for candidates that could not enter the heap | Admissible prune vs heap minimum using `boost_points(1.0)` as the max boost; zero-launch fast path in `frecency::raw` (semantics-identical, `ln(1)=0`) | `pirsa-index::search_with_cancel`, `pirsa-rank::frecency::raw` |
| 40 ms debounce never coalesced (cancel token registered only after the sleep); cancellation absent inside text search | `Launcher.file_search_cancel` token created synchronously in `search_files`, checked after the sleep, passed through `IndexHandle::search_with_token` into `TextIndex::search_with_cancel`; blocking-pool closure re-checks before taking locks | `src/app/files.rs`, `pirsa-index::{service,search}` |
| Shell polled every 40 ms forever (idle wakeups + up to 40 ms hotkey latency); `subscribe()` was dead code | Shell task awaits the activation `Notify`; `shell::request` calls `wake_waiters()`; 5 s safety poke retained | `pirsa-gpui::shell`, `pirsa-activation::{requests,lib}` |
| App search hashed every app name per keystroke under a global lock held across the search | Cache key is now (generation, len, slice ptr, sampled ids); the `Arc<AppSearch>` is cloned out and the lock released before searching. `rank_apps` takes the caller's scan generation | `pirsa-core::search`, `src/app/results.rs` |
| Walker re-checked all ancestors × all rules per entry; `now_secs()` syscall per file | `filter_entry` checks only the entry's own name (parents are pruned by the walker); full ancestor check once for the root and for watcher events; one timestamp per walk | `pirsa-fs::walker::{is_self_excluded,walk_one}` |
| Store compaction deep-cloned every entry/string and built whole-file byte vectors; journal inserts cloned entries again | Borrowed serialize views + streaming `serialize_into` to temp file; journal records carry `Arc<EntryMeta>` (byte-identical encoding, existing tests round-trip) | `pirsa-store::{lib}` (`EntriesRef`, `write_bincode_atomic`, `JournalRecord::Insert`) |
| `EntryMeta::from_path` built the item id via three intermediate allocations | One-pass `file_item_id_from_display` in `pirsa-rank::ids` (single allocation, slash+case inline), equivalence-tested vs `file_item_id(path_key)` | `pirsa-rank::ids`, `pirsa-store::EntryMeta::from_path` |
| Launches/opens ran blocking `ShellExecuteW` directly in async futures | `spawn_blocking` (matching the existing folder-picker pattern), join failure mapped to a typed `PlatformError` | `src/app/{results,files}.rs` |
| First font scan + custom-font reads blocked the UI thread | Background prewarm thread at startup; `load_font` reads via `spawn_blocking`, only bytes cross to the text system | `pirsa-gpui::{shell,lib}` |
| Startup parsed `settings.toml` twice (settings + scope) | `pirsa_config::load_settings_and_scope` parses once; `Launcher::boot_with_scope` accepts the already-loaded scope | `pirsa-config::config`, `src/app.rs`, `pirsa-gpui::{main,shell}` |
| Settings usage list cloned every id then sorted all rows to show 10 | Borrowed rows + `select_nth_unstable_by` top-K (both `apply_usage_rows` and `top_usage_ids`) | `src/app/settings.rs` |
| Input sync allocated a `String` just to compare with the current query | Borrowed `&str` comparison (`&*value()`), allocate only on change | `pirsa-gpui::{lib,settings/mod}` |
| `app_row` took an owned font-name `String` rebuilt per row per frame | `&'static str` (font names are static by design) | `pirsa-gpui::{rows,lib}` |
| `is_noise_name` re-split every noise phrase per app scanned | Noise phrases are compile-time `&[&str]` slices | `pirsa-config::util` |
| Queued stale searches still occupied the blocking pool even when superseded at dispatch time | Latest-only mailbox: on receipt, drain already-queued commands (`try_recv`); superseded searches reply empty immediately, non-search commands defer in order, no latency added when idle | `pirsa-index::service::drain_latest_search` (+ unit test) |
| Single-threaded filesystem walk dominated full-scan time on large trees | Parallel walk (`build_parallel`, 4 threads) with per-thread buffers merged once on `Drop`; self-exclusion pruning verified under parallel traversal; entry order nondeterministic by design (ranking tie-breaks are order-independent) | `pirsa-fs::walker::{walk_one,CollectVisitor}` (+ tests: exact-once collection over 204 entries, excluded root) |
| Every launch journal append fsync'd synchronously in the index command loop | Usage rows coalesce in the service loop: flush at 64 rows, before usage-mutating commands (`ResetUsage`/`Rebuild`/`ApplyPaths`), on shutdown, or after a 250 ms idle window; one append+sync per flush. In-memory ranking unaffected; ≤250 ms of launch history is the accepted crash-loss window | `pirsa-index::service::{flush_usage,run}` (+ shutdown-persistence test) |
| No benchmarks existed to guard any of the above | Criterion benches (dev-only): text-index search shapes, 50k snapshot search, walker throughput (see Benchmarks) | `crates/{search,index,fs}/benches/` |

New tests added with the above: cancelled text search returns nothing;
never-launched frecency is exactly zero; display-based item ids equal
path-based item ids (incl. trailing separators). All pre-existing tests
pass unchanged, including store reopen/journal round-trips against files
written by the new serializer.

## Deferred performance items

Skipped by explicit decision in the deferred-items pass (recorded so
the reasoning is not re-litigated without new evidence):

- **SymSpell-style deletion index** — skipped. The buffer-based variant
  generator already removed the allocation explosion; a deletion index
  trades tens of MB of extra vocabulary memory on large file indexes
  for fewer query lookups. The snapshot no-match bench (~137 µs at 50k,
  dominated by variant generation) is the figure to beat if revisited.
- **Bounding exact/fuzzy accumulation mid-scan** — skipped. Truncating
  posting expansion by insertion order changes which candidates survive
  for common tokens before frecency ranking. Current worst cases are
  quantified by the common-token benches below instead.
- **Streaming full scans in chunks** — skipped. `scan_entries` still
  collects all entries before `replace_entries`; borrowed serialization
  removed the deep-clone cost, and chunked replace would change crash
  semantics (partial DB + rescan flag) for a modest peak-memory saving.
- **FxHash maps / `BTreeMap` store** — skipped (neither). Avoids a new
  dependency and the store's log-n insert cost; revisit only with bench
  evidence from the harness below.

Implemented from the original deferred list in that pass: latest-only
mailbox (`try_recv` coalescing), parallel walker (4 threads), and
usage-fsync coalescing (250 ms / 64-row batches) — see the table above.

## Benchmarks

Criterion benches (dev-dependency only; binary unaffected):

- `crates/search/benches/text_index.rs` — 20k synthetic entries: exact,
  prefix, fuzzy-deletion, fuzzy-transposed, common-token (`txt` with a
  2,400 candidate cap), multiword.
- `crates/index/benches/snapshot_search.rs` — 50k-entry snapshot with a
  24-result limit: exact, common-token, fuzzy, no-match.
- `crates/fs/benches/walker.rs` — 5,020-entry temp tree; asserts the
  walk actually visits every entry before timing (the default scope
  excludes `%LOCALAPPDATA%`, where temp trees live).

Run e.g. `cargo bench -p pirsa-search --bench text_index`. For quick
checks append `-- --sample-size 20 --warm-up-time 1 --measurement-time 2`.

First recorded baselines (reduced sampling on the dev machine;
indicative only, re-measure before quoting):

- `text_index/common_token` ~773 µs; `text_index/multiword` ~408 µs;
  `text_index/fuzzy_transposed` ~100 µs (20k entries).
- `snapshot_search/exact` ~1.27 ms; `common_token` ~3.36 ms;
  `fuzzy` ~1.39 ms; `no_match` ~137 µs (50k entries, benchmark limit 24).
- `walker/walk_5k_files` ~14.5 ms for 5,020 entries (parallel, 4 threads).

Candidate next benches when a change needs them: `rank_apps` at ~300
apps, and a ~50k-file walker tree for the parallel scaling curve.

## Code-quality guidelines

Correctness hazards found in audit, in priority order. Items 1–13 below
were implemented in the code-quality pass that landed with this update;
the text is kept as the record of the hazard and the fix. Explicitly
deferred remnants are called out at the end.

Implemented in the code-quality pass:

- **Single Launcher ownership (item 1):** settings actions forward to the
  attached main `LauncherView` (`apply_settings_action`); rendering reads
  a per-render `SettingsSnapshot` from it. The settings-local launcher is
  now only a fallback for tests/previews, seeded in production with the
  live index handles (`file_index`/`usage` Arcs) by the shell. Covered by
  `settings_actions_forward_to_the_attached_launcher`.
- **Panic strategy (item 2):** release switched to `panic = "unwind"` so
  the scan/hotkey `catch_unwind` guards are real and Tokio task panics
  become logged failures in the shared executor instead of `expect()`.
  Measured cost: release binary ~21 MB → ~31 MB (unwind tables across
  the GPUI graph). Startup `expect`s that remain (text-system runtime,
  built-in default binding after fallback) are invariants by construction.
- **Corrupt config repair (item 3):** unparseable `settings.toml` is
  backed up to `settings.bad-<ts>-<pid>.toml` and repaired on next save;
  present-but-invalid font/theme/binding values are logged.
- **Store/service degradation (item 4):** corrupt or missing entry
  snapshots are logged and force `index_complete=0` (rescan) instead of
  silently reporting an empty ready index; usage snapshots are discarded
  loudly on format mismatch (and only kept when their format checks out);
  search/label task panics and failed usage removals are logged. Tests
  cover corrupt snapshot, torn/corrupt journal replay, and second-open
  locking. The journal-truncation path exposed a real bug: `set_len` via
  the append-mode handle is access-denied on Windows — recovery now
  truncates through a fresh write handle.
- **Hotkey queue (item 5):** pending changes are a FIFO queue (no more
  single-slot overwrite); register/rollback logic sits behind a
  `HotkeyRegistrar` trait with fake-based tests for success, rollback,
  and no-op changes.
- **Unsafe discipline (item 6):** `// SAFETY:` comments at every remaining
  unsafe block in activation/platform/index (whole-function where a block
  is the function); `window::show` returns the real `IsWindowVisible`
  result and callers mirror it; the folder-picker `CoTaskMemFree` leak on
  the conversion-error path is fixed; raw handles are `IsWindow`-checked
  at the platform boundary. (A validated `HWND` newtype has since
  landed as `ValidatedHwnd` in `pirsa-platform::window`, which now owns
  the single null/`IsWindow` check for every public entry point.)
- **One effect executor (item 7):** `EffectHost` trait + `execute_task`
  in `pirsa-gpui` serve both views; per-host `WindowCommand` mapping
  preserves the launcher-hides vs settings-closes distinction.
- **Bare constructor (item 8):** one `Launcher::bare` (+ `BareIndex`)
  behind `empty_with_scope`, `boot_with_scope`, and the test helper.
  Sub-state extraction/privatization remains deferred.
- **Deduplication (item 9):** `path_key` lives once in
  `pirsa-config::util` (rank delegates); `combined_score` in
  `pirsa-rank::matching` is used by both searches; one
  `pirsa-config::util::now_secs`; raw `SearchScope::is_excluded` and the
  char glob were deleted (compiled scope is the only implementation;
  byte-wise glob is exact for `*` on UTF-8, and the suffix matcher is
  char-boundary-guarded). Store meta keys are constants.
- **Boolean flags (item 11):** `KeyChord::new(key)` + `with_ctrl/alt/
  shift/logo` builders replace the positional bools; `IndexStatus` is a
  `phase: IndexPhase` enum (`Idle/Building/Ready/Failed`) with
  `is_building()`/`is_ready()` helpers.
- **Dead code (item 12):** calculator spans deleted (types, render
  branch, fake-span test replaced with a plain render test);
  `Calculator::new` is infallible (`calculator_failed` gone);
  `detail_search`/`name_search()` getters, `WindowId::new/get`,
  `path_is_ignored`, `store_roots`, `DriveInfo::root`,
  `DriveDetails::summary` deleted. GPUI render builders moved from
  `lib.rs` to `rows.rs`.
- **Lock policy (item 13):** `lock_recover`/`read_recover`/
  `write_recover` in `pirsa-config::util` replaced ~50 poison-recovery
  sites (ast-grep rewrites); `pirsa-store`'s propagating `Database::lock`
  is the documented exception. Ordering rationale is commented at the
  atomic statics in activation/index services.

Landed in the follow-up pass: full `ItemId` newtype migration
(`pirsa_rank::ids::ItemId(Arc<str>)` with manual `serde` delegating to
`str`, so on-disk bincode bytes are unchanged — covered by
`item_id_encoding_matches_plain_string`), a validated `ValidatedHwnd`
type in `pirsa-platform::window` (the null/`IsWindow` check now lives in
one place), `Launcher` sub-state extraction for the calculator,
clipboard, file-search, and settings-UI field groups
(`CalculatorState`/`ClipboardState`/`FileSearchState`/`SettingsUiState`),
`service.rs`/`store` module splits (`scan.rs`, `service/tests.rs`;
`model.rs`/`journal.rs`/`snapshot.rs`/`tests.rs`), `test_support`
gating behind `cfg(test)` (the GPUI integration tests carry their own
`ConfigTestGuard` in `tests/common`), removal of the `Task<M>` phantom
generic, and replacement of the `#[cfg(test)]` save guards with
explicit path injection (`Launcher::config_path`/`clipboard_path`, set
only by `empty_with_scope`).

Still deferred: extracting the remaining core `Launcher` fields
(query/mode/rows/window identity) into a sub-state — every GPUI view
reads them per frame, so that grouping is best done incrementally;
`FontChoice::custom` interning (leak is bounded by discovery); and
environment-dependent/timing-based pre-existing tests.

1. **One `Launcher`, not two.** `SettingsView` currently constructs its
   own `Launcher::empty_with_scope` (no file index, default status), so
   Settings → Maintenance (status, rebuild, reset usage) operates on an
   empty instance in the production shell wiring, while tests using a
   single `Launcher` pass. Forward settings actions to the main launcher
   view and render from a snapshot read from it, and cover the shell
   wiring with an integration test. Related: `sync_launcher` copies a
   hand-maintained field list one way — new fields silently desync.
2. **One panic strategy.** Release uses `panic = "abort"`, which makes
   the `catch_unwind` guards in the scan/hotkey workers dead code, and
   async task panics are `expect`ed in both GPUI views. Either ship
   `panic = "unwind"` (measure the size/perf cost) or delete the guards
   and convert task expects to logged failure messages. Do not leave
   both halves in place.
3. **Corrupt config must be repairable from the UI.** Load falls back to
   defaults on parse error but save re-reads and fails forever. Back up
   the corrupt file (`settings.toml.bad-<ts>`), treat parse as empty on
   save, and log per-field rejections.
4. **Fail loudly at storage boundaries.** Format-mismatched snapshots,
   unreadable usage, and panicking searches currently degrade to empty
   results indistinguishable from "no matches", and an empty snapshot
   can be marked ready. Return/log typed store errors and surface an
   index `Failed` phase; add corruption/compaction/lock tests to
   `pirsa-store` (thinnest coverage relative to risk).
5. **Single-slot async hand-offs need a queue or a busy rejection**
   (hotkey `PENDING`); extract pure decision logic behind traits so
   rollback paths are unit-testable without a real message loop.
6. **Unsafe discipline:** every `unsafe` block gets a `// SAFETY:`
   comment (currently 2 repo-wide for ~76 blocks); platform handles are
   validated newtypes, not bare `isize`; fallible Win32 wrappers return
   real results instead of unconditional `true`; `CoTaskMemFree` goes
   through an RAII guard so early returns cannot leak.
7. **No divergent duplicate executors.** The two GPUI views each
   implement `run_effect` with different variant mappings. One shared
   executor with a per-view command sink.
8. **Shrink god objects incrementally:** one shared private constructor
   for `Launcher` (three copies exist today, incl. tests), then
   sub-states and private fields. Replace the global
   `too_many_lines`/`struct_excessive_bools` allows with targeted ones
   so growth is visible.
9. **Dedupe correctness-critical formulas:** `path_key` exists in two
   crates whose agreement the fingerprint/item-id correctness depends
   on; the ranking score formula is written twice; `now_secs` four
   times; usage top-K three times. One home + equivalence tests.
10. **Typed seams over strings:** item ids (`app:`/`file:` prefixes
    parsed ad hoc), meta keys, settings selections round-tripped through
    display labels (collides for same-named local/builtin fonts), and
    key names normalized in four places. Newtypes/enums; keep on-disk
    bytes identical when refactoring.
11. **No positional booleans** (`KeyChord::new(key, ctrl, alt, shift,
    logo)`); prefer a `Modifiers` struct or builder. Replace
    `IndexStatus { ready, building }` bools with a phase enum — invalid
    states should be unrepresentable.
12. **Delete dead code instead of keeping it warm:** unused cache
    getters, never-populated calculator spans (plus their render branch
    and test-only injection), unreachable error arms, zero-caller
    wrappers. Test-only seams belong behind `#[cfg(test)]`/features,
    not silent no-op saves in production APIs.
13. **One lock-poisoning policy:** either always recover-with-log via a
    shared helper or always propagate — today both happen by file.
14. **Tests:** avoid environment-dependent assertions (real Start Menu
    contents, real font files, live drive lists) and fixed-sleep polling
    (expose completion channels); assert emitted `Effect`s instead of
    discarding them with `let _ =`. Zero-test modules worth covering:
    `platform::window` Win32 half, `activation::{instance,requests}`,
    `fs::watcher`.

What is already strong — keep it: the framework-free
`Launcher::update -> Task<Effect>` state machine with generation
counters for stale async results; off-thread `ShellExecuteW` with
comments explaining the nested message loop; below-normal-priority
index worker with off-lock snapshot swaps; watcher debounce +
index-tick gating; precompiled `CompiledScope` rules; journal +
generation + checksum + atomic-rename store design; font caching with
weight filtering; per-frame row click resolution deferred to click
time. Production `unwrap`/`expect` count is ~11, there are no
TODO/FIXME markers, and pedantic clippy + fmt + nextest is the gate.

## Dependencies & build guidelines

Resolved in the dependencies pass (decisions recorded):

- **MSRV:** kept `rust-version = "1.100.1"` everywhere (workspace
  Cargo.toml, `scripts/check.ps1` default, DESIGN.md) and added
  `clippy.toml` with the same `msrv`. No `rust-toolchain.toml` pin:
  1.100.1 is the floor, newer toolchains remain welcome.
- **CI:** none, by decision (solo project; the GPUI suite is
  Windows-only and heavyweight for hosted runners). DESIGN.md no longer
  claims a workflow or a doctest step (there are no doctests);
  `scripts/check.ps1` is the canonical gate and passes `--locked` to
  clippy, nextest, the MSRV check, and `install.ps1`'s release build.
  `cargo audit` is available via `check.ps1 -Audit` (warns and skips
  when `cargo-audit` is not installed) — run it deliberately when
  updating dependencies; it is not part of the default gate.
- **`bincode`:** migrated 1.3 → 2 (`serde` feature, standard config)
  with `FORMAT_VERSION`/`SCHEMA_VERSION` bumped to 3 and a 1 GiB read
  limit on snapshot/journal decoding. Pre-migration files fail the
  format check and are rescanned (usage rows in the old encoding are
  discarded with a log line — the accepted trade). A format-v2 meta
  test pins the rejection path.
- **Exact pins relaxed:** `gpui-kit = "0.12"`, `fend-core = "1.5"`
  (lockfile still pins exact versions for reproducible builds).
- **gpui-kit default features trimmed** (`default-features = false`,
  features `gpui-pre`/`component`/`assets`): builds and GPUI tests
  pass, but measured no Windows-target benefit — duplicate-version
  count (68) and release size (31 MB) unchanged, since `x11`/
  `web-threads` pull no Windows code. Kept as hygiene. Fontdb bumped
  0.23 → 0.24, collapsing that duplicate.
- **`release-opt`:** the profile exists in `Cargo.toml` (fat LTO,
  `codegen-units = 1`, inherited from `release`) for deliberate
  size/speed experiments; it is not the shipped build and the default
  release profile above remains the target. (An earlier note here said
  "skipped by decision; profile untouched" — that was stale.)
- **Workspace dependencies centralized:** `notify`, `tempfile`, and
  `winresource` hoisted into `[workspace.dependencies]`. Tokio's
  `macros` stays a normal dependency of `pirsa-index` (its lib uses
  `tokio::select!` and a multi-thread runtime builder; a dev-only move
  was tried and reverted).
- **Build script:** icon path derives from `CARGO_MANIFEST_DIR`;
  `winresource` is a `cfg(windows)` target build-dependency.
- **Build hygiene notes** (`cargo clean` / sccache) added to DESIGN.md.