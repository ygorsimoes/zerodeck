# ZeroDeck · Blood performance review

**PR:** `refactor/zerodeck-blood` (Blood workspace at `1811733` plus this review's fixes)  
**Scope:** static audit of the hot runtime/daemon paths, platform/lifecycle packages and apps, with
targeted fixes and native measurements. Off-limits files with in-flight fix workers
(`packages/runtime/cef_cdp/transport.blood`, `packages/platform/storage/*`,
`packages/platform/processes/*`, `apps/release/*`) were **read only**.

## Verdict

The Blood port preserves the Rust contracts and the concurrency caps, and the structural budgets
are not weakened. The largest performance problem is **not algorithmic complexity in one function
only**, but a repeated pattern of rebuilding `Vec`s with `.clone()` inside per-message/per-tick
paths. In `replay.cache` every WS message pruned/evicted by cloning every retained cache entry;
in `daemon.dispatch` every IPC completion cloned and rebuilt the entire pending-call table; in
`inventory.watch` every comparison cloned the whole snapshot; in `replay.dedup_key` every object
member was upserted with a linear scan and every canonicalization cloned `std.json.Value` trees.
Those are now removed or made in-place without changing behavior.

What still compromises the 150 ms / 16 MiB / 1% budgets or the message throughput budget is
documented as **remaining** below: repeated JSON parse/encode per WS message, linear scans over
the replay cache and WS connection vector, per-tick daemon polling of every worker (two recv
syscalls per worker every 5 ms), GPU/CEF transport busy loops in the off-limits file, and
whole-file reads in installer/recover/storage asset paths. None of these are made worse by this
change; the worst clone storms on the WS/RPC path and the O(n²) sorts in pure packages are fixed.

## Findings and fixes

Severity is judged against the daemon budget and hot-path cost, not against line count.
`Fixed` means changed in this review and covered by the existing native test suite.

| Severity | File:line | Cost before | Fix | Budget impact |
|---|---|---|---|---|
| High | `packages/runtime/replay/cache.blood:180` (`prune_expired`), `:213` (`enforce_capacity`), `:480` (`evict_id`), `complete` | Per message: cloned every retained `CacheEntry` (including reply strings) into a fresh `Vec` for prune/remove/evict; `remove_at` cloned all but one entry | In-place `Vec.retain` and `try_remove`; no entry clones in prune/evict/remove | Fixed. Cache-full hit admission **22.5 µs → 2.1 µs**, full admission+completion cycle **122 µs → 22.6 µs** (native dev probe) |
| High | `packages/runtime/replay/dedup_key.blood:97-194` (`canonicalize_node`) | O(n²) selection sort with clones, O(n²) linear `upsert_entry` with clones, deep `Value.clone()` for every list/object child | Moved values out of `Value` once, deduplicated with `std.Map`, single `sort_by` by key, no comparator clones | Fixed. 1 KiB JSON canonicalization **327 µs/492 allocs → 185 µs/311 allocs** per op |
| High | `apps/daemon/dispatch.blood:519,563,507` (`complete_ipc`, `fail_ipc`, `on_disconnect`) | Each IPC reply cloned the pending call, then rebuilt `pending` cloning every other entry; disconnect allocated a new subscriber `Vec` for every pending call even without a match | `pending.try_remove(idx)` moves the completed call out; in-place `retain` for subscribers; removed double clone of `ReplyFrame` into `cache.complete` | Fixed. Pending table cost drops from O(n) deep-clone/rebuild to O(1) removal + shift (n ≤ 1088) |
| High | `packages/runtime/inventory/filepicker.blood:331` (`select_and_sort_entries`) | O(n²) nested-loop sort; each comparison cloned two entries and lowercased both names (allocations per comparison); max entries up to 20 000 | Precomputed lowercase sort key once per accepted entry, `sort_by` with `std.text.cmp`, move entries into output | Fixed. O(n²) allocation-heavy comparisons → O(n log n) with one lowercase copy per entry |
| High | `packages/runtime/gateway_fetch/fetch_client.blood:178,327,575` | Header filter called `find_header` twice per header with cloned fake `HeaderPair` (O(h²) + clones); every read allocated a `max_bytes` scratch `Bytes` and copied; `open_upstream_pinned` cloned the request body (up to 16 MiB) | Direct `recv_upto` into the destination buffer, direct case-insensitive host/content-length check, `move req_body` and `move body` | Fixed. Removes a ≤16 MiB copy per fetch and per-read scratch allocation/copy |
| Medium | `packages/runtime/inventory/watch.blood:301` (`snapshot_changed`) | For every previous stamp, cloned the entire `next` vector and linearly scanned it: O(n²) with O(n) deep copies per row | One `Map<str, FileStamp>` index (first occurrence wins), borrowed `get_view_str` lookups | Fixed. Plugin hot-reload sweep snapshot diff O(n²) → O(n) |
| Medium | `packages/runtime/ws_session/session.blood:343,358,385,422,461,543` | Queue duplicate check scanned 64 + 1024 entries linearly; `finish`/`cancel`/`release_output`/`poll` rebuilt `Vec`s on every call; every call entry cloned an unused `route: str` | `std.Set<u64> active_ids` for O(1) join lookup, in-place `try_remove`/`retain`, removed unused per-call route string | Fixed. 1 KiB masked frame `Session.feed` **13.6 µs/2 allocs → 10.9 µs/2 allocs**; queue operations no longer allocate per call/turn |
| Medium | `packages/runtime/plugins/lifecycle.blood:245,288,322,356` | O(n²) directory sort with clones; O(n²) seen-name/dir `contains` with `.clone()` on every comparison; `order_plugins` cloned `sorted` per configured name | `sort_by`, `std.Set` membership, borrowed loops, in-place move in dedup | Fixed |
| Medium | `packages/lifecycle/trust/trust.blood:513,520,527,585,947` | Three O(n²) sorts with clones; `sort_strings_unique` O(n²) with clones; `accept` cloned the whole `TrustState` into read-only helpers; `parse` cloned the parsed JSON DOM twice | Consuming `sort_by`/`Set` helpers; borrowed helpers; `parse_u64_map_value` borrows the root `Value`; Set-based revocation lookup | Fixed |
| Medium | `packages/lifecycle/backup/manifest.blood:410,649,745` | `validate_manifest` linear `contains` with cloned vectors per file; `plan_restore` cloned `archive_entries` and `root_states` per root and scanned/cloned file inventories O(n²); `to_bytes` cloned root states per root | In-place Set indexes, borrowed manifest validation, indexed observed paths, one sort per file list | Fixed |
| Medium | `packages/runtime/gateway_http/auth.blood:59` | `is_parent_segment` allocated a temp `Bytes` and copied every path segment on every HTTP request | Zero-allocation two-byte normalizer; early exit after third byte | Fixed. Per-request path scan no allocation |
| Medium | `packages/runtime/gateway_http/server.blood:252` | `http.date_header` formatted on every 5 ms reactor tick even when idle | Cache formatted date per Unix second in `GatewayServer` | Fixed. Idle formatting work ~200×/s → 1×/s |
| Low | `packages/platform/network/policy/policy.blood:1514-1557` | Every hop-by-hop/body/credentials header predicate allocated a lowercase copy | Case-insensitive comparisons with existing `eq_ascii_ci` | Fixed |
| Low | `packages/runtime/gateway_fetch/fetch_proxy.blood:205,528` | Scratch copy per client read; new chunk frame buffer per streamed chunk | Direct `recv_upto`; reusable frame buffer | Fixed |
| Low | `apps/installer/host_install.blood` extract loop | Allocated and copied a new 64 KiB `Vec` per archive chunk, then copied into the file buffer | `TarReader.next_data` appends directly to one entry buffer | Fixed (whole-file buffering remains, see below) |
| Low | `packages/lifecycle/journal/journal.blood:245`, `recover_reader:209`, `host_fs/journal_io:192` | Duplicate journal paths checked with linear scans (O(n²) for large journals) | `std.Set<str>` membership | Fixed |
| Low | `packages/lifecycle/host/install_manifest.blood:955` | Uninstall removal plan scanned all manifest entries per fact (O(n·m)) | Path→index `Map` built once | Fixed |
| Low | `packages/runtime/inventory/settings.blood:127,352` | `object_get` cloned entry vector just to search; schema lookup cloned fields per key | Borrowed search/lookup; no clone of entry/schema vectors per key | Fixed |
| Low | `packages/runtime/steam_bundle/bundle.blood:179-202,349`, `steam/qam_mode.blood:25` | Copied entire strings into temporary `Bytes` just to read bytes | Direct `str.byte(i)` / slice; unchanged output | Fixed |
| Low | `apps/daemon/worker.blood:466` | Allocated a new 4 KiB `Bytes` on every worker poll tick (5 ms) | Per-worker reusable `scratch` buffer | Fixed |
| Low | `packages/platform/archives/zip_format.blood:257` | Cloned `raw_name` after all checks | Move into `ZipEntry` | Fixed |

## Hot paths: cost per message in order

1. **Socket read + WS frame decode** (`gateway_http/ws_loop.blood` → `ws_session/frame.blood`,
   `Session.feed` at `ws_session/session.blood:641`): O(bytes) copy/unmask; `wt`/masked payload loop
   is bytewise, header parse is O(1) (measured ~66 ns/header in the native dev probe).
   `Session.feed` allocates `events` and `outbound` `Vec`s per call (2 allocs/frame here) and moves
   the payload buffer into the event. **Complexity: O(frame bytes); allocs: O(1) + payload.**
2. **Inbound JSON parse + route dispatch** (`apps/daemon/dispatch.blood:98`,
   `main.blood:95`): `std.json.Value.parse(text)` builds a DOM (O(message bytes), one allocated DOM),
   then re-encodes `args` (`std.json.encode(v)` at `:136`) into a new string. `scope_from_session`
   no longer double-clones the session string; `FULL_SYNC` call objects are parsed by borrow instead
   of deep-cloning each item. **Still O(message) for parse + O(args) for encode; repeated parse is
   the next structural cost.**
3. **Replay admission + dedup key** (`replay/admit.blood:116` → `admit.blood:140` →
   `dedup_key.blood:201`):
   - `make_dedup_key` parses `args_json` **again** into `Value`, then canonicalizes in O(nodes log nodes)
     after this fix (was O(nodes²) swaps/upserts with deep clones). **Now O(args log args)**.
   - `admit` prunes expired entries with an in-place scan O(entries ≤ 256), finds the key with a
     linear scan O(entries), and inserts/looks up; cache entry clones were removed. **O(entries)**,
     matching Rust's O(entries) `retain` prune but still without Rust's O(1) `HashMap` lookup.
   - `complete` prunes once, scans once for the key, and `enforce_capacity` scans once to find the
     oldest completed entry. **O(entries)** per completion + O(entries) shift on removal.
4. **Coordinator dispatch** (`apps/daemon/dispatch.blood:340`): sync routes complete immediately
   (one cache clone for the reply copy); `loader/call_plugin_method` parses `args_json` again in
   `parse_plugin_call_args` (O(args)) and `loader/get_plugins` parses it again in
   `wants_include_revision`. Pending lookup for reply/discard is linear O(pending ≤ 1088), but
   completion/removal now moves out via `try_remove` and does not clone the table.
   `promote_waiting` scans all pending entries after each completion.
5. **Worker IPC / reply** (`apps/daemon/worker.blood:444,466`): `enqueue_call` builds one JSON line
   O(args), sends non-blocking; `poll` drains stdout/stderr into a reused 4 KiB scratch buffer and
   parses complete lines with `parse_ipc_reply` (DOM parse per reply, O(reply bytes)).
   `pop_line` now uses `std.bytes.find_byte` instead of a manual byte loop.
6. **Outbound WS write** (`ws_loop.blood:838` `enqueue_frame`): currently linear scan and rebuild
   of the connection vector per frame, then one `tx_buf.push_bytes` copy per frame. Frames are
   flushed in `flush_tx_buf`; partial writes compact only when at least half is consumed.

**O(1) / O(n) / O(n²) summary on the message path**

| Stage | Before | After |
|---|---|---|
| Header parse | O(1) | O(1) |
| Frame decode | O(frame bytes) | O(frame bytes) |
| Inbound DOM parse | O(message) + DOM allocs | unchanged (remaining) |
| Dedup canonicalize | O(nodes²) + deep clones | O(nodes log nodes), no deep clones |
| Cache prune/find/insert | O(entries) + entry clones on every scan | O(entries), no entry clones; find still linear (remaining Map index) |
| Pending coordinator lookup/remove | O(pending) scan + O(pending) clone/rebuild | O(pending) scan, O(1) remove/swap-shift, no clones |
| WS connection routing | O(connections) scan/rebuild per frame plus O(conns×events) readiness scan | unchanged (remaining) |
| Filepicker sort | O(n²) with comparator allocations | O(n log n), one key copy/entry |
| Snapshot diff / trust/backup sorts | O(n²) with clones | O(n) Map diff / O(n log n) single sort |

## Measurements

Environment: `zerodeck-blood-dev:0.0.22`, native test engine (`blood test --engine native`, build is
the default dev/native test build, not a release profile). Timings use `std.perf.now_ns()` and
`std.perf.heap_allocs()` inside temporary probe tests (removed before commit) and are per operation
over loops after warmup. Absolute times are not the Steam Deck release budget; deltas show the
removed work.

| Probe | Before | After | Change |
|---|---:|---:|---:|
| `dedup_key` canonicalize 1 015-byte JSON object (22 members) | 327 263 ns / 492 allocs per op | 185 340 ns / 311 allocs per op | −43% time, −37% allocs |
| Replay hit admission with 256 completed entries (cache full) | 22 498 ns / 8 allocs per op | 2 102 ns / 1 alloc per op | −91% time, −88% allocs |
| Replay new-call admission + complete with cache full (eviction cycle) | 122 144 ns / 18 allocs per op | 22 641 ns / 1 alloc per op | −81% time, −94% allocs |
| `ws_session.Session.feed` masked 1 KiB text frame | 13 637 ns / 2 allocs per op | 10 949 ns / 2 allocs per op | −20% time (route/queue changes remove per-call copies) |
| `ws_session.parse_header` 14-byte masked header | 85 ns per op | 66 ns per op | run-to-run variance; O(1) unchanged |

Package test runs (`blood test --engine native <package>`, wall clock includes verdict cache and
native compile state; **not** a runtime benchmark):

| Package | Baseline ms | After ms | Result |
|---|---:|---:|---|
| `packages/runtime/replay` | 12 877 | 2 826 | 12/12 pass |
| `packages/runtime/ws_session` | 2 160 | 2 178 | 12/12 pass |
| `packages/runtime/gateway_http` | 14 626 | 19 466 | 13/13 pass (cache/compile noise) |
| `packages/runtime/gateway_fetch` | 12 489 | 7 830 | 6/6 pass |
| `packages/runtime/inventory` | 1 493 | 1 529 | 5/5 pass |
| `packages/runtime/plugins` | 1 733 | 1 662 | 20/20 pass |
| `packages/lifecycle/backup` | 1 863 | 1 688 | 10/10 pass |
| `packages/lifecycle/trust` | 1 799 | 1 672 | 9/9 pass |
| `packages/lifecycle/journal` | 6 209 | 5 416 | 6/6 pass |
| `apps/daemon` | 11 880 | 11 782 | 9/9 pass |
| `apps/installer` | — | 10 030 | 5/5 pass |

Verification after the final edit:

- `blood check` → `ok: check` (3.8 s warm cache in the container).
- `blood test --engine native` → **394 passed, 0 failed, 0 refused** (43.6 s whole workspace).
- `./tools/check-graph.sh` → fails on **pre-existing** `std.crypto` references outside
  `trust_crypto.blood` in three files: `apps/installer/host_install.blood:43`,
  `apps/release/archive.blood:113`, `packages/runtime/cef_cdp/transport.blood:80,92,101`.
  The latter two are in off-limits worker files; this review did not add or touch any crypto use.

## What remains for the next block

Explicit **TODO(next-perf)** items (registered here, no edits to the off-limits files):

- **TODO(next-perf, off-limits `cef_cdp/transport.blood`)**: `http_get_loopback` (`:673-676`) and
  `cdp_evaluate` (`:1183-1194`) spin on `client.step(Clock.now())` with no wait/sleep between
  `Pending` results; this is a busy CPU loop and should wait on the poller/timer. Also SHA-1
  helpers at `:80,92,101` are the pre-existing `std.crypto` graph violation.
- **TODO(next-perf, off-limits `apps/release/archive.blood`)**: `sort_strings` (`:187-203`) is an
  insertion sort O(n²) with clones in the inner loop; `sha256_file` (`:803`) and manual archive
  collection (`:1229,:1459`) read entire files into memory instead of streaming/chunked hashing.
- **TODO(next-perf, off-limits `packages/platform/storage/*`)**: `OpenedPath.read_all`
  (`safe_path.blood:126-145`) reads whole files (up to 16 MiB per plugin asset request in
  `apps/daemon/assets.blood:55`, which also constructs a fresh `SafePath` per request); add a
  streaming/`pread` path or bounded cached jail at the adapter. `GenerationLayout.manifest_bytes`
  returns a cloned manifest vector (`layout.blood:215`).
- **TODO(next-perf, off-limits `packages/platform/processes/*`)**: `spawn.blood:207-217` allocates
  four `Bytes` buffers and copies path/argv/env on every spawn; reuse buffers only if spawn churn
  becomes measurable (not a per-message path).
- **TODO(next-perf, `apps/daemon/dispatch.blood:99,136,278,300`, `replay/admit.blood:140`,
  `replay/dedup_key.blood:203`)**: WS messages currently parse JSON, re-encode `args`, then reparse
  the exact same `args` in `make_dedup_key`; `loader/call_plugin_method` and `loader/get_plugins`
  reparse them again in `dispatch.blood:278,300`. Carry the parsed `args` view/value or a
  precomputed canonical key through `ParsedCall` (parse once with `std.json.Doc`), which should be
  the biggest remaining per-message win. This is the dominant remaining cost for the 100-call
  workload and `Parser` budget.
- **TODO(next-perf, `packages/runtime/replay/cache.blood:191` and callers)**: `ReplayCache`
  still finds keys by linear scan in `Vec<CacheEntry>`; Rust `ws_sync.rs` uses a `HashMap`. Add an
  index `Map` (or a keyed map with an entry-order vector) so `admit`/`complete`/`complete_ipc` are
  O(1) lookup while keeping the 256-entry capacity/TTL semantics. At capacity 256 the post-fix
  scan is small, but it is on every call and every completion.
- **TODO(next-perf, `packages/runtime/gateway_http/ws_loop.blood:790,838,877`,
  `apps/daemon/main.blood:103`)**: `process_ready` calls `collect_token_flags` for each connection
  against all poll events (O(C×E)); `enqueue_frame` scans/rebuilds the whole `conns` vector per
  outbound frame; `session_of` scans all connections and clones the session string per message.
  Build a token→index/session map once per turn (or store slot ids) and compact connections without
  cloning. Also `WsLoop.process_ready` allocates a fresh `kept` vector each turn.
- **TODO(next-perf, `apps/daemon/main.blood:366-402`, `apps/daemon/worker.blood:466-476`)**:
  the daemon loop runs at a fixed 5 ms tick even when idle, calls `ws_loop.step_at` with a 0 timeout
  when no WS work exists, and `poll_workers` performs two non-blocking recv syscalls per worker per
  tick. Register worker sockets on the poller (or increase the idle tick dynamically) to protect
  the idle CPU ≤ 1% budget; this is the main idle-CPU risk for many plugins.
- **TODO(next-perf, `apps/installer/host_install.blood:267`, `packages/lifecycle/host_fs/fs_ops.blood:319`,
  `apps/recover/recover.blood:285`)**: `sha256_file` reads up to 1 GiB whole into memory;
  `copy_file_durable` in host_fs/recover reads each source file whole before writing
  (`extract_archive` still buffers a whole entry, now without the extra per-chunk copy). Stream
  chunked hash/copy for large archives/backups; the current peak RSS is bounded by entry/archive
  limits but scales with backup size. `sha256_file` is also the pre-existing `std.crypto` graph
  violation in `host_install.blood:43`.
- **TODO(next-perf, `packages/runtime/steam/machine.blood:642,714,783,865,963,978`)**: CEF
  confirm/heartbeat/tab paths clone the full `InjectionAttempt` (four strings) only to compare
  fields; borrow `m.attempt` / compare by reference. Not per render, but repeated on every QAM
  confirmation/heartbeat event.
- **TODO(next-perf, `packages/runtime/ws_session/session.blood:641` and
  `packages/runtime/gateway_http/ws_loop.blood:338`)**: `Session.feed` allocates two `Vec`s per
  decoded frame and the masked payload path is a bytewise `push_byte` loop; keep borrowed outcome
  buffers or a reusable event sink and write masked payload into the reserved slice for a faster
  frame decode. Also `WsLoop.compute_wait_timeout_ns` scans all connections for buffered bytes
  (`:755`) on every turn.

Budget note: this review did not run `just perf` (it measures the Rust release daemon on the host)
and the container native test harness is a dev build, so the release-profile 150 ms startup /
16 MiB RSS / 1% idle CPU numbers are not re-measured here. The changes remove allocations and
copies from the daemon's per-message and per-tick loops and preserve all 394 native tests; the
remaining TODO items above are the work needed before claiming the Blood daemon meets the release
budget on hardware.
