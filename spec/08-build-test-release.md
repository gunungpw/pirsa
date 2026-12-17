# RFC 0008: Build, Test, and Release

**Status:** Living specification — matches code at 0.20.0 + Unreleased.
**Scope:** workspace/toolchain setup, profiles, the local quality gate,
test layout and rules, benchmarks, `scripts/install.ps1`, and the manual
release process visible in the repo. There is no CI (recorded decision,
§5).

## 1. Workspace and toolchain

- Workspace (`Cargo.toml`): 11 member crates under `crates/` plus the
  root `pirsa` library crate (`src/`). `default-members = [".", "crates/gpui"]`
  so bare `cargo build` builds the library + shipped binary. Layout:
  `crates/{activation,calc,config,core,fs,gpui,index,platform,rank,search,store}`,
  `src/{lib.rs,cli.rs,app.rs,app/*.rs}` (state machine, RFC 0001),
  `scripts/{check,install,make-icon}.ps1`, `assets/` (icons/SVGs),
  `spec/` (this series), `PLAN.md` (backlog).
- `rust-version = "1.100.1"` (workspace package), edition 2024,
  resolver 3. `clippy.toml` carries the same MSRV; there is **no**
  `rust-toolchain.toml` pin (newer toolchains welcome; the MSRV check
  is opt-in, §3).
- Workspace lints (`Cargo.toml:25-45`): pedantic clippy at `warn`
  (the gate runs it with `-D warnings`), `missing_debug_implementations`
  and `unsafe_op_in_unsafe_fn` at warn, plus a small explicit allow-list
  (cast lints, wildcard imports, errors/panics docs, etc. — extend
  sparingly; every allow should carry a reason, cf. `KeyChord` in
  RFC 0006 §3.2).

## 2. Profiles and binary properties

- `dev`: `debug = "line-tables-only"`, incremental; dependencies build
  with `debug = false` (backtrace function names still kept) — this is
  what makes GPUI-graph rebuilds tolerable.
- `release` (shipped): thin LTO, 16 codegen units, stripped.
  `panic` is **not** set, i.e. unwind (the `catch_unwind` guards in the
  scan/hotkey workers are real; measured cost ~31 MB binary vs ~21 MB
  abort — accepted tradeoff).
- `release-opt`: fat LTO, 1 codegen unit — experiment-only, not shipped.
- `.cargo/config.toml` adds `-C target-feature=+crt-static` for
  `x86_64-pc-windows-msvc`: the release binary statically links the
  MSVC CRT (no `VCRUNTIME140.dll`/UCRT dependency).
- `crates/gpui/build.rs` embeds icon + version resources via
  `winresource` (Windows-only build dependency; icon path derives from
  `CARGO_MANIFEST_DIR`).
