# RFC 0002: Search and Ranking

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/search` (`pirsa-search`), `crates/rank` (`pirsa-rank`),
`crates/core` (`pirsa-core`) ranking, and the ranking half of
`pirsa-index::Snapshot` search (`crates/index/src/search.rs`; storage and
worker machinery in RFC 0003).

## 1. Responsibilities

- Tokenize names/paths once at insert time and answer exact/prefix/
  one-edit-fuzzy queries without per-keystroke vocabulary scans.
- Rank identically-shaped candidates for apps and files through one
  shared formula (tier ≫ text score ≫ frecency boost) so the two modes
  cannot drift.
- Keep every query path allocation-bounded and cancellable at the leaf
  (RFC 0009 §1 principles 1–3); retrieval is always top-K, never
  sort-then-truncate over the full candidate set.

## 2. Key components

### 2.1 `pirsa-search` — token index (`crates/search/src/lib.rs`)

- `words(text) -> Vec<&str>` (`lib.rs:18`): splits on any
  non-alphanumeric character, dropping empty pieces. There is **no
  camelCase splitting**; callers lowercase before indexing (and
  `TextIndex::insert` lowercases again internally, `lib.rs:113`).
  `insert` additionally synthesizes an **acronym token** (first letter
  of each word, for queries like `vsc` → “Visual Studio Code”,
  `lib.rs:126-146`).
- `TextIndex` (`lib.rs:33`): inverted index over numbered slots.
  `insert(slot, text)` (`:105`), `remove(slot)` (`:163`, lazy via slot
  generation bump — stale postings are skipped at query time and purged
  on rebuild/compaction), `live_len()` (`:55`).
- `Candidate { slot, score }` (`lib.rs:26`): query hits carry a text
  score; exact/prefix/fuzzy phases merge per slot.
- `search(needle, max_candidates)` (`:196`) and
  `search_with_cancel(needle, max_candidates, cancel: &AtomicBool)`
  (`:204`): multi-word queries require **every** word to match (AND
  semantics); each word tries exact → prefix → one-edit variants, with
  substring lookup via a per-token trigram index (rarest-trigram
  posting + `contains` verification, `lib.rs:37-42`) instead of a
  whole-vocabulary scan. Cancellation is polled inside the scan so a
  superseded keystroke stops paying for stale work, not just stale
  results.
- Fuzzy variants are generated into a reused buffer (no per-variant
  `String`/`Vec<char>` allocation); ASCII path uses byte variants,
  non-ASCII uses an allocation-free one-edit check including adjacent
  transpositions. Dedupe is by token id on hits only.

### 2.2 `pirsa-rank` — shared ranking primitives

- **Tiers** (`crates/rank/src/matching.rs`): `match_tier(name, needle)`
  on a lowercased name — 5 exact, 4 name-prefix, 3 word-prefix,
  2 substring, 1 (no name match; used for path-only file hits).
  `combined_score(tier, text_score, boost)` (`matching.rs:25-27`):
  `tier * 1_000_000 + min(text_score * 10_000, 999_999) + boost`.
  `top_k(items, limit, order)` (`:11`): `select_nth_unstable_by` +
  truncate + sort survivors; `limit == 0` means unlimited (call-site
  guard, kept deliberately).
- **Frecency** (`crates/rank/src/frecency.rs`): `UsageStats`
  (launch_count, first/last seen), `FrecencyConfig::from_scope`
  (half-life days + boost scale from `[file-search]` settings),
  `raw = ln(1+count) · 0.5^(age/half_life)` with a zero-launch fast
  path, `normalized = clamp(raw/5, 0, 1)`, `boost_points` ≤
  `MAX_BOOST_POINTS` (10,000 × scale; default max boost 5,000 points —
  three orders below the 1,000,000 tier gap, so usage can never beat a
  better tier). `record(stats, now)` increments on launch.
- **Ids** (`crates/rank/src/ids.rs`): `ItemId(Arc<str>)` newtype with
  manual `serde` delegating to `str` (on-disk bincode bytes identical
  to the pre-newtype string encoding — pinned by
  `item_id_encoding_matches_plain_string`). `app_item_id(key)` →
  `app:<search_key>`; `file_item_id(path_key)` → `file:<key>`;
  `file_item_id_from_display` builds the same id from a display path in
  one allocation. `path_key(path)` (in `pirsa-config::util`, re-exported
  here): lowercased, backslash-normalized config/filesystem key.

### 2.3 `pirsa-core` — app ranking (`crates/core/src/search.rs`)

- `rank_apps(apps, query, usage, config, generation, limit) -> Vec<AppHit>`
  (`search.rs:124`). `AppHit { index, score, frecency }` (`:17-24`)
  points back into the caller's `apps` vec.
- **Index cache:** a process-wide `OnceLock<Mutex<Option<Arc<AppSearch>>>>`
  (`search.rs:32`). The cache key is a cheap fingerprint — caller
  generation + slice length + slice pointer + sampled item ids
  (first/middle/last) (`fingerprint`, `:42-55`) — deliberately *not* a
  full hash of every name per keystroke. The `Arc<AppSearch>` is cloned
  out and the mutex released before searching, so search never blocks
  on the cache lock.
- **Empty query:** single frecency pass over all apps, capped at
  `min(limit, config.empty_query_top_n)` (`search.rs:140-163`); order
  is raw frecency descending, then scan position ascending. The
  returned `AppHit.score` in this path is the frecency boost alone
  (`boost_points(normalized)`, i.e. tier 0 / text 0 in combined-score
  terms, `:167-175`); ordering is by raw frecency (vec order remains
  authoritative where the boost saturates at the clamp). Runs
  synchronously on every mode entry/query clear.
- **Non-empty query:** text-index candidates (capped at 4,000,
  `:179`) are scored with
  `combined_score(match_tier(name_lower, needle), text_score, boost)`;
  ties break by `search_key` ascending (`:213-219`) for a fully
  deterministic order.

### 2.4 Models (`crates/core/src/model.rs`, `results.rs`)

- `AppEntry` (`model.rs:21`): name, `LaunchTarget`
  (`Shortcut(PathBuf)` | `Executable(PathBuf)` | `Shell(String)`, `:10`),
  precomputed `search_key`/`name_lower`/`item_id` at construction.
- `ScanResult { apps, warning }` (`:231`) — the scan worker's output
  contract (RFC 0004 §3).
- `ResultRow::{App, File, Clipboard}(index)` (`results.rs:9`) — the
  unified row model every mode renders (RFC 0001 §2.5).
- `FileCategory` + `file_category`/`file_kind_label` (`model.rs:79,90,190`)
  — extension-based file-type filter/labels shared by index rows and UI.

### 2.5 File ranking (`pirsa-index::Snapshot::search_with_cancel`)

Same tier model over two `TextIndex`es (names, path keys) plus a
slot-aligned lowercase-name cache built at insert. Name matches use the
indexes; path-only matches enter at tier 1. An admissible prune skips
candidates whose maximum possible score (`boost_points(1.0)` as bound)
cannot beat the current top-K heap minimum — before any frecency lookup
or `Arc` clone. Empty file queries order by raw frecency, then mtime;
the count shown is `empty_query_top_n` (default 20). Full snapshot
machinery: RFC 0003 §3.

## 3. Control/data flow (one keystroke)

App search (synchronous): query → per-word index search →
candidate merge (max text score per slot) → tier + boost via
`combined_score` → `top_k(limit)` → `AppHit`s → `Launcher` maps to
`ResultRow::App`. File search: same shape on the worker against the
snapshot, debounced 40 ms and cancellable end-to-end (RFC 0001 §4.1).

## 4. Invariants

- Tier dominance: no frecency boost can outrank a higher tier
  (1,000,000 spacing vs ≤999,999 text + ≤10,000 boost per tier band —
  note the text term is capped *inside* the band).
- Every query word must match somewhere (name index for apps; name or
  path index for files). There is no OR fallback except the app
  letters-in-order subsequence fallback (§5).
- `ItemId` bytes are a compatibility surface: format changes to ids or
  `path_key` silently break usage history and index fingerprints;
  equivalence tests pin display-derived vs path-derived file ids.
- Cache correctness relies on callers bumping `generation` whenever the
  app list is replaced; the sampled-id fingerprint is a guard, not a
  proof (see §8).

## 5. Edge cases and fallbacks

- **Letters-in-order fallback (apps only):** if the index returns no
  candidates at all, `subsequence_candidates`
  (`core/search.rs:86-108,181-186`) matches apps whose alphanumeric
  name contains the query's alphanumeric characters as a subsequence
  (e.g. `vscode` → “Visual Studio Code”), at text score 1 — but still
  tier-scored and frecency-boosted through the same
  `combined_score` path (`:197-201`), so ordering among fallback hits
  uses the normal rules. This is the *only* OR-like path; it does not
  apply to file search.
- **Empty/whitespace query:** apps → frecency order (above); files →
  top-N frecency/mtime; calculator/clipboard handle their own empty
  states (RFC 0007).
- **limit == 0** means unlimited in `top_k` (see §2.1) — callers that
  display rows pass a real limit; do not “fix” this guard casually.

## 6. Performance constraints

- Query cost must not scale with vocabulary size per word (no
  per-keystroke index rebuilds beyond the fingerprint check; no
  per-candidate string allocation — lowercased names are precomputed
  on `AppEntry`/`Snapshot`).
- Common-token postings can reach tens of thousands of candidates;
  top-K selection and the admissible prune exist precisely for this
  (RFC 0009 §1 principles 2, 7). Benches: `crates/search/benches/text_index.rs`
  (20k entries), `crates/index/benches/snapshot_search.rs` (50k),
  `crates/core/benches/rank_apps.rs` (300 apps, cold generation per
  iteration). A SymSpell-style deletion index and mid-scan truncation
  were explicitly deferred (revisit only with bench evidence
  beating the recorded no-match figure below).
- **`rank_apps` budget:** the synchronous UI-thread ranking stays
  on-thread until the bench exceeds a recorded budget of **≤ 2 ms per
  keystroke at 300 apps** (cold generation, so the index rebuild is
  included). Recorded baseline (2026-12-24, rustc 1.102.0-nightly,
  Windows NT 10.0.26300.0, Criterion defaults via
  `scripts/bench.ps1`): empty query median 19.6 µs, exact word median
  624.7 µs, fuzzy median 634.8 µs — well inside budget. Re-measure with
  `scripts/bench.ps1` before revisiting the off-thread option
  (`spec/08` §6, `PLAN.md`).

## 7. Error handling

Search has no fallible API: no-match is an empty result, cancellation
returns empty (the generation check on the caller side makes this
harmless), unknown ids simply miss the usage map (boost 0).

## 8. Known limitations / open questions

- There is no camelCase splitting anywhere in app tokenization
  (`words` splits on
  non-alphanumeric only, `crates/search/src/lib.rs:18-22`); the
  letters-in-order fallback runs only when the index returns zero
  candidates and is then scored by the normal combined-score path
  (`core/search.rs:181-201`).
- The app text index is owned by the launcher state machine
  (`AppIndex` in `crates/core/src/search.rs`), built together with
  the app list in `apply_scan` (`src/app/results.rs`) and passed to
  `rank_apps` explicitly — there is no global fingerprint cache, so a
  list and its index can never disagree. (Previously a process-global
  cache keyed by generation + slice pointer + sampled ids.)
- Memory scales linearly with indexed entries (deliberate; RFC 0003 §7).
