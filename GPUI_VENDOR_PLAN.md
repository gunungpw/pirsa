# Plan: Vendor a trimmed gpui-kit on upstream Zed GPUI

**Status:** Proposal — no code changed. Awaiting approval of §8 decisions.
**Date:** 2026-12-17. **Scope:** `crates/gpui` dependency setup only; no UI or
behavior changes intended.

**Goal (as given):**

1. Vendor gpui-kit locally in Pirsa.
2. Trim the vendored copy to only what Pirsa actually uses.
3. Base it on the official upstream GPUI from Zed, not a forked/vendored GPUI
   copy. "Vendor gpui-kit" = keep a minimal local copy of only the gpui-kit
   parts Pirsa needs, re-based onto upstream GPUI.

**Headline findings (details in §2–§3):**

- The timing is unusually favorable. Official GPUI left the Zed monorepo on
  2026-12-09: it now lives at `zed-industries/gpui` and is published on
  crates.io as a coordinated `=0.3.0` family (`gpui`, `gpui_platform`, …,
  Apache-2.0). Seven days later (2026-12-14) gpui-kit 1.0.0 switched its
  default backend from the `gpui-pre` snapshots to those official crates.
- Pirsa's current engine (`gpui-pre 0.3.16`) is an *unmodified snapshot* of
  Zed at `344bcda` (its own Cargo metadata says so), and it is ~99.5%
  line-identical to official `gpui 0.3.0`. The engine switch is therefore
  mostly a rename, not a port.
- Pirsa uses a narrow slice of gpui-kit: one text input, buttons, one
  dropdown select, one icon helper, theme fields, a scrollbar, a window
  root, and test helpers. Everything else — 59+ component modules, the
  `gpui-fast` backend, tree-sitter/syntect/speech — is already feature-off
  or compiled-but-unused.
- The expensive part of any trim is the text-input engine: Pirsa's `Input`
  is gpui-base's full editor (IME, selection, undo, LSP hooks). Keeping it
  (Tier I) is safe but keeps ~120k LOC of base; replacing it with a minimal
  local single-line input (Tier II) is the only way to make the vendored
  tree truly small, and IME handling is its crux risk. This is decision D3.

---

## 1. Baseline measurements (before)

Recorded on this machine, 2026-12-17, at HEAD `a47e893`:

| Metric | Value |
| --- | --- |
| `cargo tree -p pirsa-gpui --locked \| sort -u \| wc -l` | 561 unique packages |
| `cargo tree -p pirsa-gpui --locked \| wc -l` | 1,067 lines |
| `gpui*` packages in `Cargo.lock` | 36 |
| `Cargo.lock` lines | 8,485 |
| Release binary (`target/release/pirsa.exe`) | 33.7 MB |
| Test suite | 317 passed, 3 skipped (`cargo nextest run --workspace --locked`) |

Phase 0 re-records these on the implementation branch; every later phase
re-measures against them. Note the 561-count includes target-gated and
dev-resolved packages; it is a trend metric, not a precise compiled-set
count. The honest wins from this work are compile time, audit surface, and
dependency-count — dead code is already linker-eliminated, so binary size
should barely move (and must not regress beyond noise).

**Phase 0 re-measurement (2026-12-17, branch `gpui-vendor`, HEAD
`a47e893`):** all five metrics reproduced exactly (561 unique packages,
1,067 tree lines, 8,485 lock lines, 36 `gpui*` lock packages,
33,674,752-byte release exe built earlier the same day). Toolchain facts:
active/default toolchain is nightly `1.102.0-nightly (2026-12-05)`;
the declared MSRV toolchain `1.100.1` **is installed** (the `-Msrv`
gate leg can run); `cargo-nextest 0.9.152` and `cargo-audit 0.23.0`
are present. Gate at HEAD: `cargo check --workspace --all-targets
--locked` clean, then `scripts/check.ps1` — fmt/clippy clean, **317
passed, 3 skipped**. Windows-manifest mechanism confirmed unchanged
between gpui-pre and official GPUI: the engine's `build.rs` embeds its
manifest via `embed-resource` (`windows-manifest` feature, in `gpui`
defaults), coexisting with Pirsa's `crates/gpui/build.rs` (`winresource`
icon/version) — the current build links, and Phase 1 must preserve
exactly this feature selection.

## 2. Current state

### 2.1 How Pirsa obtains GPUI/gpui-kit today

- Root `Cargo.toml:63`:
  `gpui-kit = { version = "0.13", default-features = false, features = ["gpui-pre", "component", "assets"] }`
- `crates/gpui/Cargo.toml:25` consumes it workspace-wide;
  `:30` adds `test-support` for dev/tests. `cargo tree -i gpui-kit`
  confirms `pirsa-gpui` is the *only* consumer in the workspace.
- No other crate imports GPUI at all. All GPUI/gpui-kit usage is inside
  `crates/gpui/src/**` (10 source files) and `crates/gpui/tests/**`
  (3 files). The state machine in `src/app/**` is GPUI-free — the
  migration cannot leak across that boundary if we keep it that way.
- `gpui-fast` is **not** enabled. The engine is `gpui-pre 0.3.16`:
  Longbridge's republished snapshot of Zed's `crates/gpui` at rev
  `344bcda06a42124147911e689684d48a8853ef6b` (metadata in the crate's
  Cargo.toml: `zed-version = "0.2.2"`; the one deliberate change vs
  upstream is crate-relative macro paths so the `actions!` derive
  resolves through the `gpui_kit` facade).
- Feature trims already applied at the dependency edge: no
  tree-sitter/syntect/speech/decimal/inspector/profiler, no
  `x11`/`web-threads` (both inert on Windows anyway).

The 0.13.0 facade (`crates.io/src/gpui-kit-0.13.0`) is a thin re-export:
`gpui_kit::*` = the GPUI core crate, `gpui_kit::base` = `gpui-base`,
`gpui_kit::component` = `gpui-component`, `gpui_kit::assets` =
`gpui-kit-assets`, plus kit-owned `init`, `open_window` (wraps content in
`base::Root`), `application()`, `#[gpui_kit::test]`, and `test::TestWindowExt`.

### 2.2 What Pirsa actually uses — complete inventory

Every hit below was found by grepping `crates/gpui/` for `gpui_kit::`,
`component::`, `base::`, and builder-method patterns. Anything not in
this list is unused (see §2.3).

**Facade / lifecycle** (`crates/gpui/src/shell.rs`, `lib.rs`):

| API | Call sites |
| --- | --- |
| `gpui_kit::*` glob (all GPUI core types: `App`, `Window`, `div()`, `px` ×235, `size`, `Hsla`, `ScrollHandle`, `KeyBinding`, `actions!`, …) | `lib.rs:16`, `shell.rs:7`, `settings/mod.rs:10`, `smooth_scroll.rs:19`, `clipboard_capture.rs:18` |
| `gpui_kit::init(cx)` | `lib.rs:133` (and via `rebind_all_keys`, `lib.rs:158`) |
| `application().with_assets(assets::Assets).run(...)` | `shell.rs:335` |
| `gpui_kit::open_window(opts, cx, build)` (async; wraps in `base::Root`) | `shell.rs:273` (settings), `shell.rs:372` (launcher), `tests/common/mod.rs:30` |
| `application()` platform entry | `shell.rs:335` via `gpui_kit::application` (= `gpui_platform::application`) |

**`base` (gpui-base):**

