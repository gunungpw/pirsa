# RFC 0003: File Index and Store

**Status:** Living specification — matches code at 0.21.0.
**Scope:** `crates/fs` (walker/watcher), `crates/index` (snapshot, service
loop, scans), `crates/store` (durable snapshot + journal). Scope *types*
live in `pirsa-config` (RFC 0006 §3); ranking semantics in RFC 0002 §2.5.

## 1. Responsibilities

- Maintain a durable, corruption-tolerant index of files under the
  configured roots (`%LOCALAPPDATA%\Pirsa\index.store`) and an in-memory
  snapshot searched per keystroke without disk or lock waits.
- Keep the snapshot current via a debounced filesystem watcher, with the
  index worker thread as the **only writer** (single-writer invariant —
  no store lock contention on the search path).
- Degrade loudly, never silently: corrupt/missing/truncated data forces
  an incomplete index (rescan) rather than an empty-but-“ready” one.

## 2. Components: `pirsa-fs` (scan policy)

### 2.1 Walker (`crates/fs/src/walker.rs`)

- Built on the `ignore` crate walker: `.gitignore`, global git ignore,
  and `.git/info/exclude` are honored; symlinks/junctions are **not**
  followed.
- `walk(roots, &CompiledScope, on_entry)` (`walker.rs`, re-exported in
  `crates/fs/src/lib.rs`): writes are via callback so `scan_entries`
  streams entries without an intermediate clone of the whole tree
  beyond its own `Vec` (see §5.2 for the deferred streaming caveat).
  `walk_one` is the single-root form. Parallel walk (`build_parallel`,
  **4 threads**, per-thread buffers merged on drop) — entry order is
  nondeterministic by design; downstream ranking tie-breaks must stay
  order-independent.
- Exclusion checks: the walker callback checks only the entry's own
  name (`is_self_excluded`) because excluded parents are already pruned
  by traversal; full ancestor checks (`is_excluded_tree`) run once for
  roots and for watcher-event paths. System-directory names anchor at
  drive roots only (a user folder named `windows` deep in a tree stays
  searchable; this changed the scope fingerprint — see §6).
  Depth limit, dot-name skipping, and user excludes come from
  `CompiledScope` (RFC 0006 §3).

### 2.2 Watcher (`crates/fs/src/watcher.rs`)

- `start(roots, Arc<CompiledScope>, sender) -> (RecommendedWatcher, Vec<PathBuf> failed_roots)`
  (`watcher.rs:22-67`): one recursive `notify` watcher per available
  root (missing/non-dir roots are reported in `failed_roots`, not fatal,
  unless *no* root could be watched → `Err`). Event paths wholly inside
  excluded/system trees are dropped before reaching the writer — this
  is the idle-CPU guard against AppData churn.
- Events are reduced to bare paths; the writer re-stats them, so
  platform Create/Modify/Remove/Rename variants need no separate DB
  handlers. Debounce (500 ms from first event) lives in the index
  service, not here (§3.3).

## 3. Components: `pirsa-index`

### 3.1 Snapshot (`crates/index/src/search.rs:22`)

In-memory, replaced wholesale on clear/rebuild and mutated in place on
incremental applies:

- `entries: Vec<Option<Arc<EntryMeta>>>` — stable slots, tombstones on
  remove; compaction (rebuild) when tombstones exceed ¼ of live entries.
- `HashMap<ItemId, u32>` slot map; two `TextIndex`es (names, path keys);
  slot-aligned `names_lower` cache (cleared per slot on remove).
- Mutators: `insert`/`insert_batch` (`:112,117`), `remove`/`remove_batch`
  (`:140,147`) — each maintains both indexes and the lowercase cache.
  Search API: `search` / `search_with_cancel` (`:191,204`), `len`,
  `contains`, `display_for` (usage-list label resolution).

### 3.2 Service loop (`crates/index/src/service.rs`)

