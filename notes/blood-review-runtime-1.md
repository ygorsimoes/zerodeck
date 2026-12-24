# Blood continuous review — wave 1: runtime core

## Verdict

**NO-GO (blocking findings)** — the pure machines are generally well shaped and well tested, but the
path jail, the native spawn shim, and the production CDP transport currently violate blocking
security/ABI contracts, and several gateway/replay/storage paths drift from the Rust oracle.

## Findings

| Severity | File:line | Finding | Suggested fix | Why it matters |
|---|---|---|---|---|
| Critical | `packages/platform/storage/safe_path.blood:278-348` | `SafePath.open` checks every component with `lstat` and then opens the full path with `open(..., ReadNonBlockNoFollow)`; a writable parent component can be swapped for a symlink between the check and the open. Rust opens every component relative to the previous directory fd with `openat(O_NOFOLLOW)` (`crates/zerodeck-platform/src/safe_path.rs:165-245`). | Expose a reviewed `openat`/`open_mode_os` directory-fd helper in `std.sys.Fs` (or a narrow platform helper), pin the root fd and walk components with `openat`; add an adversarial symlink-swap test. | Escapes the path-jail invariant (AGENTS §4) and can serve/traverse files outside the jail on user-writable plugin roots. |
| Critical | `packages/runtime/cef_cdp/transport.blood:80-111` | `cef_cdp` calls `std.crypto.sha1` for `Sec-WebSocket-Accept` and derives WebSocket keys/mask keys deterministically from a counter and `Clock.now()`. ADR 0023 says `pkg/tls` and `std.crypto` are blocked from the production graph, and `tools/check-graph.sh:44-48` only blocks package dependencies, not `std.crypto` usage. RFC 6455 §4.2.1/§5.3 requires an unpredictable client nonce and masking key. | Move the framing hash behind a reviewed provider or remove `std.crypto` from the production path; take `.Random` (or a reviewed provider) for the WS nonce/mask; make `check-graph.sh` fail on `std.crypto` in production packages unless explicitly allowlisted. | Breaks the migration's "no unaudited cryptography in production" gate and the RFC client framing contract. |
| High | `packages/platform/processes/spawn.c:73-103,225-227` | When the argv buffer is empty (`parse_nul_list` returns `count == 0`, `calloc(1)`), `zc_spawn` sets `argv.items[0] = req.path` but never writes a terminating `NULL`; `execve` then reads past the one-element array. | Allocate `count + 2` pointers for argv or write `items[1] = NULL` when defaulting `argv[0]`; add a C-side/FFI test for empty argv. | Memory-safety defect in the only native process shim; potential crash or arbitrary pointer read in the forked child. |
| High | `packages/platform/processes/spawn.blood:101-116`; `spawn.c:264-281` | `SpawnRequest.new` defaults `pdeathsig: 0` and `new_pgroup: false`, and `spawn.c` only arms `PR_SET_PDEATHSIG` when the value is positive. `apply_process_isolation` (`crates/zerodeck-plugin-host/src/supervisor.rs:1560-1650`) always calls `setpgid` and always arms `PR_SET_PDEATHSIG(SIGTERM)` after credential drop. | Default to `SIGTERM`/own process group for worker requests, or make `SpawnRequest.spawn` fail closed unless a worker request explicitly opts out; add a test that a default request has both. | A supervisor that forgets the builder leaves workers outside the expected group or alive as orphans after daemon death. |
| High | `packages/runtime/ws_session/session.blood:416-421,464-467,493-517` | `max_queued_bytes` only counts `executing_bytes + awaiting_bytes`. `finish` adds arbitrary `out_bytes` to `retained_outputs` with no ceiling, and local close / protocol-error / idle-close paths clear at most the decoder/fragment buffers, leaving awaiting calls and retained outputs accounted forever. | Make admission count all retained bytes (`bytes_retained`, including outputs and fragment buffers), enforce the ceiling before retaining `out_bytes`, and release awaiting/output accounting on every close/error path; prove it with `bytes_retained == 0` after delivery/close tests. | Violates the §5.4 global byte-ceiling requirement and enables memory/retention exhaustion; closed sessions keep quota permanently. |
| High | `packages/platform/storage/durable.blood:42-48,198-240,249-275,296-377` | Explicit modes passed to `open_mode_os` are masked by `umask`. The comment claims Blood has no `std.sys.Fs` chmod API, but `std.sys.set_file_mode(fd, mode)` exists (`std/sys/fs.blood:1834`) and is gated only by `.Fs`. `write_durable` also does not preserve an existing file's mode, unlike Rust `atomic_write` (`crates/zerodeck-platform/src/fs.rs:55-64,128-165`). `create_dir_mode` has the same umask issue. | Apply `std.sys.set_file_mode(fd, file_mode)` before writing/closing (handle `ENOTSUP` only on virtual layers), preserve existing mode for mode-less replacement, and port the `umask 077`/existing-mode tests from `fs.rs`. | Mode `0644` public snapshots become `0600` under `umask 077`; mode-less writes on an existing `0600` secret can widen it to `0644` under normal umask. |
| High | `packages/runtime/gateway_http/auth.blood:216-229`; `gateway.blood:93-141`; `ws_upgrade.blood:210-237` | `is_csrf_exempt` only exempts `/healthz` and `/auth/token`; Rust also exempts GET/HEAD under `/frontend/`, `/static/`, `/locales/`, `/steam_resource/`, `/plugins/load_main/`, plugin bundles, and `/plugins/{name}/...` (`crates/zerodeck-server/src/auth.rs:11-78`). `handle_http_request` checks auth only when `unmatched.status == 404`, so unauthenticated wrong-method requests return `405` instead of Rust's `403`. A bare `OPTIONS` without Origin gets `204` instead of Rust's `405`. `/ws` never validates the `session` query parameter or returns `400 Invalid session` (`crates/zerodeck-server/src/ws/mod.rs:19-37`). | Mirror `csrf_middleware` ordering before route/method results, restore public GET/HEAD prefix exemptions, make `204` only for a real CORS preflight, and validate `session` with `parse_session_param` before upgrading; add tests for unauthenticated `POST /readyz`, public asset GET/HEAD, bare OPTIONS, and invalid `?session=`. | Breaks public asset delivery, changes authorization/error semantics on protected and unknown routes, and drops the session isolation contract at `/ws`. |
| High | `packages/runtime/replay/dedup_key.blood:91-124` | `sort_entries` is an O(n²) selection-style sort and `upsert_entry` scans linearly for every key. A permitted 16 MiB JSON object can force quadratic work before admission on every `CALL`/`FULL_SYNC`. | Use `std.Map`/`std.Set`/sorted collection or sort once with an O(n log n) algorithm; enforce a key-count/entry-byte cap during canonicalization; add a large-object performance test. | CPU denial of service on the admission path with attacker-controlled arguments. |
| High | `packages/runtime/replay/cache.blood:52-58,392-492` | Completed replies are stored up to the 256-entry capacity with no byte accounting or ceiling. The §5.4 note itself flags 256 × 16 MiB as a multi-gigabyte worst case, but `ReplayCache` admits `ReplyFrame` strings unconditionally. | Track retained reply bytes and apply a byte ceiling/eviction policy (or share the admission byte budget); cap one reply as well; test with large replies. | Unbounded memory retention through cached WS replies, defeating the global memory budget. |
| High | `packages/contracts/error.blood:30-60` | `WIRE_ERROR_CODES` is missing `IndeterminateCallOutcome`, which is emitted as `WsErrorDetail.name` in `crates/zerodeck-server/src/ws_sync.rs:26,375-379`; the replay package also defines `InvalidSession`, `InvalidArgsJson`, and `UnexpectedMessageDirection`. `contracts_tests.blood:327` freezes the wrong count at 29. | Add the missing wire code(s), regenerate from/verify against the Rust table, and make the parity test compare the full sorted set rather than a hand-maintained count. | Contract consumers/generators reject a valid daemon error frame and the frozen contract locks in the omission. |
| High | `packages/platform/storage/ownership.blood:1-187` | Only single-entry `check_entry`/`entry_meta` rules are ported. Rust `ownership.rs:70-176` also implements `check_root_only_tree`, `check_secure_ancestors`, `ensure_root_owned_ancestors`, and `non_root_writable_ancestors`; none exist in the Blood tree. | Port the tree/ancestor walk with a pure policy over injected stat/meta facts plus an Fs adapter; add tests for symlinked ancestors, unreadable entries, and root-owned trees. | Root-only plugin execution safety (AGENTS §4) depends on proving the whole tree/ancestor chain is root-owned and not group/world writable. |
| Medium | `packages/contracts/wire.blood:205-245` | `WsMessage.from_json_at` defaults missing/non-integer `type` to `-1` and missing `id` to `0`; Rust `WsClientMessage::from_json_str` (`crates/zerodeck-protocol/src/ws.rs:82-110`) rejects missing `type`, unknown type codes, and missing `id` with distinct `ProtocolError` variants. | Require an integer `type` and variant-specific required fields; preserve exact `ProtocolError` classification; add negative fixtures for missing/non-integer fields and direction-only frames. | Malformed frames can be accepted as id `0` or misclassified instead of failing closed with the Rust error code. |
| Medium | `packages/platform/storage/layout.blood:121-207` | `GenerationLayout.open` checks `release.json` exists/size and returns raw `manifest_bytes`; Rust `GenerationLayout::open` parses it via `ReleaseManifest::parse` and propagates `LayoutError::Manifest` (`crates/zerodeck-platform/src/generation.rs:73-97,131-133`). | Parse and validate the manifest into the layout's typed value (or make the caller's parsed type mandatory before activation); add malformed/oversized manifest tests. | A generation with invalid `release.json` is accepted as structurally valid by this adapter. |
| Medium | `packages/runtime/replay/admit.blood:189-198` | `acquire_or_rollback` immediately aborts the in-flight reservation and returns `TooManyPendingCalls` when the global execution cap is exhausted. Rust waits on the global semaphore until the call deadline and reports `CallTimeoutError` if it expires (`crates/zerodeck-server/src/ws/socket.rs:391-401`). | Model permit waiting with injected time/deadline (or let the adapter wait) and preserve the timeout vs queue-full distinction; do not evict the cache entry until the waiter is actually cancelled. | Global saturation changes error semantics and replay-cache behavior versus the Rust oracle. |
| Medium | `packages/runtime/steam_bundle/bundle.blood:656-701,714-747` | `parse_cdp_tabs_json` and `parse_cdp_version_json` default missing or non-string required fields to `""`/`None`; Rust serde decoding of `CdpTabDescriptor` requires `id`, `title`, `url` strings (`crates/zerodeck-cef/src/tab.rs:91-97`). | Match serde's required/optional/default rules exactly; reject malformed tab/version payloads with `CdpResponse` and add fixtures. | Malformed CDP discovery payloads become plausible empty targets instead of a typed failure. |
| Medium | `packages/runtime/cef_cdp/transport.blood:1266-1334` | `CdpAdapter.apply_page_message` handles confirm/heartbeat by calling machine methods directly and returning an empty decision vector; it never routes through `CefMachine.apply(Event.Confirm/Heartbeat)`, so the event→decision contract (including `Confirmed`) is bypassed. | Route confirmation/heartbeat through `Event`/`apply` (or explicitly emit the corresponding decisions) and test the adapter's decision output. | The daemon loop using the Event/Decision API cannot observe confirmation/heartbeat effects consistently. |
| Medium | `packages/platform/archives/path_guard.blood:1-6`; `zip_format.blood:139-204`; `tar_reader.blood:406-415` | `path_guard.normalize_entry_path` duplicates `storage_pure.enclosed`/`relative_components` with a stale "until storage lands" TODO; ZIP rejects all ZIP64 markers and requires raw UTF-8 names whereas Rust's `zip` crate supports ZIP64/CP437; `finish_source` drains trailing gzip output without an uncapped-output limit. | Reuse `storage_pure` path rules (single authority); explicitly decide and document ZIP64/encoding support or reject with typed reason; bound gzip drain by total decompressed byte budget. | Duplicate path policy can diverge, valid plugin archives fail, and a gzip bomb after the tar terminator can consume unbounded CPU. |
| Medium | `packages/runtime/cef_cdp/transport.blood:526-688,1012-1206` | `HttpGetClient.step`/`WsCdpClient.step` are synchronous busy-spin loops driven by `Clock.now()` with no `Poll`/wait/yield, and `open` performs `Net.connect` before starting the deadline. A stalled loopback peer can burn a core until the 5 s timeout; connect cancellation is not covered by the deadline. | Use `std.sys.Poll`/Poller (or a backoff sleep) between pending turns and a nonblocking/connect-with-timeout path; test stalled connect and stalled response. | CPU starvation in the daemon adapter and a timeout contract that excludes connection establishment. |
| Medium | `packages/runtime/steam/machine.blood:515-541,1137-1149` | `CefMachine.new` always initializes `QamModeState.new(.Auto)` with no initial configured mode/source input; `.SteamMissing` always emits `.Wait`, even in `SafeMode`/`Disabled` where the machine should emit `.Idle`. | Accept the initial `QamMode` (or wire a source state) at construction; mirror `next_decision`'s `Idle` handling for SafeMode/Disabled in `.SteamMissing`; add tests. | Config-driven mode cannot be represented at construction and disabled/safe-mode decisions drift from the oracle. |
| Medium | `packages/runtime/gateway_http/gateway.blood:58-63,115-141`; `ws_upgrade.blood:201-204` | Only `/healthz`, `/readyz`, `/auth/token`, and `/ws` exist; the Rust router registers 18 HTTP patterns (`crates/zerodeck-server/src/routes/mod.rs:63-90`) and 25 WS routes (`ws/dispatch.rs:29-90`). | Implement the remaining route handlers or keep this wave explicitly marked incomplete; drive both route tables from `packages/contracts/routes.blood` and add a parity test. | The gateway slice cannot serve `/fetch`, `/methods`, CEF, or static/plugin routes yet and currently drifts from the frozen route contract. |
| Low | `packages/runtime/gateway_http/auth.blood:170-210` | Host guard checks only the `Host` header (Rust `host_guard` also falls back to URI authority) and accepts only the exact bracketed `[::1]` spelling, while Rust accepts any loopback IPv6 `IpAddr` spelling such as `[0:0:0:0:0:0:0:1]`. | Match Rust's Host/authority fallback and IP parsing, or document the stricter rule and add boundary tests. | Minor DNS-rebinding guard coverage/contract drift. |
| Low | `packages/platform/notify/package.blood:8-12`; `notify.blood:30-39` | The production `ffi` symbol list includes test-only `setenv`, `unsetenv`, `bind`, and `recv`, and the adapter uses eight raw libc symbols instead of `std.sys.Net`/`Env` primitives. | Move test-only symbols to a test helper/package or use std providers; keep the production allowlist to `socket`/`sendto`/`close`/`getenv`. | Unnecessarily broad native audit surface in a production package. |
| Low | `packages/runtime/ws_session/session.blood:402-444,493-517` | `Session.begin_call` treats duplicate ids as `.Join` without reserving a queue slot or counting join waiters/bytes; `Session.close` leaves awaiting calls and retained outputs in place. | Define and account join waiters, and clear/release state on local close (or expose an explicit drain result); add accounting tests. | Queue quota and retained-byte telemetry are incomplete for joined calls and closed sessions. |
| Low | `packages/platform/processes/spawn.blood:15-31` | The private `SpawnReq` struct claims to mirror `zc_spawn_req` but is dead code; the extern call actually passes separate slice pairs and `spawn.c` rebuilds `zc_spawn_req` itself. | Remove it or make it the actual documented layout mapping. | Misleading ABI documentation and dead declarations invite layout mismatches. |