| API | Call sites |
| --- | --- |
| `base::Root` (window root view; `WindowHandle<Root>`, `downcast::<Root>()`) | `shell.rs:6,35,36,62,282,385,401`; `tests/common/mod.rs:6,13,52`; `tests/gpui_settings.rs:16` |
| `base::Scrollbar::vertical(handle)`, `ScrollbarMode::Always` | `rows.rs:569-570`, `settings/appearance.rs:47`, `settings/file_search.rs:343`, `settings/mod.rs:627` |

**`component` (gpui-component):**

| API | Call sites |
| --- | --- |
| `input::{Input, InputState, InputEvent}` — single-line fields: `placeholder()`, `default_value()`, `value()`, `set_value()`, `focus_handle()`; events `Change`, `PressEnter`, `Focus`, `Blur` | launcher query: `lib.rs:14,256,379-400,659-664`; settings exclude/dot inputs: `settings/mod.rs:6,67,68,138-170` |
| `button::Button` + `ButtonVariants` (`.label()`, `.primary()`, `.secondary()`, `.compact()`, `.on_click()`) | 12 `Button::new` sites: `settings/file_search.rs:86-187`, `settings/maintenance.rs:26-109` |
| `select::{Select, SelectState, SelectEvent}` + `searchable_list::SearchableVec` + `IndexPath` — 3 searchable font dropdowns, `SelectEvent::Confirm` | `settings/mod.rs:4,7,8,69-71,766-812` |
| `Icon` — only `Icon::empty().data(bytes).size(px).text_color(c)` in the `material_icon()` helper; bytes are Pirsa's own SVGs from `assets/material/` via `include_bytes!` | `settings/mod.rs:3,847-853`; callers in `footer.rs`, `rows.rs`, `settings/*` |
| `Theme` / `ThemeMode` / `ActiveTheme` — `Theme::global/change/update`, `cx.theme()`, `radius_tokens()`; fields read/written: `background, foreground, muted, muted_foreground, border, accent, accent_foreground, secondary, secondary_foreground, danger, warning, success, popover, popover_foreground, input, ring, selection, font_family, radius, radius_lg, radius_full(), window_radius` | `lib.rs:12,13,742-758`, `theme.rs:15-64`, `theme_data.rs:25-46`, tests `lib.rs:948-976` |
| `prelude::FluentBuilder` (`.when()`, `.when_some()`) | `lib.rs:15`, `settings/mod.rs:9`; 23 call sites in `rows.rs`, `calc_rows.rs`, `footer.rs`, `settings/*` |

**Test support:**

| API | Call sites |
| --- | --- |
| `#[gpui_kit::test]`, `TestAppContext` | `lib.rs` tests (4), `tests/gpui_launcher.rs` (~29), `tests/gpui_settings.rs` (18) |
| `gpui_kit::test::TestWindowExt` — `press()`, `render_frame()`, `simulate_next_frame()` | both integration test files, throughout |
| `cx.run_until_parked()`, `TestAppContext::update` | `tests/common/mod.rs:46`, both test files |

### 2.3 What is unused and removable

- **gpui-component (87 modules, ~142k LOC at v1.0.0):** everything except
  the closure rooted at `input, button, select, searchable_list, theme,
  icon, index_path`. A static import-graph walk from those seeds reaches
  28 modules (~59k LOC): the seeds plus `root` (component Root *plugin*:
  dialog/sheet/tooltip/notification overlays), `menu`, `native_menu`,
  `list`, `popover`, `tooltip`, `highlighter`, `text`, `label`, `scroll`,
  `spinner`, `dialog`, `sheet`, `touch_selection`, `window_border`,
  `sizing`, `styled`, `beyond_window`, `description_list`,
  `component_traits`, `global_state`. The other ~59 modules
  (`chart, dock, table, diff, carousel, tab, sidebar, setting/*, speech,
  combobox, calendar/time, plot, …`) have zero Pirsa references.
  The compiler, not this estimate, is the oracle during pruning (§5,
  Phase 3a) — the textual walk over-approximates via `init()` fan-out.
- **gpui-base (83 modules, ~177k LOC at v1.0.0):** Pirsa directly uses
  only `root` and `scrollbar` from base, but `component::input` is itself
  mostly a re-export of `gpui-base::input` — the real editor engine
  (48k LOC: rope/DisplayMap/LSP/completion/popovers) lives in base, on top
  of base `text` (~41k LOC). The seed closure (`input, root, scrollbar,
  theme/theme_tokens, styled` + `text, text_selection, motion,
  virtual_list?` no — see closure list in Phase 3a) is ~21 modules /
  ~120k LOC by the same textual walk. Base modules like `dock, plot,
  calendar, questionnaire, slider, resizable, grid_layout, table, tree,
  toast(s), sheet, dialog` (base-side), `selectable_text` (unless the
  editor needs it) have no Pirsa path to them.
- **gpui-kit-assets:** 1,830 bundled Lucide SVGs (0.78 MB embedded via
  `rust-embed`). Pirsa never loads a bundled icon *by name* — all Pirsa
  icons are `Icon::data(bytes)` from `assets/material/`. The asset source
  matters only because kept kit components draw their *own* internal
  icons by path (Button: `Check, Loader, Plus, Search`; Input:
  `ChevronDown, Close, Copy, Eye, …`; Select: `ChevronDown, Inbox`;
  SearchableList: `Check`). Dropping the assets crate while keeping
  vendored Button/Input/Select would blank those internal icons
  (gpui-kit warns about exactly this in debug builds). Trimming assets
  to the ~15 referenced icon names is safe; dropping it entirely
  requires Tier II (§4).
- **Whole kit crates Pirsa never touches:** `gpui-shell` (120k LOC),
  `story`/`story-web`, `fps`, `webview`, `native-http`, and the `driver`
  feature of the facade. None are dependencies today beyond the facade;
  vendoring must not import them.
- **Features already off, keep off in vendor:** `tree-sitter*`,
  `syntect`, `speech`, `decimal`, `inspector`, `profiler`, `driver`,
  `gpui-fast` (see D-decision in §8 — staying off Fast is assumed;
  enabling it is out of scope).

### 2.4 Known duplicate-version baggage (from spec/08 §2)

`toml` 0.8 (via `rust-i18n` in gpui-component) beside Pirsa's `toml` 1.x;
`windows-sys` 0.61 and 0.101 beside Pirsa/official-GPUI's `windows` 0.62;
`syn` 2+3, `bitflags` 1+2, `itertools` 0.11+0.14, `getrandom` 0.3+0.4.
Some of these should fall out naturally when unused component modules
(and `rust-i18n`/locales, if no kept module needs them) are pruned;
others are forced by official GPUI's own pins and will remain. Phase 4
re-audits; spec/08 §2 is updated with whatever remains and why.

## 3. Upstream assessment

### 3.1 Official GPUI (Zed) — how to consume and pin

- Repo: `github.com/zed-industries/gpui` (moved out of
  `zed-industries/zed` on 2026-12-09; Zed and Delta now consume it the
  same way external apps do). License Apache-2.0.
- Published on crates.io as a coordinated family, all pinned `=0.3.0`
  to each other: `gpui`, `gpui_platform`, `gpui_platform_apple`,
  `gpui_platform_web`, `gpui_platform_ios`, `gpui_platform_linux`,
  `gpui_platform_macos`, `gpui_platform_windows`,
  `gpui_renderer_d3d11`/`_metal`/`_wgpu`, `gpui-macros` (lib
  `gpui_macros`), `gpui_http_client`, `gpui_sum_tree`,
  `gpui_scheduler`, `gpui_shared_string`, `gpui_util`,
  `gpui_bench_metrics`, `gpui_refineable` (+ derive). This is the same
  crate split as today's `gpui-pre-*` family, renamed.