- `gpui-kit` 1.0.0 is consumed with `default-features = false` +
  `gpui-pre`, `component`, `assets` only, from the trimmed vendored
  copy at `vendor/gpui-kit/` (path dependencies, deliberately not
  workspace members — see that directory's README for provenance,
  divergences, and the modules-present map). The vendored tree is
  pruned to Pirsa's used surface: ~59 component/base modules,
  `gpui-fast`/speech/syntect/tree-sitter/decimal/inspector/profiler/
  driver features, `rust-i18n`, and 1,808 of 1,830 bundled icons are
  removed (Phase 3a/3b in `GPUI_VENDOR_PLAN.md`). Since 1.0 the
  `gpui-pre` feature selects the official Zed GPUI 0.3.0 crates
  (`gpui`, `gpui_platform`, pinned `=0.3.0`) instead of the former
  `gpui-pre` snapshot packages; the kit's proc-macros still come from
  `gpui-pre-macros` 0.3.16 (kept deliberately: its expansions name
  GPUI through the kit facade). Pirsa's own source needed no changes
  for the switch, the vendoring, or the pruning.
  Duplicate major versions in the tree are forced by upstream pins, not
  Pirsa's manifests: `windows-sys` 0.61 (via the `windows` 0.62
  bindings) and 0.101 (via vendored base's smol/polling chain);
  `bitflags` 1 (via `lsp-types`' `fluent-uri`) + 2 (via `gpui`);
  `syn` 2+3, `getrandom` 0.3+0.4, `rand` 0.8/0.9/0.10, `thiserror`
  1+2, `jiff` 0.2+1 and friends from the GPUI/kit proc-macro and
  test-support ecosystems. (The former `toml` 0.8 via `rust-i18n` and
  `itertools` 0.11 duplicates disappeared with the Phase 3a pruning.)
  Pirsa's own `notify` is on 9.x to match gpui-component's pin, so the
  watcher stack exists once.

## 3. The quality gate (`scripts/check.ps1`)

The canonical pre-commit check — there is no CI (see §5):

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo nextest run --workspace --locked`

Options: `-Audit` runs `cargo audit` (installed on the dev machine as
`cargo-audit` 0.23.0; a deliberate release-time run is part of the
release checklist even though it is not in the default gate); the last
run reported 0 vulnerabilities and 9 non-fatal warnings (6 unmaintained
crates — `bincode` 2.0.1, `paste`, `ttf-parser`, `zbus_names`,
`zvariant`, `zvariant_derive` — and yanked `serde`/`serde_core`/
`serde_derive` 1.0.229). `-Msrv` additionally runs
`cargo +1.100.1 check` if that toolchain is present. Run
`cargo check --workspace --all-targets` (not `-p pirsa-gpui --lib`)
before nextest: nextest enables gpui-kit's `test-support` feature, and
checking without it flips feature unification and rebuilds the whole
GPUI stack.

Nextest config (`.config/nextest.toml`): `fail-fast = false` (show all
failures), `slow-timeout = 120s` terminating after 2 periods.
Install nextest itself via `cargo install cargo-nextest --locked`.

## 4. Test layout and rules

- **Suite:** ~317 tests (`cargo nextest run --workspace`), unit tests
  per crate (heaviest: `src/app/tests.rs` state-machine tests,
  `crates/store/src/tests.rs`, `crates/config/...`) plus headless GPUI
  integration tests in `crates/gpui/tests/` (`gpui_launcher.rs`,
  `gpui_settings.rs`, fixtures in `tests/common/mod.rs`).
- **No doctests exist** — nextest is the whole suite; never run
  `--doc`.
- **GUI tests are headless only:** use gpui-kit's `TestAppContext`
  (`open_window`, `window.press/render_frame/simulate_next_frame`,
  `cx.run_until_parked()`). Never launch the app, drive real windows,
  use UI automation, or screenshot-test.
- **Test data isolation:** tests must never touch the installed app's
  real data — explicit temp paths via `empty_with_scope`/
  `set_test_config_path` + `ConfigTestGuard` (RFC 0006 §4).
- **Determinism:** no fixed-sleep polling (paused Tokio time in index
  service tests; `simulate_next_frame` loops for animations); the few
  real-environment checks (host Start Menu, host font directory) are
  `#[ignore]`d with stated reasons (`crates/platform/src/apps.rs:371`,
  `local_fonts.rs:242,261`). Bounded retry loops for Windows AV access
  denials in store tests are the sanctioned exception
  (`crates/store/src/tests.rs:158-195`).
- Helpers worth knowing: `launcher_with_results`/`launcher_with_apps`
  (`src/app/tests.rs`, `crates/gpui/tests/gpui_launcher.rs`),
  `settle_scroll` (`crates/gpui/src/lib.rs` tests), `temp_db`
  (`crates/store/src/tests.rs`), `FakeRegistrar`
  (`crates/activation/src/hotkey.rs:429` — the pattern for testing
  platform protocols without a message loop). `crates/activation/src/instance.rs`
  tests use pid-unique `Local\` mutex/event names via `claim_named`/
  `create_event`/`signal_event`; `crates/fs/src/watcher.rs` tests
  failed-root reporting with tempdirs.

## 5. CI decision

No GitHub Actions workflow exists (`.github/` absent). Rationale
recorded decision: solo project, Windows-only
heavyweight GPUI suite unsuitable for hosted runners. Revisit only if
contributors appear; the gate command above is what CI would run.

## 6. Benchmarks

Criterion, dev-dependency only (shipped binary unaffected), `harness =
false` per crate:

- `crates/search/benches/text_index.rs` — 20k entries: exact, prefix,
  fuzzy, common-token, multiword.
- `crates/index/benches/snapshot_search.rs` — 50k snapshot, limit 24.
- `crates/fs/benches/walker.rs` — 5,020-entry temp tree.
- `crates/core/benches/rank_apps.rs` — 300 apps, cold generation per
  iteration (UI-thread budget question, RFC 0002 §6). Baseline recorded
  2026-12-17 (reduced sampling, dev machine): empty query ≈ 20.8 µs,
  exact word ≈ 730 µs, fuzzy ≈ 766 µs per keystroke; budget ≤ 2 ms.

Run e.g. `cargo bench -p pirsa-search --bench text_index`; quick
checks append `-- --sample-size 20 --warm-up-time 1 --measurement-time 2`.
Benches compile under `--all-targets` (clippy gate covers bit-rot) but
timings are not asserted anywhere.

## 7. Install script (`scripts/install.ps1`)

Per-user installer; `-Dev` installs a debug-profile build for faster
test cycles, `-Startup` adds a startup shortcut, `-NoLaunch` skips
launching. Properties that matter:

- **Refuses elevated shells** (different `%LOCALAPPDATA%` ⇒ different
  settings/index ⇒ “settings appear reset”).
- **Builds first, touches nothing until the build succeeds**, then asks
  a running instance to quit via the named quit event
  (`Local\Pirsa.Quit.v1`, RFC 0004 §4.2), copies `pirsa.exe` to
  `%LOCALAPPDATA%\Programs\Pirsa`, and creates Start Menu (+ optional
  startup) shortcuts via `WScript.Shell`.
- **Never creates/edits/deletes `%LOCALAPPDATA%\Pirsa`** — user data
  (settings, histories, index, icons-era leftovers) survives reinstall.

## 8. Versioning and release process (as observed in-repo)

- Single version source: `[workspace.package] version` in the root
  `Cargo.toml` (workspace-inherited by every crate). `Cargo.lock`
  follows automatically.
- `CHANGELOG.md` follows Keep-a-Changelog with an `## [Unreleased]`
  section at the top; releases are titled per-version sections
  (`## [0.20.0] - 2026-12-16`). Feature/fix commits land directly on
  `main`; release commits read `Release X.Y.Z: <summary>` in git log.
- No tag automation, signing, or hosted release pipeline exists in the
  tree; distribution is `scripts/install.ps1` (locally built) —
  matching the “one executable, no installer service” constraint
  (spec/README §1 goals).
- A release therefore consists of: bump workspace version → move
  Unreleased entries into a dated section → `scripts/check.ps1` →
  build/install via `scripts/install.ps1`. (The maintainer's own
  version-bump skill automates file sync; this RFC records only the
  repo-visible steps.)

## 9. Build hygiene

- `target/` grows to tens of GB with the GPUI graph — `cargo clean`
  when disk pressure matters, or set `RUSTC_WRAPPER=sccache` to share
  the dependency cache across checkouts.
- Release binary is a Windows GUI-subsystem exe: maintenance CLI
  commands need a waiting shell (`Start-Process -NoNewWindow -Wait`)
  from PowerShell, and index/usage commands require Pirsa to be closed
  (the store writer lock; root edits take effect on next start).
  (RFC 0001 §1, RFC 0003 §3.3.)