## Incorrectness

- **Path-jail race (`SafePath.open`)** is the most serious correctness finding: the Rust oracle's
  security property comes from `openat` on each component (`safe_path.rs:191-245`), not from
  `lstat` followed by a path open. The current implementation records
  `(dev, inode, inode_hi)` and validates each component, but the sequence
  `lstat(parent)` → `open(full_path)` is still a TOCTOU window. The `resolve` function shares the
  same path-based model for resolution (acceptable for a pure resolution result), but `open` serves
  bytes and must be race-free.
- **Native shim empty-argv OOB (`spawn.c:225-227`)**: `parse_nul_list` allocates `count + 1` slots
  (all zeroed). With empty argv, the default branch writes one pointer into a one-element array and
  there is no sentinel. Fix by allocating `count + 2` for argv or by setting
  `argv.items[1] = NULL` after storing the default path.
- **Worker isolation defaults (`spawn.blood:101-116`)**: the C shim's credential/order logic is
  otherwise correct — `setgroups` → `setgid` → `setuid` → `prctl(PR_SET_PDEATHSIG)` → `getppid`
  (`spawn.c:267-281`), inherited fd is fixed before exec (`spawn.c:249-255`), and both stdout/stderr
  and the error report pipes are created with `O_CLOEXEC` (`spawn.c:183-187`). The gap is that
  `pdeathsig` is optional and defaults to 0, and `new_pgroup` defaults false; the supervisor oracle
  always arms `SIGTERM` and calls `setpgid`. Do not rely on callers remembering both builders.