- **Recommended consumption (decision D1):** crates.io with exact pins
  mirroring gpui-kit 1.0's workspace deps:
  `gpui = "=0.3.0"`, `gpui_platform = { version = "=0.3.0", default-features = false, features = ["font-kit", "wayland", "runtime_shaders", "x11"] }`
  for the app, and inside the vendored kit crates the same pins
  gpui-kit 1.0 uses. `Cargo.lock` then makes builds reproducible;
  upgrading means bumping the pin deliberately. The quick-start confirms
  `font-kit`/`wayland`/`x11` are inert-but-harmless on Windows.
  A git-pin alternative (`gpui = { git = "https://github.com/zed-industries/gpui", rev = "531fd5d…" }`,
  the v0.3.0 tag commit "Prepare v0.3.0 release") buys nothing over the
  published crates and slows resolution; not recommended.
- Windows specifics inherited from `gpui_platform`: target-gated
  `gpui_platform_windows` with `d3d11` renderer; the `windows-manifest`
  feature (in `gpui`'s defaults) embeds GPUI's manifest via
  `embed-resource` in its `build.rs`. This coexists with Pirsa's own
  `crates/gpui/build.rs` (`winresource`: icon + version info) exactly as
  it does today under gpui-pre — Phase 1 verifies no duplicate-manifest
  link error (it would fail loudly, not silently).
- MSRV: Pirsa declares `rust-version = "1.100.1"`; the official crates
  publish no `rust_version` metadata. gpui-kit 1.0 is edition 2024 like
  0.13. Phase 1 runs the `-Msrv` gate leg to confirm.

### 3.2 How different is official 0.3.0 from Pirsa's gpui-pre 0.3.16?

Measured directly (cloned `zed-industries/gpui` at tag `v0.3.0` into a
scratch dir and diffed `crates/gpui/src` against the registry
`gpui-pre-0.3.16/src`):

- Same 96 files (pre additionally has `_accessibility.rs` and
  `_ownership_and_data_flow.rs`, both `pub mod _…` internal docs modules
  — unused by Pirsa).
- Mean line similarity **99.5%**; worst file is `elements/img.rs`
  (83%, additive features). `keymap/binding.rs`, `app.rs`,
  `elements/div.rs` are 100% line-identical.
- Public-surface removals in official vs pre: `pub mod _accessibility`,
  `pub mod _ownership_and_data_flow`, `scheduler::RunnableMeta`
  re-export, `HeadlessAtlas`. **None are used by Pirsa.**
- Spot-checked Pirsa-critical signatures are unchanged:
  `KeyBinding::load(&str, Box<dyn Action>, Option<…>, bool, Option<SharedString>, &App)`
  (`keymap/binding.rs:51` identical in both), `WindowOptions` field set
  identical (`window_bounds, titlebar{appears_transparent}, focus, show,
  is_resizable, is_minimizable, window_background,
  window_decorations, …`), `actions!` macro exists in official
  `action.rs` (the derive names `gpui::Action`; through the kit facade
  this still resolves — see §3.4).

Conclusion: for the APIs Pirsa calls, gpui-pre 0.3.16 → official gpui
0.3.0 is a rename with additive changes, not a port. The real breaking
changes live one layer up, in gpui-kit 1.0 (§3.3).

### 3.3 gpui-kit 1.0.0 — what changed vs 0.13.0 (upstream release notes, 2026-12-14)

Pirsa-relevant items, checked against Pirsa's source:

| 1.0 change | Pirsa impact |
| --- | --- |
| Default backend `gpui-pre =0.3.16` → official `gpui/gpui_platform =0.3.0`; the `gpui-pre` *feature name* is kept and now selects the official crates | The point of the exercise. Pirsa's feature list (`gpui-pre, component, assets`) compiles unchanged in principle. |
| `Colorize::mix` weighting correction (factor = weight of *other* on all channels) | **None** — Pirsa has zero `.mix(` call sites (verified by grep). |
| `IconName` now `#[non_exhaustive]` | **None** — Pirsa never matches on `IconName`. |
| `bundled` feature required on `gpui-kit-assets` for embedded icons; kit's `assets` feature turns it on | Fine while Pirsa enables kit `assets`; matters in Phase 3b if assets is depended on directly. |
| `Sheet::title` takes `'static` | None — no Sheet usage. |
| Behavior: single-line input paste turns line breaks into spaces (was: joined) | Acceptable/improvement for Pirsa's single-line fields; note in CHANGELOG. |
| Behavior: kit scroll areas scroll the newly focused control into view on Tab/arrows/Home/End/PageUp/PageDown | Watch item: Pirsa has its own `SmoothScroller` + `scroll_selected_into_view` (`lib.rs:545`). If kept kit scrollables fight it, tests (`arrow_key_reversal_during_a_scroll_animation_keeps_the_selection_visible`) will say so. |
| Behavior: read-only/disabled input clears undo history | None — Pirsa inputs are never read-only/disabled. |
| Windows: Fast-only apps now embed the manifest themselves (`windows-manifest-provided-by-host` moved) | None — Pirsa is not on `gpui-fast`; official backend embeds as today. |

gpui-kit 1.0 also commits to semver for its *own* API (breaking changes
in minors only, GPUI upgrades announced per minor, pin `~1.0` for
patch-only). That makes "vendor at 1.0.0, upgrade deliberately" a
stable strategy — and vendoring removes even that drift.

### 3.4 Which used APIs exist upstream, which must stay vendored

| Pirsa uses | In official GPUI 0.3.0? | Verdict |
| --- | --- | --- |
| All core types via `gpui_kit::*` (`App`, `Window`, `div`, `px`, `Hsla`, `ScrollHandle`, `Keystroke`, roles, …) | Yes — `gpui` crate root | Upstream. Vendored facade re-exports it, or Pirsa imports `gpui::` directly (D5). |
| `actions!`, `KeyBinding::new/load`, `bind_keys`, `clear_key_bindings` | Yes (`action.rs`, `keymap/`) | Upstream. |
| `prelude::FluentBuilder` (`.when/.when_some`) | Yes (`util.rs`, re-exported in `gpui::prelude`) | Upstream — Pirsa's import moves from `gpui_kit::prelude` to `gpui::prelude` with no code change. |
| `application()` | Yes — `gpui_platform::application` | Upstream. `with_assets(...)` is a core `Application` method. |
| `cx.open_window`, `WindowOptions`, `WindowBounds::centered`, titlebar/decorations/background enums | Yes, field-identical (§3.2) | Upstream. |
| `cx.primary_display()`, `Display::visible_bounds()`, `window.bounds_changed()`, `viewport_size()`, `scale_factor()`, `window_handle()`, `observe_window_activation`, `on_next_frame`, `defer`, `spawn/spawn_in`, `background_executor().timer`, `text_system().add_fonts`, `write_to_clipboard`, `quit` | Yes (all located in official sources) | Upstream. |
| `#[gpui::test]`, `TestAppContext`, `cx.run_until_parked()`, `Window::simulate_next_frame()` | Yes — `test-support` feature (`app/test_context.rs`, `window.rs`) | Upstream. |
| `window.press()`, `window.render_frame()` | **No** — these are kit's `test::TestWindowExt` (delegating to gpui-base test support) | **Vendored** (kit `test` module, 627 LOC at 1.0) or reimplemented locally (~3 methods; Phase 3c). |
| `gpui_kit::init`, `gpui_kit::open_window` (Root-wrapping) | No (kit facade inventions) | **Vendored** facade, or replaced by direct `gpui_platform::application` + `cx.open_window` + a local Root view (Tier II). |
| `base::Root`, `base::Scrollbar` | No | **Vendored** (Tier I), or local replacements (Tier II). |
| `component::input/button/select/searchable_list/Icon/Theme/IndexPath` | No — GPUI upstream ships no component library | **Vendored** (Tier I), or local replacements (Tier II). |
| `assets::Assets` (bundled Lucide source) | No | **Vendored**, trimmed (Phase 3b), or dropped with Tier II. |

### 3.5 Licensing

- Official GPUI: Apache-2.0. gpui-kit (all crates): Apache-2.0
  (`LICENSE-APACHE` per crate). gpui-kit-assets icons: Lucide
  (ISC, `LICENSE-LUCIDE` in that crate).
- Pirsa is MIT. Apache-2.0 code may be included in an MIT project
  provided license notices are preserved: each vendored crate keeps its
  `LICENSE-APACHE` (and `LICENSE-LUCIDE` for assets), plus a top-level
  provenance note (upstream repo, tag/commit, date). No NOTICE files
  exist upstream beyond the licenses; keep what exists.
- Workspace lints must exclude the vendor tree (pedantic clippy `-D
  warnings` would otherwise gate upstream code Pirsa cannot maintain):
  vendor crates get `[lints] workspace = false` equivalents / are not
  workspace-lint inheriting, following the rust-dependency-trim skill's
  vendoring rule. Pirsa's own `crates/gpui` keeps full lints.

## 4. Proposed target structure

Two tiers are scoped. **Tier I is the recommended deliverable for this
work**; Tier II is a follow-on decision (D3) made possible — not
required — by Tier I.

### Tier I — vendored kit on official GPUI (recommended)

```
Cargo.toml (workspace)
├─ members += vendor/gpui-kit/{kit,base,component,component-macros,assets}   (trimmed per Phase 3)
│    └─ or: path dependencies, excluded from default-members
├─ [workspace.dependencies]
│    gpui          = "=0.3.0"                                   (crates.io)
│    gpui_platform = { version = "=0.3.0", default-features = false,
│                      features = ["font-kit","wayland","runtime_shaders","x11"] }
│    gpui-kit      = { path = "vendor/gpui-kit/kit", version = "1.0.0" }  (name unchanged → zero import churn)
└─ crates/gpui/  (unchanged imports; dev-dep test-support on vendored kit)
```

- Package/crate names preserved (`gpui-kit`, `gpui-base`,
  `gpui-component`, `gpui-kit-assets`, `gpui-component-macros`) so every
  `use gpui_kit::…` line in Pirsa keeps compiling. The facade's
  `gpui-pre` feature is renamed internally (it now selects official
  `gpui`) but Pirsa's feature list need not change if we keep the name;
  cleaner: rename the vendored feature to `official`/`gpui` and update
  the one workspace line. Either way it is a Cargo.toml-only change.
- `gpui-fast` support is deleted from the vendored crates (both
  `extern crate gpui_fast as gpui` branches and fast-only cfg paths).
  This is a deliberate, recorded amputation: Pirsa never enabled it, and
  keeping dual-backend cfg surface in a trimmed tree doubles the prune
  cost. (Upstream kit keeps both; we are a fork from 1.0.0 onward.)
- Expected vendored size after Phase 3a/3b pruning (compiler-verified,
  estimates): component ~59k LOC / 28 modules, base ~120k LOC / ~21
  modules (dominated by the input/text engine), assets ~15 SVGs,
  kit facade ~4k LOC incl. `test` module, macros 328 LOC. Versus
  ~319k LOC of base+component today: roughly **40% smaller**, with the
  largest compile-time and audit-surface wins (chart/dock/table/diff/
  speech/lsp-types/markdown stacks gone). Binary size: expect ≈neutral
  (dead code was already eliminated); measure, don't promise.

### Tier II — local minimal components, vendor shrinks to ~zero (separate decision)

Replace the four kit components Pirsa uses with small Pirsa-owned
 equivalents inside `crates/gpui`, then delete the vendor tree and
depend on official `gpui` + `gpui_platform` directly:

| Kit piece | Local replacement | Size estimate | Risk |
| --- | --- | --- | --- |
| `Icon` (data-bytes only) | `svg().data(bytes)` wrapper in the existing `material_icon()` helper (`settings/mod.rs:847`) — kit's `Icon` is itself a thin wrapper over core `svg()` (`icon.rs:256-273`) | ~20 LOC | Trivial |
| `Button` (12 sites: label/primary/secondary/compact/on_click) | Styled `div()` button, modeled on Pirsa's existing hand-rolled `dot_toggle`/`removable_row` (`settings/file_search.rs:347-411`) and `kbd_chip` (`lib.rs:763`) | ~150 LOC | Low — hover/focus/disabled states must match by eye; headless tests cover clicks/keys, not pixels |
| `Theme` global | Pirsa already snapshots theme into its own `Palette` (`lib.rs:740-759`); make `Palette::new` read `pirsa-config` palettes + radius presets directly and delete `theme.rs`/`theme_data.rs` kit coupling | net-negative LOC | Low-medium — every kit component reads `Theme` internally today; with local components nothing does |
| `Select`+`SearchableVec`+`IndexPath` (3 font dropdowns) | Local dropdown: trigger + scrolling list popup with keyboard confirm (`SelectEvent::Confirm` equivalent) | ~300–500 LOC | Medium — popup layering/focus/search-filter behavior must be re-created; existing settings tests exercise it (`tab`+`enter` flow, `gpui_settings.rs:66-69`) |
| `base::Scrollbar` (4 sites) | Local vertical scrollbar: track + draggable thumb over `ScrollHandle` (Pirsa already owns wheel/animation via `SmoothScroller`) | ~200 LOC | Medium — drag/hover affordance; wheel path unchanged |
| `base::Root` + `gpui_kit::open_window` | Local Root view (renders child full-size; binds Tab/TabPrev + Ctrl-C like base `root.rs:init`, or relies on GPUI core focus traversal) + direct `cx.open_window` in `shell.rs:273,372` and `tests/common/mod.rs:30` | ~100 LOC | Medium — base Root also owns focus-trap/text-selection layers; Pirsa uses none of the plugins, but Tab traversal in settings tests depends on *some* root behavior; verify against `gpui_settings.rs` tab tests |
| `component::input` (3 fields) | Local single-line `InputState`: text, cursor, selection, IME composition, clipboard shortcuts, `Change`/`PressEnter` events, `set_value` sync from the state machine (`lib.rs:659-664`) | ~600–900 LOC (official GPUI's own `examples/input.rs` is 918 LOC for a fuller editor) | **High** — IME/dead-key/composition handling is where hand-rolled inputs break; Pirsa is a *search launcher*, so CJK IME is a first-class path, not an edge case |
| `gpui_kit::test::TestWindowExt` | Local trait in `crates/gpui/tests/common/` implementing `press/render_frame` over core test APIs | ~100 LOC | Low — tests are the spec; they must pass unmodified in behavior |

Tier II end state: `crates/gpui` depends on `gpui = "=0.3.0"` and
`gpui_platform = "=0.3.0"` only; no vendor directory; workspace loses
~36 `gpui*` lock packages' worth of kit crates and most duplicate-
version baggage. It is the "minimal local copy" end goal taken to its
limit (the minimal copy of the parts Pirsa needs turns out to be
written against GPUI core). It is also 1–2 weeks of careful work with
the input engine as the long pole. Precedent in this repo: the vendored
Numbat tree was itself later replaced by the much smaller `fend`
integration (CHANGELOG 0.19-era entries) — Tier II follows that pattern.

## 5. Migration sequence

Each phase ends green (full gate, §6) and is independently revertible
by reverting its commit(s). Work on a branch; land phase-by-phase.

### Phase 0 — Baseline and pin decision (½ day)

- Branch `gpui-vendor`. Record §1 metrics into the PR description:
  `cargo tree` counts, `Cargo.lock` lines, release exe size, clean
  `scripts/check.ps1` run at HEAD.
- Confirm toolchain facts: `cargo +1.100.1 check` availability,
  `embed-resource` manifest coexisting with `winresource` (today's build
  proves it; note the mechanism so Phase 1 surprises are diagnosable).
- **Gate G0 (approval):** D1 pin style, D2 vendoring base rev
  (recommended: tag `v1.0.0` = `9c586e3`, *not* moving `main`, which was
  already 44 commits ahead at release), D3 tier choice, D5 naming.
  *(Done 2026-12-17: branch `gpui-vendor` created from `a47e893`;
  baseline re-measured in §1; gate green at HEAD. **Gate G0 approved
  2026-12-17:** D3 = Tier I now (Tier II deferred to a separate
  decision); D1, D2, D4, D5, D6 = all recommended options (crates.io
  `=0.3.0` pins; vendor base gpui-kit `v1.0.0`/`9c586e3`; no
  `gpui-fast` in the vendored copy; keep `gpui-kit` name and
  `gpui_kit::` imports; vendored crates as workspace members with
  lint/fmt exclusion). Phase 0 exit criterion met — Phase 1 may start
  on the maintainer's go-ahead.)*

### Phase 1 — Engine switch only: gpui-kit 0.13 → 1.0.0 from crates.io (½–1 day)

No vendoring yet; this isolates the upstream-backend risk (§3.3) from
the vendoring risk.

1. Root `Cargo.toml:63`: `gpui-kit = { version = "=1.0.0", default-features = false, features = ["gpui-pre", "component", "assets"] }`
   (feature name `gpui-pre` retained by upstream 1.0, now selecting
   official GPUI — no other manifest line changes).
2. `cargo update -p gpui-kit` (through cargo only; commit the new
   `Cargo.lock`), then:
   `cargo check --workspace --all-targets --locked` **before** nextest
   (feature-unification gotcha documented in `scripts/check.ps1:7-10`
   and spec/08 §3 — checking without `test-support` rebuilds the stack).
3. Fix compile fallout. Expected: near zero (§3.2/§3.3). Known possible
   touch points if the compiler disagrees: `lib.rs` `actions!` macro
   expansion, `shell.rs` `application().with_assets(...)`,
   `theme.rs` Theme field access (fields Pirsa writes are the same set;
   `radius_full()` became a method call Pirsa already uses as such).
4. Full gate (§6) + `cargo audit`. Extra checks specific to this phase:
   - Release build links (manifest + winresource coexistence):
     `cargo build --release --locked`, compare exe size vs §1.
   - The two behavior-change watch items (§3.3): run the scroll
     animation test and settings tab-flow test specifically.
5. Update spec/08 §2 duplicate-version list and CHANGELOG `[Unreleased]`
   (dependency change; note paste-newline behavior change).

**Risks/fallback:** if 1.0.0 surfaces a real incompatibility (e.g. a
kit internal now requires a GPUI API behavior Pirsa relied on),
fallback is to stay on 0.13.0 and re-plan — Phase 2+ vendoring base
would then be 0.13.0 re-based by hand, a materially worse project
(estimate +3–5 days, and the "official GPUI" goal would need the
re-base done inside the vendored copy). This is why Phase 1 goes first:
it is a 1-day experiment that decides the shape of everything after.

**Outcome (2026-12-17, done):** bump landed with **zero Pirsa `.rs`
changes**. `cargo check --workspace --all-targets --locked` clean;
full gate green (317 passed, 3 skipped — including the scroll-animation
watch item); `cargo audit` exit 0, 0 vulnerabilities, 9 warnings
(`instant`/`rustls-pemfile` dropped out with the new stack); release
build links (manifest + `winresource` coexist) at 34,044,416 bytes vs
33,674,752 baseline (**+369,664, +1.1%**). Metrics essentially neutral:
561 unique tree packages (unchanged), 1,070 tree lines (+3), 8,488 lock
lines (+3), 37 `gpui*` lock packages (+1). Two corrections to the
pre-implementation assumptions, both verified in the compiled graph:
(1) gpui-kit 1.0's own proc-macros still come from `gpui-pre-macros`
0.3.16 (compiled in via base/component/kit) — Phase 2 decides keep vs
swap to official `gpui-macros`; (2) `gpui-fast*` packages remain in
`Cargo.lock` as unresolved-optional residue but are **not** in
`cargo tree -p pirsa-gpui` — Phase 4's residue check must use
`cargo tree`, not a lock grep. Duplicate-version list in spec/08 §2 is
unchanged by the bump (re-audited); spec/08 §2/§3 and CHANGELOG updated.
spec/05 still says "gpui-kit 0.13" — owned by Phase 4.

### Phase 2 — Vendor gpui-kit 1.0.0 unmodified (1–2 days)

1. Copy from `longbridge/gpui-kit@v1.0.0` (`9c586e3`) into
   `vendor/gpui-kit/`: `crates/kit`, `crates/base`, `crates/component`,
   `crates/component-macros`, `crates/assets`. (Path precedent:
   `vendor/numbat` was used for exactly this pattern earlier in the
   repo's history.)
2. Strip, mechanically: `examples/`, `tests/` (upstream's own), benches,
   `story*`/`shell`/`fps`/`webview`/`native-http` crates (not copied),
   docs/website material, upstream `.cargo`/tooling config. Keep:
   `src/`, `Cargo.toml`, `build.rs` where present (component, assets),
   `LICENSE-APACHE` per crate, `LICENSE-LUCIDE` + icon manifest data for
   assets (Phase 3b trims the SVGs themselves, not here).
3. Rewire manifests: replace `[workspace.*]` inheritance with explicit
   versions; point `gpui`/`gpui_platform` workspace deps at the §3.1
   crates.io pins (`=0.3.0`, same features kit 1.0 uses); point
   inter-kit deps at the vendored paths. Delete the upstream workspace
   root files; Pirsa's workspace gains the five crates as members
   (or path-only deps — decide by whether `cargo check --workspace`
   should typecheck them standalone; members is simpler and matches how
   kit's own tree builds).
4. Root `Cargo.toml`: `gpui-kit = { path = "vendor/gpui-kit/kit", version = "1.0.0" }`.
   Pirsa source imports unchanged (D5a). Add vendor crates to
   `.gitignore`-adjacent hygiene: exclude from workspace lints
   (`[lints] workspace = false` per crate or a vendor-local lint table),
   exclude from `cargo fmt` (format the copy *before* vendoring, then
   freeze: `rustfmt.toml` `ignore` for `vendor/`), and from clippy in
   the gate (gate already runs `--workspace`, so lint exclusion must be
   structural, not a flag).
5. `vendor/gpui-kit/README.md` provenance: upstream repo + tag +
   commit, Apache-2.0/Lucide notices pointer, "trimmed fork — see
   Pirsa `GPUI_VENDOR_PLAN.md`", and the cherry-pick upgrade procedure
   (apply upstream `v1.0.x` diffs by hand; never blind-copy).
6. Full gate. Expected diff vs Phase 1: `Cargo.lock` path changes only;
   zero Pirsa `.rs` changes. Any source change needed here is a smell —
   stop and diagnose.

**Outcome (2026-12-17, done):** vendored `kit/base/component/
component-macros/assets` from `v1.0.0` (`9c586e3`) into
`vendor/gpui-kit/` (2,387 files, 505 `.rs`, ~296k LOC measured,
12.67 MB incl. 1,830 bundled SVGs), examples/tests/benches stripped,
manifests rewritten (workspace inheritance inlined; `publish = false`;
dev/example/test targets dropped). Exactly as predicted: **zero Pirsa
`.rs` changes** and the `Cargo.lock` diff vs the Phase 1 commit is
10 deleted lines (the five crates' `source`/`checksum` going
registry → path). Full gate green (317 passed, 3 skipped), audit exit
0. Two implementation findings worth recording:

- **`gpui-pre-macros` kept (Phase 1's open question, resolved):**
  upstream's root manifest documents why — its expansions name GPUI
  through the kit facade (`::gpui_kit::`), which official
  `gpui-macros` (`::gpui::`) cannot do for facade-only consumers.
  Engine crates are all official; only this proc-macro shim remains a
  snapshot package. Revisit only if D5's naming ever changes.
- **D6 implemented as path-only deps, not members (deviation, with
  evidence):** as workspace members, `cargo check --all-targets`
  builds the vendored crates' unit-test targets despite `[lib]
  test = false` (2,839 errors in gpui-base's lib test — its inline
  tests need the stripped upstream dev-dependencies). Cargo also
  auto-adds in-tree path deps as members unless `exclude`d. So the
  root manifest lists the five dirs under `[workspace] exclude`;
  they build lib-only with Cargo's dependency lint cap, like the
  registry crates did. Per-crate `[lints]` allow tables +
  `test/doctest = false` + rustfmt `ignore` remain as
  belt-and-braces. Provenance and cumulative divergences are recorded
  in `vendor/gpui-kit/README.md`.

**Risks/fallback:** build-script friction (`assets` `links =
"gpui-kit-default-icons"` + `build.rs`; `component/build.rs`) is the
main unknown. Fallback: vendor only `kit+base+component+macros` and
keep depending on crates.io `gpui-kit-assets 1.0.0` temporarily
(Phase 3b revisits). If workspace-lint exclusion fights the gate,
fallback is path-dependencies outside workspace membership.

### Phase 3a — Prune vendored modules (2–4 days, many small commits)

Compiler-guided, one module (or one collapse) per commit, gate after
each: `cargo check --workspace --all-targets --locked` + targeted
nextest (`-E 'binary(gpui_launcher) or binary(gpui_settings)'`), full
gate at each natural break.

Order (safest first — leaf modules with no Pirsa path):

1. Component: `chart, plot, dock, table, diff, carousel, tab, sidebar,
   speech, setting, combobox, time (calendar/date_picker/time_field),
   attachment, message, message_scroller, notification, questionnaire,
   stepper, tree, breadcrumb, pagination, rating, resizable,
   virtual_list, skeleton, shimmer, empty, group_box, description_list`
   and their `init()` calls in `component/src/lib.rs` (keep
   `theme::init`, `input::init`, `root::init` — root plugin registration
   is load-bearing for `base::Root` overlays *if* kept components emit
   tooltip/popover renders; let the compiler/tests arbitrate).
2. Component features: delete `gpui-fast` dual-backend branches
   (`extern crate gpui_fast as gpui`, fast-only `gpui` re-exports in
   facade), `inspector`/`profiler`/`driver` cfgs, `decimal`, `speech`
   (cpal/objc2-speech deps), `syntect`/`tree-sitter*` (already off —
   verify no kept module references `highlighter` language grammars
   beyond the plain-text path; `highlighter` *is* in the textual
   closure via input, so keep its no-grammar core).
3. Base: `dock, plot, calendar, questionnaire, slider, resizable,
   grid_layout, tree, tabs, toast, color_picker, date_picker, avatar,
   accordion, checkbox` (component-side used? Pirsa has none — compiler
   arbitrates), `radio*, switch, toggle*, number_input, otp_input,
   time_field, pagination, virtual_list` (Pirsa windows rows manually —
   spec/05), `select` (base-side traits — check against component
   `select`), `sheet/dialog` base halves if component-side pruning
   orphans them, `macos_accessibility` (Windows-only build: cfg'd out
   anyway, delete freely), `inspector` module.
4. `rust-i18n`/locales: only if no kept module references `crate::locale`
   / `i18n!` strings Pirsa renders. Button/Input/Select internal labels
   are the risk; if i18n must stay, it stays (documented in spec/08 §2).
5. Re-run the closure measurement and record actuals vs the §2.3
   estimate in `vendor/gpui-kit/README.md` (maintainer-facing map:
   "modules present, and why").

**Outcome (2026-12-17, done):** pruned in compiler-guided batches
(commits `340bff7`, `b3dd66e`, `5d34e25`, `3a62fe3`, `f24a7cf`,
`6a66840`), each ending green; full gate + audit green at the end
(317 passed, 3 skipped; audit unchanged at 9 warnings). Actuals vs
the §2.3 textual estimate: **component 141,681 → 48,891 LOC** (99
files; the 28-module closure estimate was accurate — `list`,
`popover`, `scroll`, `highlighter`, `label`, `touch_selection`,
`virtual_list`, `progress`, `separator`, `kbd`, `skeleton` all proved
load-bearing for kept Input/Select/Theme/Button and were restored
where first cut), **base 177,054 → 130,103 LOC** (148 files; input/
text engine dominates what remains, as predicted). Vendor total:
505 → 269 `.rs` files, ~296k → ~169k LOC, 12.67 → 7.69 MB;
`cargo tree -p pirsa-gpui` unique packages 561 → 527; `Cargo.lock`
8,478 → 7,592 lines. Step 4 went further than "only if unneeded":
the 26 remaining `t!()` sites were replaced with English literals,
deleting `rust-i18n` entirely — which also removed the `toml` 0.8
duplicate (and `itertools` 0.11 fell out with pruned modules).
Remaining duplicates are upstream-forced only (`bitflags` 1+2,
`getrandom` 0.3+0.4, `syn` 2+3, `windows-sys` 0.61+0.101); spec/08 §2
updated. Feature deletion (step 2) removed `gpui-fast` (D4), `speech`,
`syntect`, `tree-sitter*`, `decimal`, `inspector`, `profiler`, `driver`
plus their optional deps; dormant cfg branches remain uncompiled.
Kept-module surgery (tooltip excision in Button/Toggle, Root plugin
and `window_ext` deletion, Theme field removals, `render_markdown`
→ plain text, base `plot` → arc-only) is itemized in
`vendor/gpui-kit/README.md` divergences 4–7. Notable: the settings
tab-traversal test passes without the component Root plugin (base
Root covers it).

**Risks/fallback:** the failure mode is a kept component (Input's
popovers, Select's list popup) secretly depending on a pruned module
(`menu`, `list`, `popover`, `tooltip`, `native_menu` are the likely
survivors). Mitigation is the order above (leaves first) and one-module-
per-commit bisection. Fallback per module: restore it; the phase's
value is monotonic — stop wherever the cost/benefit turns.

### Phase 3b — Trim bundled assets (½ day)

1. Enumerate icon names referenced by kept components (§2.3 list,
   re-derived from the pruned tree by grepping `IconName::`).
2. Reduce `assets/assets/icons/` to those SVGs (+ generate the trimmed
   index/manifest the assets `build.rs` expects); verify with the
   existing GPUI tests (settings/launcher render paths exercise
   Button/Select/Input internals headlessly — blank-icon regressions
   show as missing elements only if a test asserts them, so also grep
   the pruned tree for any remaining `IconName::X` whose file is gone).
3. If the kept set is empty after Tier I pruning decisions, delete the
   assets crate and the `assets` feature instead (only viable if
   internal component icons are also pruned — unlikely in Tier I).

**Outcome (2026-12-17, done):** enumerated every `IconName::` variant
and `icons/…` path in the pruned tree (21 real referenced variants,
all already in `default-icons.txt`; plus `arrow-up` used by component
icon tests). Deleted the other 1,808 of 1,830 SVGs and trimmed
`default-icons.txt` 107 → 22 entries, so the generated catalog, the
component compatibility enum, and the `Assets` bundle all shrink
together (the build script asserts defaults ⊆ files). Verified:
referenced ⊆ kept (except two test-only fake paths that were never
files upstream), targeted tests 130/130, full gate + audit green.
Vendor tree now 334 files / 6.96 MB. Recorded as divergence 8 in
`vendor/gpui-kit/README.md`.

### Phase 3c — Tier II local replacements (only if D3 chooses it) (5–10 days)

Sequence matters: replacements land one at a time behind the vendored
original, each replacing all its Pirsa call sites, with the vendored
module deleted in the same commit and the full gate green:

1. `Icon` → local `svg().data()` (trivial; do first, proves the pattern).
2. `Button` → local styled div (12 sites; visual parity checked against
   `Palette` tokens, not kit `Theme`).
3. `Theme` → Pirsa-owned `Palette` source (must precede or accompany
   Button/Input/Select replacement, since kit components read `Theme`).
4. `Scrollbar` → local (4 sites).
5. `Root`/`open_window` → local root + direct `cx.open_window`
   (settings tab-flow tests are the acceptance test).
6. `Select`/`SearchableVec` → local dropdown (font picker tests).
7. `Input` → local single-line state (**last, hardest**). Acceptance
   must include IME-aware reasoning: GPUI core exposes the platform IME
   events (`window` text-input handling in official `examples/input.rs`
   shows the pattern); the state machine contract to preserve is
   exactly `lib.rs:386-400` + `sync_input` (`lib.rs:659-664`):
   `Change` on every edit, `PressEnter` on Enter, programmatic
   `set_value` from query changes (mode switches, external requests)
   without feedback loops. Dead-key and composition-cancel paths need
   the same care the base engine gets from its test suite — budget
   accordingly, and consider keeping base `input` vendored even in
   Tier II if this step stalls (hybrid end-state is acceptable:
   vendor = base-input only + facade test module).
8. `TestWindowExt` → local trait; `#[gpui_kit::test]` →
   `#[gpui::test]` (dev-dependency on official `gpui` with
   `test-support`); delete vendor tree; `crates/gpui/Cargo.toml` gains
   direct `gpui`/`gpui_platform` deps (this also settles D5: imports
   become `gpui::…`).

**Risks/fallback:** pixel-parity is not testable headlessly (project
rule: no screenshots/GUI driving) — visual regressions in button/dropdown
styling can only be caught by the maintainer's own judgment of the
spec/05 tokens. The IME risk is functional, not cosmetic. Fallback at
any step: restore that component from the Tier I vendor tree; Tier II
is explicitly allowed to end as a hybrid.

### Phase 4 — Dependency hygiene (½–1 day)

- `cargo tree --duplicates` audit; record remaining duplicates in
  spec/08 §2 with reasons (expected survivors: GPUI-internal pins).
- `cargo audit` via `scripts/check.ps1 -Audit`: expect the current
  11 warnings (unmaintained/yanked) to shrink; investigate any new ones
  before accepting.
- Confirm no snapshot/Fast packages remain in the *compiled* graph
  (`cargo tree -p pirsa-gpui --locked` shows no `gpui-pre`/`gpui-fast`
  runtime crates; corrected after Phase 1 found both as lock-only
  residue — `gpui-fast*` optional deps stay in `Cargo.lock` unresolved,
  and `gpui-pre-macros` may remain until Phase 2's keep/swap decision).
- Update docs: spec/08 §2 (new dependency paragraph), spec/05
  (window-opening description: `gpui-kit 0.13 opens windows
  asynchronously` → vendored-facade or direct `cx.open_window` wording),
  CHANGELOG `[Unreleased]` (bundled with the release that ships it).

**Outcome (2026-12-17, done):** duplicates audited with inverters —
remaining version forks are upstream-forced (`windows-sys` 0.61 via
`windows` 0.62 bindings + 0.101 via vendored base's smol/polling
chain; `bitflags` 1 via `lsp-types`/`fluent-uri` + 2 via `gpui`;
`syn` 2+3, `getrandom` 0.3+0.4, `rand` 0.8/0.9/0.10, `thiserror` 1+2,
`jiff` 0.2+1 from the GPUI/kit proc-macro and test-support
ecosystems); spec/08 §2 now records the final vendored/pruned state
and these reasons. `cargo audit`: exit 0, 0 vulnerabilities, 9
warnings — the same set as after Phase 1 (nothing new entered with
vendoring/pruning). Compiled-graph residue check: `cargo tree -p
pirsa-gpui` shows **no** `gpui-pre`/`gpui-fast` runtime crates — the
only snapshot package left anywhere is `gpui-pre-macros` 0.3.16
(proc-macro, kept per Phase 2's recorded decision); lock residue is
the same single entry (the Phase 1 expectation that `gpui-fast*`
would linger as unresolved optionals was superseded by the Phase 3a
feature deletion). Docs updated: spec/08 §2, spec/05 §3.1 (vendored
facade wording), CHANGELOG `[Unreleased]` (vendoring bullet).
Full gate + audit green.

### Phase 5 — Full validation and land (½ day)

- `scripts/check.ps1` clean; `scripts/check.ps1 -Msrv` if toolchain
  present; `scripts/check.ps1 -Audit`.
- Release build + size comparison vs §1 baseline; `scripts/install.ps1`
  build leg (the script builds before touching anything — its failure
  mode is safe). Per project testing rules, **no GUI launching,
  screenshots, or UI automation**: acceptance is the headless suite
  (`gpui_launcher`, `gpui_settings`, smooth-scroll and page-navigation
  tests included).
- Land phases as separate commits on `main` (or squash per phase);
  delete this plan's checkbox trail into `vendor/gpui-kit/README.md`'s
  upgrade procedure.

**Outcome (2026-12-17, done):** `scripts/check.ps1 -Msrv -Audit` green
(MSRV 1.100.1 toolchain present and checked the vendored crates;
audit 0 vulnerabilities / 9 warnings). Release build initially
failed: the Phase 3a inspector prune had left its
`#[cfg(any(feature = "inspector", debug_assertions))]` line above
`mod sizing` in component `lib.rs` — debug masked it, release
excluded the module (fixed in `acc1afb`; all vendored `lib.rs` cfg
lines audited, no other strays). Release exe: **27,943,424 bytes** —
−17.0% vs the 33,674,752-byte pre-migration baseline and −6.1 MB vs
Phase 1's unpruned 34,044,416 (pruned modules/parsers/assets were
retained by the linker before). `scripts/install.ps1`'s build leg is
the identical `cargo build --release --locked` (its line 203), which
succeeded; the full installer was not run (it would quit a running
instance and replace the installed exe — beyond the build-leg scope).
Landed on `main` by fast-forward (per-phase commits preserved); this
plan file is then deleted, with references repointed to
`vendor/gpui-kit/README.md` (full record remains in git history).

## 6. Validation (project-standard commands, from `scripts/check.ps1` / spec/08)

| When | Command |
| --- | --- |
| Before nextest (feature-unification gotcha) | `cargo check --workspace --all-targets --locked` |
| Gate 1 | `cargo fmt --all --check` (vendor tree excluded — §5 Phase 2) |
| Gate 2 | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Gate 3 | `cargo nextest run --workspace --locked` (317 tests at baseline; headless only — never `--doc`, never launch the app) |
| Targeted during pruning | `cargo nextest run --workspace --locked -E 'binary(gpui_launcher) or binary(gpui_settings) or binary(pirsa)'` |
| Audit (release leg) | `scripts/check.ps1 -Audit` |
| MSRV leg | `scripts/check.ps1 -Msrv` (`cargo +1.100.1 check …`) |
| Release leg | `cargo build --release --locked`; `scripts/install.ps1` |

Success criteria per phase: gate green, test count ≥ baseline (no test
deleted to make a phase pass; Tier II test-helper replacement must keep
every existing assertion), no new `cargo audit` vulnerabilities,
release size within noise of baseline unless a phase explicitly
justifies a change.

## 7. Risks and fallbacks (summary)

| Risk | Phase | Likelihood | Mitigation / fallback |
| --- | --- | --- | --- |
| gpui-kit 1.0 incompatibility with Pirsa beyond §3.3 list | 1 | Low (measured §3.2) | Phase 1 is the isolated experiment; fallback = stay on 0.13.0, re-plan re-base |
| Behavior drift from 1.0 (focus-into-view scroll, paste-newline) | 1, 3a | Medium-low | Named tests watch both; accepted changes documented in CHANGELOG |
| Duplicate Windows manifest (GPUI `embed-resource` vs `winresource`) | 1 | Low (works today on gpui-pre) | Loud link failure; adjust feature (`windows-manifest` off on vendored gpui-platform dep) if hit |
| Pruning breaks a hidden component dependency | 3a | **High** (expected, repeatedly) | Leaves-first, one-module commits, compiler as oracle; restore-on-failure per module |
| IME/composition regressions | 3c.7 only | Medium | Last step, largest budget, hybrid fallback (keep vendored base input) |
| Pixel-parity regressions in local Button/Select | 3c | Medium | Tokens come from existing `Palette`; maintainer visual review of the *setting values*, not screenshots (project rule) |
| Vendored tree becomes unmaintainable drift vs upstream 1.x | 2+ | Medium over time | README upgrade procedure; kit 1.x semver promise makes cherry-picks small; Phase 1 keeps a crates.io fallback path documented |
| Fresh-upstream risk: gpui-kit 1.0.0 is 3 days old; official GPUI 0.3.0 is 8 days old | all | Medium | Exact pins (`=1.0.0`, `=0.3.0`), no floating; vendoring itself removes future drift after Phase 2 |

## 8. Decisions needing approval before implementation

- **D1 — Pin style for official GPUI.** Recommended: crates.io exact
  pins `=0.3.0` (mirroring kit 1.0), reproducibility via `Cargo.lock`.
  Alternative: git rev pin to `zed-industries/gpui@531fd5d` (v0.3.0 tag
  commit). Recommend crates.io.
- **D2 — Vendoring base.** Recommended: gpui-kit tag `v1.0.0`
  (`9c586e3`, 2026-12-14) — first release on official GPUI, semver-
  committed. Not `main` (44+ commits ahead and moving).
- **D3 — Trim tier.** Recommended: **Tier I now** (vendor + prune
  modules/assets; keep the real input engine), Tier II as a separate,
  later proposal armed with Phase 3a's actual measurements. Tier II
  now would put the IME rewrite on the critical path of a dependency
  migration — two risks multiplied.
- **D4 — `gpui-fast` in the vendored tree.** Recommended: delete
  dual-backend support from the copy (Pirsa never enabled it; halved
  prune surface). Recorded as a deliberate fork divergence.
- **D5 — Naming.** Recommended: keep crate name `gpui-kit` and all
  `gpui_kit::…` imports (zero Pirsa source churn through Phase 3b).
  Alternative (cleaner long-term, more churn): rename to a Pirsa-owned
  facade crate and import `gpui::` directly — natural only if Tier II
  is chosen, where it happens anyway.
- **D6 — Workspace membership.** Recommended: vendored crates as
  workspace members with lint/fmt exclusion. Alternative: path-only
  deps (less `cargo check --workspace` coverage of the vendor tree).

## 9. Effort summary

| Phase | Estimate |
| --- | --- |
| 0 Baseline + gates | ½ day |
| 1 Engine switch (kit 0.13 → 1.0.0) | ½–1 day |
| 2 Vendor unmodified | 1–2 days |
| 3a Module pruning | 2–4 days |
| 3b Assets trim | ½ day |
| 3c Tier II local components (optional, D3) | 5–10 days (input engine dominates) |
| 4 Dependency hygiene + docs | ½–1 day |
| 5 Validation + land | ½ day |
| **Total Tier I** | **~5–9 days** |
| **Total incl. Tier II** | **~2–3 weeks** |

All estimates assume one-module-at-a-time pruning with the gate as
oracle; the wide ranges are honest — Phase 3a's true cost is set by how
entangled Input/Select's popovers turn out to be, which the textual
closure in §2.3 can only approximate.

## Appendix A — Evidence sources

- Pirsa manifests: `Cargo.toml:63`, `crates/gpui/Cargo.toml:25,30`.
- Registry sources inspected at `~/.cargo/registry/src/index.crates.io-*/`:
  `gpui-kit-0.13.0`, `gpui-component-0.13.0`, `gpui-base-0.13.0`,
  `gpui-pre-0.3.16` (metadata: `zed-rev = 344bcda…`, "unmodified
  snapshot" per Longbridge FAQ), `gpui-fast-0.1.22` (not enabled),
  `gpui-kit-assets-0.13.0`.
- Scratch clones (inspection only, outside the repo):
  `zed-industries/gpui@v0.3.0` (`531fd5d`) for the §3.2 diff and API
  spot-checks; `longbridge/gpui-kit@v1.0.0` (`9c586e3`) for workspace
  layout, LOC counts, and its `=0.3.0` pins.
- Upstream announcements: Zed blog "GPUI Has Its Own Repository"
  (2026-12-09); gpui-kit v1.0.0 release notes (2026-12-14) — breaking
  changes and behavior changes quoted in §3.3; crates.io API for
  `gpui-kit` (1.0.0, 2026-12-14) and `gpui`/`gpui_platform` (0.3.0,
  Apache-2.0, no `rust_version` metadata).
- Project gate: `scripts/check.ps1`, `spec/08-build-test-release.md`
  (§2 duplicates list, §3 gate, §4 headless-test rules).
