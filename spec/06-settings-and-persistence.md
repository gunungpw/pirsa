# RFC 0006: Settings and Persistence

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/config` (`pirsa-config`), the `%LOCALAPPDATA%\Pirsa`
data directory layout, and the app-level history files. Durable index
storage is RFC 0003 §4; load/save call sites in the state machine are
RFC 0001 §4.3.

## 1. Responsibilities

- Own the single user-editable file `settings.toml` (appearance,
  bindings, file-search scope, frecency tunables) and its
  lock/atomic-write/corrupt-repair protocol.
- Provide the typed settings model with per-field fallback logging for
  hand-edited values.
- Hold the small shared utilities every other crate uses
  (`pirsa_config::util`: `log`, `now_secs`, `path_key`, `lock_recover`,
  `write_atomic`, `data_directory`, noise-name list).

## 2. The data directory

`util::data_directory()` = `%LOCALAPPDATA%\Pirsa` (`LOCALAPPDATA` env,
`util.rs:207-209`). Contents in production:

| Path | Owned by | Format |
|---|---|---|
| `settings.toml` (+ `settings.lock`, `settings.bad-<ts>-<pid>.toml` backups) | `pirsa-config` | TOML, sections below |
| `index.store/` | `pirsa-store` | snapshot + journal (RFC 0003 §4) |
| `clipboard-history.toml` | `src/app/clipboard.rs` | TOML array of `{text, copied_at}`, newest 50, ≤256 KiB/entry |
| `calculator-history.toml` | `src/app/calculator.rs` | TOML array of `CalcResult`, newest 50 |
| `launcher.log` | `pirsa_config::util::log` | `[unix-secs] message` lines, rotates at 512 KiB (delete + fresh) |

There is **no** icons cache directory in current code (see RFC 0004 §7). Usage history lives inside the store, not
in a separate file.

`settings.toml` structure (keys verified in `from_table`/`write_table`
implementations):

- Top-level `version` integer (`VERSION` in `config.rs`, inserted on
  every write by `update_table`).
- `[appearance]`: `font`, `app-name-font`, `category-font` (font keys),
  `theme`, `corner-radius`, `file-result-font-size` (10-24 logical px,
  default 14; drives file-search result row text; out-of-range or
  non-integer values fall back to the default with a log line),
  `animations` (bool, default true; false forces Rune's reduced-motion
  path so transitions, fades, and scroll glides land instantly; merged
  with the OS reduced-motion preference rather than overriding it).
- `[bindings]`: one key per `BindingAction::key()` (RFC 0006 §3), value
  is `KeyChord::storage()` (`ctrl+alt+shift+logo+key`, lowercase).
- `[file-search]`: scope fields (§3) including frecency tunables
  (`frecency-half-life-days`, `frecency-boost`, `empty-query-top-n`).
- `[clipboard]`: `paused` (bool, default false) — clipboard capture is
  skipped entirely while paused (RFC 0007 §3.4).

## 3. Typed model (`crates/config/src`)

### 3.1 `Settings` (`settings/mod.rs:29-41`)

`font`, `app_name_font`, `category_font: FontChoice` (default
`CascadiaMono`), `theme: ThemeChoice` (default `Dark`),
`corner_radius: CornerRadius` (default `Medium`),
`file_result_font_size: u8` (default `14`), `animations: bool` (default
true), `bindings: HashMap<BindingAction, KeyChord>` (defaults from
`BindingAction::default_chord`). Submodules: `fonts.rs` (`FontChoice`),
`themes.rs` (`ThemeChoice` + the single-row-per-theme palette table,
905 lines), `corner.rs` (`CornerRadius` presets square/s/m/l scaling
sm/base/lg/full radii together for cards and controls; the window
corners follow the system setting and are not part of the preset, and a
saved `xl` loads as `l`). Each enum parses from its TOML
key string (`from_key`) with **logged fallback to default** for
present-but-invalid values — a hand-edited typo must not silently
reset appearance without a log line (pattern at `settings/mod.rs:89-120`).
`use_available_fonts` replaces unavailable font choices with an
installed one and reports whether anything changed.

### 3.2 `BindingAction` / `KeyChord` (`keybind.rs`)

- `BindingAction` (`:214-224`): `ToggleLauncher`, `Calculator`,
  `FileSearch`, `Clipboard` (the global chords), `NextFileFilter`,
  `PrevFileFilter`, `Settings`, `Quit`, `Refresh`. `ALL` (`:227`),
  `default_chord()` (`:242`, every action currently has one), `label()`,
  `key()` (TOML key), `is_global()` (the first four — registered with
  Windows, RFC 0004 §4.3; the rest are launcher-local shell bindings,
  RFC 0005 §3).
- `KeyChord { ctrl, alt, shift, logo, key }` (`:13-19`) — the four bools
  *are* the storage representation (deliberate allow at `:11`).
  Construction via `KeyChord::new(key).with_ctrl()…` builders;
  `with_modifiers(...)` is the one funnel for platform-event chords.
  `canonical_key`/`normalize_key` normalize key names (single place —
  RFC 0009 §2). `storage()` is the persisted form; `label()` the
  human form.
- Conflict policy: `Settings::binding_conflicts` (setting a chord
  already used by another action is rejected at record time in the
  state machine, `src/app/keys.rs`), `set_binding` returns whether the
  change applied, `clear_binding` removes.

### 3.3 `SearchScope` / `CompiledScope` (`search_scope.rs`)

`SearchScope` (`:19-35`) fields: `include: Vec<PathBuf>` (explicit roots
only; default = user profile dir), `exclude: Vec<String>` (whole-word
names, `*` globs, `*\suffix` path suffixes — normalized lowercase,
sorted, deduped), `depth` (1–12, default 6, clamped by `set_depth`),
`skip_dotfiles` + `dot_names` (dot/tool artifact names, matched
case-insensitively ignoring the leading dot), and the frecency tunables.
`roots()` (`:142`) dedupes nested roots (sorted by `path_key`).
`fingerprint()` (`:148-170`) is the FNV-style hash that gates index
reuse (RFC 0003 §6) — note the manually bumped `"scope-v2"` semantics
tag at `:161`: **bump it whenever exclusion semantics change**, or
existing indexes will be trusted under new rules.

`CompiledScope` (`:494+`) is the immutable, walker-ready form built
from a `SearchScope` (`CompiledScope::new`, `:503`): `is_excluded(path)`
(`:551`) implements user rules; system-directory anchoring and
ancestor checks live in `pirsa-fs::walker` (RFC 0003 §2.1). The raw
`SearchScope::is_excluded` and the old char-glob were deleted — the
compiled form is the only implementation (byte-wise glob is exact for
`*` on UTF-8; suffix matcher is char-boundary-guarded).

### 3.4 Index status types (`index_status.rs`)

Module holding `IndexPhase { Idle, Building, Ready, Failed }` and
`IndexStatus { phase, entries }` with `is_building()`/`is_ready()`
(no positional bools — invalid states unrepresentable). (Renamed from
the legacy `drives.rs`; there is no drive enumeration in the codebase.)

## 4. Load/save protocol (`crates/config/src/config.rs`)

- **Load once:** `load_settings_and_scope()` (`config.rs:62-68`) parses
  the file a single time and builds both `Settings` and `SearchScope`
  from the same `Table`. `read_table_or_default` logs parse errors and
  yields an empty table (defaults) — load never fails the app.
- **Save:** `update_table(path, |table| …)` (`config.rs:141-168`)
  acquires the advisory cross-process `ConfigLock` (`fs2`
  `lock_exclusive` on `settings.lock`, `:118-139` — released on process
  exit, so a crash cannot strand it), re-reads the file, and merges only
  the caller's section, preserving other sections (settings and scope
  writes share the file safely). Inserts `version`, then
  `write_table` → temp file `<name>.<pid>.tmp` → `util::write_atomic`
  (write + flush + `sync_all` + rename; temp removed on failure).
- **Corrupt repair:** if the on-disk file no longer parses at save
  time, it is renamed to `settings.bad-<unix-secs>-<pid>.toml`
  (`backup_path`, `:170-177`; rename failure is logged, save proceeds
  from an empty table) and the write below produces a fresh valid file.
  A corrupt file therefore bricks saving for at most one write.
- **Test isolation:** production `Launcher` leaves persist paths `None`
  and uses the shared file; `empty_with_scope` sets explicit temp paths
  (`PersistPaths`, RFC 0001 §2.1). Integration tests that must boot the
  real shell use the process-wide override
  `config::set_test_config_path` (serialized because it is
  process-wide; the crate's own unit tests use the
  `pirsa_config::test_support::ConfigTestGuard` wrapper).
  Rule: **tests must never write the installed app's
  real `settings.toml`** (§4 rule).

## 5. Locking and poison policy

Repo-wide policy: `lock_recover`/
`read_recover`/`write_recover` (`util.rs:120-135`) recover from poisoned
locks with the inner value; the one documented exception is
`pirsa-store`'s `Database::lock` (RFC 0003 §4). New lock sites must use
the recover helpers.

## 6. Window placement reality

There is **no persisted window placement** in current code: windows are
centered on the foreground monitor's work area at show/resize time
(`pirsa-platform::window`, RFC 0004 §3.3); per-mode sizes are constants
clamped to the display (RFC 0005 §4.2).

## 7. Invariants, edge cases, limitations

- One `settings.toml`, section-merge writes: two writers (settings UI,
  scope edits — serialized through the single async `PersistState` in
  the app, RFC 0001 §4.3) can never clobber each other's sections.
- Defaults are always available: missing file, missing keys, invalid
  values, and corrupt files all degrade to defaults (with logging);
  there is no “config error” startup state.
- `SearchScope.fingerprint` does **not** include frecency tunables —
  changing them affects ranking only and must not trigger a rescan.
- Loading at startup must stay a single parse; font *files* are never
  read during settings load (only family keys), see RFC 0004 §3.4.
- Open question (unclear in code): whether the `version` key gates any
  migration behavior — current code only writes it; no reader branches
  on it (grep `VERSION` in `config.rs` consumers). Treat as reserved.