One long-lived worker thread (below-normal priority,
`set_below_normal_priority`, `service.rs:813-824`) running the async
`run()` loop (`:414-695`). Public surface is `IndexHandle` (`:186`):
`search_with_token`, `record_launch`, `reset_usage`, `rebuild`,
`status`, `subscribe_status`, `is_worker_alive`, `usage_map` (shared
`Arc<RwLock<HashMap<ItemId, UsageStats>>>` the `Launcher` reads for app
ranking), `shutdown`. Construction: `start(db_path, IndexConfig)`
(`:362`); `IndexConfig::from_scope(&SearchScope)` (`:34`) derives roots,
compiled scope, and the scope fingerprint.

Command enum (`service.rs:44-60`): `Search { term, limit, cancel, reply }`,
`Usage(Vec<(ItemId, UsageStats)>)`, `ResolveLabels { .. }`, `ResetUsage`,
`Rebuild`, `ApplyPaths(Vec<PathBuf>)`, `Shutdown`. Ordering rules the
loop owns (do not scatter when refactoring):

- **Latest-only mailbox:** when a `Search` is received the loop drains
  already-queued commands (`drain_latest_search`); superseded searches
  reply empty immediately, non-search commands are deferred in arrival
  order (no added latency when idle).
- **Usage coalescing:** launch rows journal in batches — flush at 64
  rows (`USAGE_FLUSH_BATCH`), before usage-mutating commands
  (`ResetUsage`/`Rebuild`/`ApplyPaths`), on shutdown, or after a 250 ms
  idle window (`USAGE_FLUSH_WINDOW_MS`). In-memory ranking is unaffected;
  ≤250 ms of launch history is the accepted crash-loss window.
- **Scan exclusivity:** a `SeqCst` `scanning` flag plus a FIFO
  `ApplyQueue` (`crates/index/src/scan.rs:209+`) serialize rebuilds
  against incremental applies — concurrent applies could resurrect
  deleted files. Paths arriving during a scan queue and drain after it.

Startup sequence in `run()`: open store → `ensure_schema` → load usage →
load entries (failure ⇒ empty + `entries_loaded=false`) → build snapshot
→ read `index_complete` + `fingerprint` meta → if complete **and**
fingerprint current **and** entries loaded, publish `Ready`; else spawn
a scan. Then start the watcher (failed roots reported into status/DB)
and the debounce task (500 ms, `WATCH_DEBOUNCE`, measured from the first
pending event so a continuous stream cannot starve the flush). The
watcher/debounce pair survives live scope changes (§7): only the watcher
is replaced, on the same debounce channel.

### 3.3 Scans and incremental applies (`crates/index/src/scan.rs`)

- `scan()` (`:116`): if **no** root is currently a directory (disconnected
  drive), restore prior status and keep serving the old snapshot — a
  missing drive must not wipe a usable index. Otherwise publish
  `Building` with `entries = 0`, walk, and on success `replace_entries`
  then publish `Ready` with the final count. Progress is published every
  4,096 entries (`scan.rs:177-179`) — see the stall-detector caveat (§7).
- `scan_entries()` (`:164`): collects all `Arc<EntryMeta>`s, then
  `store::replace_entries(db, entries, fingerprint, complete)` and swaps
  the snapshot. `complete` is false if any root was unavailable during
  the walk (partial index is stored but flagged incomplete → rescan next
  start). Usage pruning (`prune_usage`) runs only on complete scans.
  Every publish also bumps the status `heartbeat`: at build start, every
  4,096 entries, time-throttled (≥500 ms, checked every 512 entries)
  during the walk, bracketed around `replace_entries`, and on the
  `Ready`/`restore_status` publishes (§7).
- `apply_paths` (`scan.rs:283-357`, the highest fan-out function in the
  index crate): re-stats watcher paths — create/modify = upsert,
  remove = delete path (+ descendants for directories, by path-key
  prefix), rename = remove+create. Store writes and snapshot updates
  are batched and independent of the search path.
