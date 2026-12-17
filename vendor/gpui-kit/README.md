# Vendored gpui-kit (trimmed fork — Pirsa)

Local copy of [Longbridge's gpui-kit](https://github.com/longbridge/gpui-kit)
**v1.0.0** (tag `v1.0.0`, commit
`9c586e3a6ee147841a75aed97a33dcc8f47a870f`, 2026-12-14), vendored for Pirsa
(followed an approved migration plan; the phase-by-phase record is in
git history). The GPUI engine underneath is the official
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
4. **`gpui-fast` deleted** (Phase 3a, decision D4): the dual-backend
   feature, its optional deps, and the `extern crate gpui_fast as gpui`
   shims are gone from all crates. Dormant `cfg(feature = "gpui-fast")`
   branches remain in sources but are never compiled (the feature no
   longer exists).
5. **Module pruning** (Phase 3a): ~127k LOC removed by compiler-guided
   batches. Component went 255 → 99 `.rs` files (141,681 → 48,891 LOC);
   base 227 → 148 files (177,054 → 130,103 LOC). Kept-module surgery
   that came with it: Button/Toggle tooltip support excised, Theme
   notification/sheet fields removed, component Root plugin and
   `window_ext` deleted, input focused-input registry no-opped,
   native-menu fallback and context-menu root hooks removed,
   `render_markdown` returns plain text instead of `TextView`,
   `progress_circle` imports `gpui_base::plot::shape` directly, and
   base `plot` trimmed to `shape::Arc` + `PlotMotion` (chart stack and
   `Arc::paint_cached` excised).
6. **Features deleted** (Phase 3a): `speech`, `syntect`, `tree-sitter*`,
   `decimal`, `inspector`, `profiler`, `driver` — definitions and their
   optional deps (cpal, objc2-speech, syntect/two-face, tree-sitter
   grammars, rust_decimal) removed from the manifests.
7. **`rust-i18n` deleted** (Phase 3a): the 26 remaining `t!()` sites in
   kept modules now use their English literals; `locale()`/
   `set_locale()`, the `i18n!` invocation, and `locales/` are gone.
   (This also removed the `toml` 0.8 duplicate from the lock.)
8. **Bundled assets trimmed** (Phase 3b): `assets/assets/icons/` keeps
   only the 22 SVGs referenced by kept code (enumerated by grepping
   `IconName::` and `icons/…` paths across the pruned tree) —
   asterisk, case-sensitive, check, chevron-down/left/right, close,
   copy, delete, external-link, eye, eye-off, file, github, inbox,
   loader, minus, plus, replace, search, whole-word, plus arrow-up
   (referenced by component icon tests via `include_bytes!`).
   `default-icons.txt` was trimmed to the same 22 (107 → 22), so the
   generated `IconName` catalog, the component compatibility enum,
   and the `Assets` bundle all contain exactly those. Pirsa's own
   icons were never part of this set (they are `Icon::data` bytes from
   Pirsa's `assets/material/`). Two test-only fake paths
   (`icons/replacement.svg`, `icons/gutter-icon.svg`) never were files
   upstream and are not missed. 1,808 SVGs deleted.

## Modules present after pruning (Phase 3a actuals)

Measured 2026-12-17 (same counting method as the Phase 2 baseline):
vendor total 505 → 269 `.rs` files, ~296k → ~169k LOC, 12.67 → 7.69 MB;
`cargo tree -p pirsa-gpui` unique packages 561 → 527; `Cargo.lock`
8,478 → 7,592 lines. Remaining duplicate majors are upstream-forced
only: `bitflags` 1+2, `getrandom` 0.3+0.4, `syn` 2+3,
`windows-sys` 0.61+0.101.

- **component** (28 modules): the Pirsa-used seeds (`input`, `button`,
  `select`, `searchable_list`, `theme`, `icon`, `index_path`) plus what
  they provably pull in (`list`, `popover`, `menu`, `native_menu`,
  `scroll`, `highlighter`, `label`, `touch_selection`, `virtual_list`,
  `progress`, `separator`, `kbd`, `skeleton`, `spinner`, `styled`,
  `sizing`, `beyond_window`, `component_traits`, `element_ext`,
  `global_state`, `window_border` deleted).
- **base** (48 modules): the input/text engine core (`input`, `text`,
  `text_selection`, `text_boundary`, `undo_history`, `theme`,
  `theme_tokens`…) plus
  `root`, `scrollbar`, `button`, `toggle`, `toggle_group`, `select`,
  `popover`, `popup`, `positioner`, `motion`, `animation`, `plot`
  (arc only), `virtual_list`, `number_input`, `otp_input`,
  `auto_scroll`, `scroll_bounce`, `scrollable_mask`, `overscroll`, and
  the small infra modules (`geometry`, `styled`, `event`, `measure`,
  `observe`, `focus_trap`, `reveal_tab_focus`, `layout_direction`,
  `reduce_motion`, `state_style`, `global_state`, `component_traits`,
  `actions`, `async_util`, `a11y_disabled`, `element_ext`,
  `index_path`, `list_settings`, `theme_tokens`, `touch_selection`,
  `beyond_window`, `progress`, `test_support`).

## Upgrading

Upstream 1.x promises semver for the kit's own API (GPUI upgrades only
in minor releases, announced). To move the vendor tree: diff upstream
`v1.0.x` → `v1.x.y` for the five crates, cherry-pick by hand, re-run
Pirsa's full gate (`scripts/check.ps1`), and update the divergences
list above. Never blind-copy over the tree — the manifest rewiring and
pruning decisions above are load-bearing.
