# Pirsa Architecture Specification (RFC Series)

**Status:** Living specification — describes the code as of version 0.20.0
plus the `## [Unreleased]` changelog entries. When code and this spec
disagree, the code wins and the spec should be updated in the same change.

**Audience:** a future developer (human or AI agent) who needs to understand
how Pirsa works and add features consistently, without reverse-engineering
the whole workspace first.

**Companion documents:** `README.md` (user guide), `CHANGELOG.md`
(release history), `PLAN.md` (prioritized improvement backlog). This
series absorbed the former design and performance documents: normative
rules and rationale now live in the RFCs below, and historical audit
passes remain only in git history. This series is the single,
normative *how it is put together* reference.

## 1. What Pirsa is

Pirsa is a keyboard-first Windows launcher: a global hotkey (default
Alt+Space) toggles a centered launcher window with four modes — app search,
file search, calculator, and clipboard history — plus a separate Settings
window. It is a single static executable, no installer service, no network,
no telemetry. See [RFC 0003](03-file-index-and-store.md) for why file
search uses a custom in-memory index instead of a database query per
keystroke.

Design goals/constraints (still in force):
open immediately from the global hotkey; show results before the user
finishes typing; stay useful with no network, account, or telemetry;
ship as one executable with no WebView and no runtime installer (also
no MSI, auto-updater, or multi-user service mode); run on Windows 10
and 11; keep the UI responsive while files and Start Menu entries are
indexed. Rendering uses wgpu (Direct3D 12 or Vulkan).

## 2. System map

```mermaid
flowchart LR
    Hotkey["Global hotkey / tray / 2nd launch"] --> Activation
    subgraph Windows["Windows integration"]
        Activation["pirsa-activation\nhotkeys / tray / requests"]
        Platform["pirsa-platform\napps / windows / fonts / shell workers"]
    end
    Activation --> Requests["Request flags + Notify"]
    Requests --> Shell["GPUI shell (crates/gpui/src/shell.rs)"]
    Shell --> Views["LauncherView / SettingsView"]
    Views --> Launcher["Launcher state machine (src/app.rs)"]
    Launcher --> Calc["pirsa-calc (fend-core)"]
    Launcher --> Index["pirsa-index\ndurable store + in-memory snapshot"]
    Index --> Store["pirsa-store"]
    Index --> Fs["pirsa-fs walker + watcher"]
    Launcher --> Platform
    Platform --> Win32["Win32 APIs"]
    Activation --> Win32
```

Dependency direction is one-way, bottom-up. The authoritative edges are the
`[dependencies]` sections of each crate's `Cargo.toml`; the summary:

| Crate | Depends on | Responsibility (one line) |
|---|---|---|
| `pirsa-config` | `fs2`, `toml` only | `settings.toml` types + IO, scope, bindings, themes data, utilities (§6) |
| `pirsa-search` | nothing | In-memory text index, tokenizer, fuzzy matching (§2) |
| `pirsa-rank` | `pirsa-config` | Frecency, match tiers, `ItemId`/`path_key` (§2) |
| `pirsa-core` | config, rank, search | Platform-independent models + app ranking (§2) |
| `pirsa-store` | config, core, rank | Durable entries/usage: snapshot + journal (§3) |
| `pirsa-fs` | config, store | Scan policy, walker, watcher (§3) |
| `pirsa-index` | config, core, fs, rank, search, store | Async index worker + snapshot search (§3) |
| `pirsa-calc` | `fend-core` | Calculator engine wrapper (§7) |
| `pirsa-activation` | config, core | Hotkeys, tray, single instance, request queue (§4) |
| `pirsa-platform` | activation, config, core | Win32 integration: apps, windows, fonts, workers (§4) |
| `pirsa` (root lib) | activation, calc, config, core, index, platform, rank, store | `Launcher` state machine + CLI maintenance (§1) |
| `pirsa-gpui` | root `pirsa`, activation, calc, config, core, platform, **store** | GPUI shell/views + the `pirsa.exe` binary (§5) |

Two edges older crate-graph prose got wrong (verified against the
`Cargo.toml` files): `pirsa-store` also depends on `pirsa-core`, and
`pirsa-gpui` also depends on `pirsa-store` directly (for `EntryMeta` in
file rows).

## 3. Entry points

| Entry | Location | Notes |
|---|---|---|
| Process `main` | `crates/gpui/src/main.rs` | CLI maintenance first (`pirsa::cli::run_from_args`), then panic hook, settings load, `platform::init`, `pirsa_gpui::run_app`. `--show` forces start-visible; also start-visible when the hotkey is unavailable. |
| GUI bootstrap | `pirsa_gpui::run_app` (`crates/gpui/src/shell.rs:328`) | Builds `Launcher::boot_with_scope`, opens the launcher window, attaches the shell request loop. |
| CLI maintenance | `pirsa::cli::run_from_args` (`src/cli.rs:20`) | `--reindex`, `--top-usage [N]`, `--reset-usage [--yes]`, `--add-root`, `--remove-root`, `--list-roots`. Runs before any GUI/single-instance logic. |
| Tests | `cargo nextest run --workspace` | Headless only; see [RFC 0008](08-build-test-release.md). There is no doctest step. |

## 4. Global data flow (the paths everything else hangs off)

1. **User types in the search box** → GPUI `InputEvent::Change` →
   `LauncherView::apply_action(AppAction::QueryChanged)` →
   `Launcher::update(Message::Ui(..))` mutates state and returns a `Task`
   of `Effect`s → the view keeps the selected row scrolled into view,
   executes effects, syncs the input text, notifies. App search recomputes
   synchronously on the UI thread; file search is debounced and runs on
   the index worker; calculator evaluates synchronously (§1, §2, §7).