- CLI-facing helpers re-exported from the crate root: `reindex`,
  `open_database`, `load_entries`, `load_usage`, `clear_usage`
  (`scan.rs:408-432`); CLI use requires Pirsa closed (writer lock).

## 4. Components: `pirsa-store` (durable format)

Directory `%LOCALAPPDATA%\Pirsa\index.store` (base name `index` resolved
by `pirsa_store::open`, `crates/store/src/lib.rs:241`):

| File | Contents |
|---|---|
| `meta.bin` | magic `PRSA`, format version, generation, roots/scope fingerprint, completion flag, schema version |
| `entries-<generation>.bin` | bincode `EntryMeta` records with header |
| `usage-<generation>.bin` | bincode `UsageStats` records |
| `journal-<generation>.bin` | length+checksum-prefixed incremental records |
| `LOCK` | `fs2` exclusive writer lock (second opener fails) |

**Two version constants, distinct meanings** (a recurring confusion):

- `FORMAT_VERSION = 4` (`crates/store/src/snapshot.rs:31`) — the binary
  file format. Mismatch ⇒ file rejected (entries: rescan; usage:
  discarded with a log line).
- `SCHEMA_VERSION = 3` (`crates/store/src/lib.rs:32`) — the meta-schema
  whose value lives under meta key `schema_version`. `ensure_schema`
  (`lib.rs:276`) bumps it and forces `index_complete=0` (full rescan) on
  any change, rolling meta back if the write fails.

Meta keys are constants (`META_SCHEMA_VERSION`, `META_INDEX_COMPLETE`,
`META_FINGERPRINT`, `lib.rs:35-37`). Public API (`lib.rs`): `open`,
`ensure_schema`, `get_meta`/`set_meta`, `load_entries`, `load_usage`,
`store_usage`, `clear_usage`, `remove_usage`, `remove_paths`,
`replace_entries` (`:431`, transactional: snapshot write → journal
reset, meta complete+fingerprint last), `insert_entries` (`:474`).
`Database` wraps an in-memory `Store` state behind a lock; `lock()` is
the one propagating (non-recovering) lock in the codebase —
`pirsa-store` is the documented exception to the `lock_recover` policy
(RFC 0006 §5). Fault-injection hooks exist for rollback tests
(`lib.rs:208,213`).

Write protocol: serialize borrowed views (`EntriesRef`/`UsageRef`/
`MetaRef`) streaming via `bincode::serialize_into` to a temp file,
`sync_all`, rename; then replace `meta.bin` atomically. Journal records
carry `Arc<EntryMeta>` (byte-identical encoding, no clone). Compaction
when journal exceeds `max(1 MiB, snapshot_len/10)`
(`JOURNAL_COMPACT_BYTES`, `snapshot.rs:33`; threshold at `lib.rs:195`):
writes a new generation, resets the journal. Replay ignores a torn or
corrupt tail (length/checksum mismatch stops replay; the valid prefix
stands). Recovery truncation goes through a fresh write handle
(`set_len` via the append handle is access-denied on Windows).

Decoding is capped at 1 GiB for snapshot/journal reads (bincode limit).

## 5. Control/data flow

### 5.1 Boot → ready (or rescan)

`Launcher::boot_with_scope` → `pirsa_index::start` → worker `run()` (§3.2)
publishes status through `StatusBoard` (a `tokio::watch` cell,
`service.rs:150-182`); the UI polls it via the single-flight 400 ms tick
(RFC 0001 §4.5) and copies it into `Launcher` state. Searches run against
the snapshot regardless of phase.

### 5.2 Full scan

`scan()` → `walker::walk` (parallel, §2.1) collecting `Arc<EntryMeta>` →
`replace_entries` (new generation + meta) → snapshot swap (single
`RwLock` write) → status `Ready`. Deferred by explicit decision:
streaming the scan in chunks instead of collecting all entries first
(deferred by decision; see `PLAN.md`) — borrowed serialization already removed the
deep-clone cost, and chunked replace would change crash semantics.

### 5.3 Incremental change