- **`ws_session` accounting (`session.blood:416-421,464-467`)**: the §5.4 model requires counting
  retained bytes in the same place that decides admission and refusing before allocating a copy.
  Currently only queued call arguments are counted; `out_bytes` is added after execution with no
  check, and `discard_all_outputs`/`release_output` are the only ways out. Close paths also do not
  clear `awaiting`/`retained_outputs`. This is both a budget escape and a state-machine cleanup bug.
- **Durability mode fidelity (`durable.blood`)**: the implementation is otherwise on the right
  APIs (`write_durable`/`write_atomic`/`open_mode_os`/`rename_os`/`sync_dir_os`, close-before-rename,
  temp cleanup), but explicit mode is only passed to `open_mode_os` and is therefore filtered by
  `umask`; `std.sys.set_file_mode(fd, mode)` exists in 0.0.22 and is usable with the package's
  `.Fs` ceiling (`std/sys/fs.blood:1834`). Add the Rust `umask 077` and existing-mode tests
  (`crates/zerodeck-platform/src/fs.rs:108-165`) and apply `set_file_mode` to temp descriptors
  (with an explicit virtual-layer fallback only for `ENOTSUP`). `create_dir_mode` should follow the
  same rule for explicit directory modes.

## Contract drift vs Rust

- **Auth/CORS/route ordering (`gateway_http`)**: Rust applies `csrf_middleware` to the router before
  method/route outcomes, with public GET/HEAD prefixes and exact paths (`auth.rs:11-109`). Blood's
  `is_csrf_exempt` only has exact paths (`auth.blood:216-222`), and its 404/405 branch only
  authorizes 404 (`gateway.blood:115-127`). Bare `OPTIONS` is answered with `204` before route
  matching (`gateway.blood:110-114`) instead of only for preflight. The `/ws` route omits
  `parse_session_param` validation and the 400 response (`ws/mod.rs:30-32`). The current route list
  is a 4-route slice, not the 18-route contract.