2. **Hotkey/tray/second instance** → `pirsa-activation` request flags +
   `Notify` → the shell's async loop wakes, drains queued shell commands
   and request flags in a fixed precedence order, and dispatches
   `AppAction`s into the same state machine (§4, §5).
3. **Clipboard change** → tray window's `WM_CLIPBOARDUPDATE` → request
   flag → shell reads text + sequence on the UI thread →
   `Message::ClipboardCaptured` → state machine dedupes/caps/persists (§7).
4. **Async completions** (scan, file hits, launches, persists, folder
   picker, hotkey change) return as `Message` variants carrying a
   generation token; stale generations are discarded (§1, §5).

## 5. Documents in this series

| Document | Covers |
|---|---|
| [RFC 0001 — State machine](01-state-machine.md) | `pirsa` library: `Launcher`, `Message`/`AppAction`/`SettingsAction`, `Effect`/`Task`, modes, generations, persist coalescing, quit drain |
| [RFC 0002 — Search and ranking](02-search-and-ranking.md) | `pirsa-search` text index, `pirsa-core` app ranking, `pirsa-rank` frecency/tiers/ids, file ranking tiers |
| [RFC 0003 — File index and store](03-file-index-and-store.md) | `pirsa-fs` walker/watcher, `pirsa-index` snapshot/service/scan, `pirsa-store` snapshot+journal+generation format |
| [RFC 0004 — Platform and activation](04-platform-and-activation.md) | `pirsa-platform` (app scan/launch, shell worker, window/focus, fonts, folder picker) and `pirsa-activation` (hotkey thread, tray, single instance, request queue) |
| [RFC 0005 — UI shell](05-ui-shell.md) | `pirsa-gpui`: `main`, `Shell`, `LauncherView`, `SettingsView`, rendering/windowing, smooth scrolling, effect execution, keybinding wiring |
| [RFC 0006 — Settings and persistence](06-settings-and-persistence.md) | `pirsa-config`: `settings.toml` sections, `Settings`/`SearchScope`/`BindingAction` types, compiled scope, config lock/atomic write/corrupt repair, history files, window placement reality |
| [RFC 0007 — Calculator and clipboard modes](07-modes-calculator-clipboard.md) | Mode machinery, fend wrapper bounds, calculator history persistence, clipboard capture protocol and history |
| [RFC 0008 — Build, test, and release](08-build-test-release.md) | Workspace/toolchain/profiles, `scripts/check.ps1` gate, nextest, benches, `scripts/install.ps1`, versioning/changelog |
| [RFC 0009 — Building a feature](09-building-features.md) | Architectural principles, dependency rules, extension points, and step-by-step feature recipes ending in tests |

## 6. How to read/use this series

- Changing behavior: read the owning subsystem RFC first, then
  the principles in [RFC 0009](09-building-features.md) §1 that touch it, then the code.
- Adding a feature: start from [RFC 0009](09-building-features.md) §4
  (recipes) and work backwards into the subsystem specs.
- Debugging: §4 above gives the four flows; each subsystem RFC has its
  own flow section plus error-handling and invariants.
- Terminology follows the code: *mode* (Search/Files/Calculator/
  Clipboard), *row*, *tier*, *generation*, *task/effect*, *scope*,
  *snapshot*, *journal*. `Mode` is re-exported as `LauncherMode`.

## 7. Maintenance rules for this spec

- Update the owning RFC in the same change that alters the behavior it
  describes. Protocol/format constants (store versions, file layouts,
  defaults) must be copied from code, not remembered.
- If code behavior is unclear, write “unclear in code” in the RFC
  rather than guessing (see §8 for the current known list).
- Rationale/history for a decision belongs in the owning RFC (superseded
  passes live in git history); link to it instead of duplicating arguments.
- `PLAN.md` is the backlog; RFCs describe what *is*, PLAN.md what
  *should change*. Don't copy backlog items into RFCs as if built.

## 8. Known undocumented/unclear/contradictory areas

Items 1–7 below were found while writing this series and have since been
**resolved** (docs corrected, module renamed, or behavior fixed —
see the owning RFC):

1. ~~Icon extraction worker + icon cache~~ — docs corrected;
   no such code exists (RFC 0004 §7).
2. ~~Window placement claimed persisted in `[window]`~~ — docs corrected:
   placement is computed (centered on foreground monitor), not persisted
   (RFC 0006 §6).
3. ~~`crates/config/src/drives.rs` legacy name~~ — module renamed to
   `index_status.rs`; there is no drive enumeration anywhere
   (RFC 0006 §3.4).
4. ~~Store FORMAT_VERSION vs SCHEMA_VERSION conflated in prose~~ —
   disambiguated in RFC 0003 §4.
5. ~~`CalcSpan` runs in the model~~ — stale sentences removed (RFC 0007 §6).
6. ~~Empty-query `AppHit.score` carried scan position~~ — fixed in code:
   empty-query score is now the frecency boost alone (RFC 0002 §2.3).
7. ~~Hotkey change timeout/cancellation races undocumented~~ — now
   specified end-to-end in RFC 0004 §4.3.

Remaining open questions (unclear in code, flagged rather than guessed):

- Whether the `settings.toml` top-level `version` key gates any migration
  (currently write-only in code; RFC 0006 §7).
- The `open_files`/`open_clipboard` show-via-effect vs
  `open_calculator` show-first asymmetry (works, undocumented in code
  comments; RFC 0005 §11).