notify event → path filter (`is_excluded_tree`) → 500 ms debounce →
`ApplyPaths` command → re-stat each path → batched store journal append
(one `sync_data` per batch) + in-place snapshot insert/remove (indexes
updated incrementally, no rebuild).

## 6. Invariants and edge cases

- **Single writer:** only the service worker writes the store/snapshot;
  `Database` lock + `LOCK` file make a second opener fail.
- **Fingerprint gating:** the stored fingerprint is an FNV-1a-style hash
  (`SearchScope::fingerprint`, `crates/config/src/search_scope.rs:148-170`)
  over depth, dotfile skipping, roots (path-keyed), excludes, and a
  manually bumped semantics tag (`"scope-v2"`). Any scope change ⇒
  fingerprint mismatch ⇒ full rescan at next start. Frecency tunables
  are deliberately *not* fingerprinted (ranking-only).
- **No usable root ⇒ keep old index** (§3.3); partial walk ⇒ stored but
  `index_complete=0` ⇒ rescan next start.
- **Case-only renames** cannot duplicate: identity is the lowercased
  `path_key`; display spelling is retained separately in `EntryMeta`.
- **Scope changes apply live**: `Command::UpdateScope` swaps the running
  `IndexConfig`, drops and respawns the watcher on the new roots, clears
  queued applies, and rescans (requeued behind a running scan when one
  is in flight; `ApplyPaths` batches are filtered to the current roots
  so stragglers from the old watcher cannot enter the new snapshot).
  The restart notice remains only when no worker is reachable
  (RFC 0001 §5).
- Watcher coverage gaps are surfaced, not silent: failed roots are
  reported into DB meta/status at startup (`report_failed_roots`).

## 7. Error handling

- Corrupt/missing entries snapshot ⇒ logged, `entries_loaded=false`,
  incomplete ⇒ scan. Corrupt usage snapshot ⇒ discarded with a log
  (never blocks startup). Torn journal tail ⇒ replay stops at the valid
  prefix. Store open/lock failures ⇒ worker logs and marks idle/failed;
  app search keeps working (index is optional to the launcher).
- Scan task panic is caught (`catch_unwind` in `spawn_scan`,
  `scan.rs:75-91`) and degrades to `Failed` with the snapshot count.
- UI-side consequences are specified in RFC 0001 §6. Stall detection is
  heartbeat-based: the UI ages consecutive 400 ms ticks without a
  heartbeat advance (150 ticks = 60 s) while `Building`. A dead worker
  fails the build and stops polling; a live-but-stalled worker is marked
  `Failed` but keeps being polled, so a resumed heartbeat (e.g. after a
  long `replace_entries` write) clears the failure without a rebuild.

## 8. Performance constraints

- Memory scales linearly with entries (slots + 2 indexes + lowercase
  cache) — deliberate trade for lock-free per-keystroke search.
- Searches never touch disk or the store lock; the snapshot `RwLock` is
  held only for the swap/search borrow, never across IO.
- Journal `sync_data` per batch is the durability design; batch callers
  amortize it (usage coalescing §3.2, `insert_entries` chunks).
- Walker self-exclusion only (parents pruned by traversal); one
  timestamp per walk instead of per-file syscalls.

## 9. Known limitations / open questions

- Linear memory + whole-snapshot rebuilds on clear (old capacity
  released on swap). Streaming scans and a deletion index for fuzzy
  matching were deferred by decision (see `PLAN.md`).
- **Stall detection** is heartbeat-based (§7): the worker bumps
  `heartbeat` throughout the walk and bracketing `replace_entries`, and
  the UI ages heartbeat-less ticks while keeps polling a live worker, so
  slow-but-healthy scans no longer false-positive into a stuck `Failed`.
- Watcher follows gitignore semantics of the `ignore` crate; files
  changed while Pirsa is closed are reconciled only by the next scan's
  fingerprint/completeness checks, not by a diff — a completed index
  with a current fingerprint trusts the snapshot until the watcher
  (started at boot) sees new events.