- **Contracts drift**:
  - `contracts/error.blood:30-60` misses `IndeterminateCallOutcome`; replay also introduces
    `InvalidSession`, `InvalidArgsJson`, and `UnexpectedMessageDirection` that are not reconciled
    with the wire/error table.
  - `contracts/wire.blood:205-245` defaults missing `type` to `-1` and missing `id` to `0`, while
    Rust rejects both with `ProtocolError` (and `ReceivedResponse` explicitly requires `id`).
  - `contracts/version.blood` empty placeholders are intentional for commit 05b, but the route,
    error, and limit tables are already live and should be single-sourced.
- **Replay admission**: the 9-row table in `admit.blood:99-115` is covered by tests and matches the
  Rust cache states for ACK/Replay/Join/Indeterminate, TTL from completion, capacity 256, and the
  safe-route allowlist. The remaining drift is the immediate global-cap rejection in
  `acquire_or_rollback` (`admit.blood:189-198`) versus Rust's deadline-bounded wait, and the lack
  of a reply-byte budget in `cache.blood`.
- **Generation layout**: Rust parses `release.json` and returns `LayoutError::Manifest`; Blood
  stops at raw bounded bytes (`layout.blood:121-207`). Either parse in this adapter or make a
  parsed manifest mandatory at the next layer with a typed failure.
