# Pirsa on Rune (prototype)

Experimental `rune-ui` branch scaffold: a Pirsa window built with
[Rune](https://github.com/anomalyco/rune), the GPU-rendered Rust UI
framework from the OpenCode team (Anomaly), instead of GPUI.

## What this is / is not

- **Is:** a minimal working Rune shell — window, text input,
  live filtering, clickable result rows — using Rune's
  `AppSpec` + plain `view` function model (see Rune's
  `examples/hello`), with headless `Runtime` tests and a
  `--snap` scene for agent-verifiable rendering.
- **Is not:** the port. The framework-free `pirsa` state machine
  (root crate: `Launcher`, `Message`/`Effect`/`Task`), hotkey/tray
  activation (`pirsa-activation`), settings windows, modes
  (files/calculator/clipboard), fonts, and window placement are
  **not wired in yet**. `CANDIDATES` in `src/main.rs` is stand-in
  data. `crates/gpui` stays in the workspace (still compiled by
  `--workspace`), but the default-members now build this crate
  instead of the GPUI binary, which remains named `pirsa`.

## Run / verify

```sh
cargo run -p pirsa-rune                                   # opens the window
cargo run -p pirsa-rune -- --snap pirsa-rune.png --scene demo
cargo test -p pirsa-rune                                  # headless Runtime tests
cargo check -p pirsa-rune
```

## Rune pin

Pinned to an Anomaly `dev` revision (pre-release; `dev` is never
rewritten):

- `rune` dependency: workspace `Cargo.toml` `[workspace.dependencies]`
- `[patch.crates-io]` in the workspace root: Rune forks `winit`,
  `sctk-adwaita`, `parley_engine`, `wgpu-hal`, `naga`, and
  `accesskit_*`; every entry must share one git URL and `rev` with
  the `rune` dependency or Cargo builds two copies / warns
  `Patch ... was not used`.

Current pin: `888cd328d92e44de06ba3dcda369ac1e4743d973`
(2026-12-02). To bump: read the new rev's root `Cargo.toml`
(`git show <rev>:Cargo.toml`) for the current patch list, update
`rev` everywhere together, then `cargo check` and confirm zero
"Patch not used" warnings. Upstream `dev` moves fast — expect API
churn while pre-release.

Windows note: build with the MSVC toolchain
(`x86_64-pc-windows-msvc`, this repo's default). The GNU toolchain
needs MinGW-w64 binutils for `windows-link`; see Rune's README.
