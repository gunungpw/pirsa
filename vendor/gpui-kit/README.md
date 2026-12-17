# Vendored gpui-kit (trimmed fork — Pirsa)

Local copy of [Longbridge's gpui-kit](https://github.com/longbridge/gpui-kit)
**v1.0.0** (tag `v1.0.0`, commit
`9c586e3a6ee147841a75aed97a33dcc8f47a870f`, 2026-12-14), vendored for Pirsa
under `GPUI_VENDOR_PLAN.md` in the repository root (Phase 2, gate G0
decision D2). The GPUI engine underneath is the official
`gpui`/`gpui_platform` **0.3.0** family from
[zed-industries/gpui](https://github.com/zed-industries/gpui) (crates.io,
exact `=0.3.0` pins — same pins upstream kit 1.0 uses), not the former
`gpui-pre` snapshot packages.

## What is here

| Directory | Upstream crate | Notes |
| --- | --- | --- |
| `kit/` | `gpui-kit` 1.0.0 | Facade Pirsa imports as `gpui_kit`. |
| `base/` | `gpui-base` 1.0.0 | Unstyled primitives (input engine, Root, Scrollbar). |
| `component/` | `gpui-component` 1.0.0 | Styled components (Input/Button/Select used by Pirsa). |
| `component-macros/` | `gpui-component-macros` 1.0.0 | Proc-macros for the styled layer. |
| `assets/` | `gpui-kit-assets` 1.0.0 | Bundled Lucide icon set (trimmed in Phase 3b). |

Deliberately **not** vendored (Pirsa never used them): `gpui-shell`,
`gpui-fps`, `gpui-webview`, `story`/`story-web`, `native-http`, and all
upstream examples/tests/benches. Each vendored crate keeps its upstream
`Cargo.toml` features and `src/` unmodified in Phase 2; only the
manifests were rewritten (workspace inheritance inlined, `publish =
false`, dev/example/test targets dropped, lint tables replaced — see
below) and the directory layout flattened (`crates/<name>` → `<name>`).

## Licensing

Apache-2.0 (Longbridge). `LICENSE-APACHE` (full text) is in this
directory and in each crate that did not already carry it (`kit`,
`component-macros` — the latter's upstream file was a 20-byte path
pointer). Icons in `assets/assets/icons/` are Lucide (ISC,
`assets/LICENSE-LUCIDE`). Pirsa itself is MIT; the Apache-2.0 notices
travel with the vendored code.

## Deliberate divergences from upstream (recorded, cumulative)

1. **Manifests inlined** (Phase 2): no workspace inheritance; inter-kit
   deps are vendored paths; `gpui`/`gpui_platform` are the official
   `=0.3.0` crates.io pins with upstream's exact feature sets.
2. **`gpui-pre-macros =0.3.16` kept** (Phase 2): upstream kit uses this
   snapshot proc-macro crate on purpose — its expansions name GPUI
   through the `gpui_kit` facade, which official `gpui-macros` (emitting
   `::gpui::`) cannot do for facade-only consumers like Pirsa. The
   *engine* crates are all official.
3. **Lint/fmt exclusion + non-membership** (Phase 2, decision D6 as
   implemented): the vendored crates are **path dependencies, not
   workspace members** (root `Cargo.toml` lists them under `exclude`,
   because Cargo auto-adds in-tree path deps as members). As members,
   `cargo check --all-targets` builds their unit-test targets, which
   need their stripped upstream dev-dependencies (2,839 errors in
   gpui-base's lib test alone); as path deps they build lib-only and
   get Cargo's dependency lint cap, exactly as the registry crates did.
   Belt-and-braces: each vendored crate also carries `[lints.rust]
   warnings = "allow"` / `[lints.clippy] … = "allow"` /
   `[lints.cargo] unused_dependencies = "allow"`, `[lib] test = false`
   / `doctest = false`, and the tree is in `rustfmt.toml`'s `ignore`
   list, so Pirsa's `-D warnings` gate and formatter never gate frozen
   upstream code. Pirsa's own GPUI tests still cover every used path.
4. *(Future phases append here: `gpui-fast` removal (D4), module
   pruning (Phase 3a), asset trim (Phase 3b).)*

## Upgrading

Upstream 1.x promises semver for the kit's own API (GPUI upgrades only
in minor releases, announced). To move the vendor tree: diff upstream
`v1.0.x` → `v1.x.y` for the five crates, cherry-pick by hand, re-run
Pirsa's full gate (`scripts/check.ps1`), and update the divergences
list above. Never blind-copy over the tree — the manifest rewiring and
pruning decisions above are load-bearing.