- **CDP JSON**: `parse_cdp_tabs_json`/`parse_cdp_version_json` are looser than serde
  (`bundle.blood:656-747`); malformed payloads should produce `CefError::CdpResponse`, not empty
  fields. `CdpAdapter.apply_page_message` bypasses `Event`/`Decision` for confirm/heartbeat
  (`transport.blood:1309-1328`).
- **Host guard**: `auth.blood:170-210` is stricter on IPv6 spelling and does not inspect URI
  authority when `Host` is absent, unlike `crates/zerodeck-server/src/auth.rs:113-147`.

## Blood idiom / loucura de efeito (`needs`/`fails`/`caps`/`provide`)

- The pure `caps: []` packages (`ws_session`, `replay`, `steam`, `steam_bundle`, `contracts`) and
  deterministic injected-time APIs are the right Blood shape; tests provide `std.sys.MemFs`/fake
  interfaces instead of real I/O. Keep that separation.
- **`cef_cdp` breaks the effect boundary**: it is a `.Net`/`.Clock` adapter but calls
  `std.crypto.sha1` (and needs `Random` semantically for RFC 6455 masking). The package's own
  comment explains the deterministic workaround instead of asking the graph/ADR owner for a
  reviewed provider or capability. `tools/check-graph.sh` should enforce the rule it documents
  (currently it only scans package deps for `tls`/`jwt`/`bls`/`secp256k1`, never `.blood` source
  for `std.crypto`).
