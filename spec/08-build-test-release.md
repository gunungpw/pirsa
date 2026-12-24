# RFC 0008: Build, Test, and Release

**Status:** Living specification — matches code at 0.21.0.
**Scope:** workspace/toolchain setup, profiles, the local quality gate,
test layout and rules, benchmarks, `scripts/install.ps1`, and the manual
release process visible in the repo. There is no CI (recorded decision,
§5).

## 1. Workspace and toolchain

- Workspace (`Cargo.toml`): 10 member crates under `crates/` plus the
  root `pirsa` library crate (`src/`). `default-members = ["crates/rune"]`
  so bare `cargo build` builds the shipped binary (`pirsa-rune.exe`;
  the root lib builds as its dependency). Layout:
  `crates/{calc,config,core,fs,index,platform,rank,rune,search,store}`,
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
  what makes dependency-graph rebuilds tolerable.
- `release` (shipped): thin LTO, 16 codegen units, stripped.
  `panic` is **not** set, i.e. unwind (the `catch_unwind` guards in the
  scan/hotkey workers are real; measured cost ~31 MB binary vs ~21 MB
  abort — accepted tradeoff).
- `release-opt`: fat LTO, 1 codegen unit — experiment-only, not shipped.
- `.cargo/config.toml` adds `-C target-feature=+crt-static` for
  `x86_64-pc-windows-msvc`: the release binary statically links the
  MSVC CRT (no `VCRUNTIME140.dll`/UCRT dependency).
- `crates/rune/build.rs` embeds icon + version resources via
  `winresource` (Windows-only build dependency; icon path derives from
  `CARGO_MANIFEST_DIR`).
- `pirsa-rune` depends on Rune pinned by git rev in
  `[workspace.dependencies]`, with `[patch.crates-io]` forks (`winit`,
  `wgpu-hal`, `naga`, `parley_engine`, `accesskit_*`, …) sharing that
  one URL+rev — every patch entry must move together on a bump (see
  `crates/rune/README.md` "Rune pin"). Duplicate major versions in the
  tree are forced by upstream pins/forks, not Pirsa's manifests.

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
`cargo +1.100.1 check` if that toolchain is present.

Nextest config (`.config/nextest.toml`): `fail-fast = false` (show all
failures), `slow-timeout = 120s` terminating after 2 periods.
Install nextest itself via `cargo install cargo-nextest --locked`.

## 4. Test layout and rules

- **Suite:** ~268 tests (`cargo nextest run --workspace`), unit tests
  per crate (heaviest: `src/app/tests.rs` state-machine tests,
  `crates/store/src/tests.rs`, `crates/config/...`) plus headless Rune
  Runtime tests in `crates/rune/src/{main,activation}.rs`.
- **No doctests exist** — nextest is the whole suite; never run
  `--doc`.
- **GUI tests are headless only:** Rune shell tests run on the
  headless Runtime without opening windows. Never launch the app,
  drive real windows, use UI automation, or screenshot-test
  (`--snap` scenes are manual visual checks, not tests).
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
  (`src/app/tests.rs`), `temp_db` (`crates/store/src/tests.rs`);
  `crates/fs/src/watcher.rs` tests failed-root reporting with tempdirs.

## 5. CI decision

No GitHub Actions workflow exists (`.github/` absent). Rationale
recorded decision: solo project, Windows-only
heavyweight GUI suite unsuitable for hosted runners. Revisit only if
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
  2026-12-24 (rustc 1.102.0-nightly, Windows NT 10.0.26300.0, Criterion
  defaults): empty query median 19.6 µs, exact word median 624.7 µs,
  fuzzy median 634.8 µs per keystroke; budget ≤ 2 ms.

Run `scripts/bench.ps1` for the full baseline (rank_apps, text_index,
snapshot_search) or `scripts/bench.ps1 -Quick` for reduced sampling;
individual benches also run via
`cargo bench -p pirsa-search --bench text_index`.
Benches compile under `--all-targets` (clippy gate covers bit-rot) but
timings are not asserted anywhere.

Recorded baseline medians (2026-12-24, same environment as above):

| Bench | Median |
|---|---:|
| `rank_apps/empty_query` | 19.6 µs |
| `rank_apps/exact_word` | 624.7 µs |
| `rank_apps/fuzzy` | 634.8 µs |
| `text_index/exact` | 95.1 µs |
| `text_index/prefix` | 89.8 µs |
| `text_index/fuzzy_deletion` | 150.9 µs |
| `text_index/fuzzy_transposed` | 64.8 µs |
| `text_index/common_token` | 517.1 µs |
| `text_index/multiword` | 385.5 µs |
| `snapshot_search/exact` | 1.390 ms |
| `snapshot_search/common_token` | 3.046 ms |
| `snapshot_search/fuzzy` | 1.616 ms |
| `snapshot_search/no_match` | 175.1 µs |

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

- `target/` grows to tens of GB with the dependency graph — `cargo clean`
  when disk pressure matters, or set `RUSTC_WRAPPER=sccache` to share
  the dependency cache across checkouts.
- Release binary is a Windows GUI-subsystem exe: maintenance CLI
  commands need a waiting shell (`Start-Process -NoNewWindow -Wait`)
  from PowerShell, and index/usage commands require Pirsa to be closed
  (the store writer lock; root edits take effect on next start).
  (RFC 0001 §1, RFC 0003 §3.3.)