- **`platform/notify`** declares eight raw FFI symbols in the production package, including
  test-only `setenv`/`unsetenv`/`bind`/`recv`; one auditable service is reasonable, but split the
  test-only surface and prefer `std.sys` services where possible to keep the symbol allowlist
  minimal.
- **`gateway_http/package.blood:13-20`** must declare the full `pkg/http` capability ceiling
  (`Clock, Fs, Net, Process, Random, Scheduler`) despite the code using only `Net`/`Clock`, because
  `pkg/http` declares the union. That leaks greater authority to the gateway package than the
  architecture's `Net, Clock` target. Consider isolating the pure auth/CORS/path helpers in a
  `caps: []` package and keeping the `pkg/http` adapter in a narrow package, or move the HTTP
  host helper into `platform/network` so the gateway itself does not need `Process`/`Random`/`Fs`.
- **`std.crypto` gate missing**: `packages/runtime/gateway_http` correctly avoids token hashing
  with pure byte folding; `cef_cdp` should meet the same standard or carry an explicit reviewed
  exception. Also `processes`/`notify` are the only `ffi` packages, which matches the ADR, but
  `check-graph.sh` only checks `ffi` is under `packages/platform/*` rather than the exact allowlist
  packages/symbols.
- **`std.sys.set_file_mode` oversight** (`durable.blood:42-48`): the comment asserts a missing API
  that actually exists at the pinned toolchain; using it keeps durability under `.Fs` without
  `Libc`/FFI.

## Performance/limites

- `replay/dedup_key.blood` O(n²) canonicalization and `replay/cache.blood` uncapped reply retention
  are the two clearest admission-time resource risks; both operate on attacker-controlled WS
  payloads before or around execution.
- `ws_session` currently bounds a single message/frame and queued arguments, but not retained
  replies/outputs across a connection; the §5.4 model explicitly expects an aggregate byte budget
  counted at admission.
- `archives/tar_reader.blood:406-415` drains the gzip stream after the tar terminator with no output
  cap; bound the total decompressed bytes even after the archive terminator.
- `cef_cdp` busy-loops in `step` with `Clock.now()` and has no poll/wait/backoff; in a daemon used
  alongside the HTTP reactor this must cooperate with `std.sys.Poll`/Poller or a blocking wait.
- `ws_loop`/`ws_session` include good deterministic deadline tests; keep the `next_deadline_ns`
  calculation and `Poller` timeout logic aligned when the byte budget is expanded.

## Organização/estrutura de pastas

- `packages/platform/storage/pure/package.blood` is a nested package named `storage_pure` in a
  folder called `pure`; every sibling package name matches its directory leaf. Either rename the
  folder to `storage_pure` (as a sibling or clear nested name) or fold the pure file into a package
  whose name/path are unambiguous. It also adds an unlisted package relative to the §5.2 package
  map; document it in the ADR/graph table if intentional.
- `packages/runtime/gateway_http` differs from the §5.2 name `runtime/gateway`; `steam_bundle` and
  `cef_cdp` add two runtime packages beyond the §5.2 sketch (allowed by the 08b spec, but the
  package map/ADR should record the final names and counts).
- `packages/platform/archives/path_guard.blood:1-6` still says storage is not on the branch and
  duplicates `storage_pure.enclosed`; remove the stale TODO and depend on the shared pure domain
  (or move the rule to one pure package). Runtime packages `ws_session`, `replay`, `steam`, and
  `archives` currently do not depend on `packages/contracts`; route codes, limits, error names,
  and replay allowlists are repeated in each package and can drift. Use `contracts` as the single
  source where dependency direction allows.
- `packages/platform/processes/spawn.blood:15-31` has an unused `SpawnReq` declaration; keep only
  the actual slice-based FFI surface or use `SpawnReq` for the documented layout.
- Package versions are inconsistent (`0.1.7` in storage/ws_session/steam vs `0.1.0` in
  replay/steam_bundle/cef_cdp, absent in contracts); align with the release/version generator
  policy rather than hand-maintaining per package.
- Tests follow the `*_tests.blood` convention and are well organized; contracts' explicit batch
  manifest is valid per the packages guide.

## O que falta para o PR fechar o bloco

1. Make `SafePath.open` race-free with descriptor-relative opens (and test a concurrent symlink
   swap), and port the ownership ancestor/tree checks from `ownership.rs:70-176`.
2. Remove or formally review all production `std.crypto` usage in `cef_cdp`, replace deterministic
   WS nonces/mask keys with the intended random capability/provider, and enforce the rule in
   `tools/check-graph.sh`.
3. Fix `spawn.c` empty-argv termination and make worker isolation defaults (`PR_SET_PDEATHSIG
   SIGTERM`, own process group) match `apply_process_isolation`; add the privileged/leak/race
   acceptance cases on the real Linux path.
4. Complete the §5.4 byte accounting in `ws_session` and replay reply storage, add the missing
   close-path cleanup, and prove the aggregate budget with tests.
5. Restore gateway auth/CORS/Host/`session` parity and finish the remaining 14 HTTP routes plus WS
   dispatch; add contract-parity tests for unauthenticated wrong methods, public asset GET/HEAD,
   bare OPTIONS, invalid session, and HEAD/preflight behavior.
6. Fix durability mode application/preservation using `std.sys.set_file_mode` and port the Rust
   umask/existing-mode tests; parse `release.json` in `GenerationLayout` (or make it mandatory).
7. Reconcile `contracts/error.blood` and `contracts/wire.blood` with the Rust error/message tables
   and wire the runtime packages to `contracts` rather than duplicating constants.
8. Replace quadratic dedup canonicalization and add bounds/performance tests; rerun the full
   Blood check/test and `tools/check-graph.sh` in the pinned 0.0.22 container (this review was
   static; no implementation was changed).

**Melhores melhorias de arquitetura que valem mais que o fix:** turn the security invariants into
enforced compile/graph boundaries rather than prose — make `std.crypto` and `ffi` symbol lists
fail `check-graph.sh` unless an allowlisted provider package owns them; make `contracts` the
generated, single source of route/limit/error/dedup tables consumed by runtime packages; and make
the byte budget a first-class shared authority in the runtime (counting connection buffers, queued
calls, replay entries, and replies in one place) so admission, caching, and close paths cannot
drift independently.
