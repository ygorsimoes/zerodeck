# Blood Test Inventory, Property Coverage & Parity (bloco 14c)

- **Date:** 2026-12-24
- **Branch:** `ygorsimoes/zd-tests2` (PR #127, base `refactor/zerodeck-blood`)
- **Base commit:** `1811733` (before this work)
- **Toolchain:** Blood `0.0.22 (#22a8a91f, store vintage #97d9c993)` in
  `zerodeck-blood-dev:0.0.22` (and `:0.0.22-verify`, which carries `git` for package fetch).
- **Container command used:** as documented in `tools/blood/README.md`, with the host package cache
  mounted read-only (`-v /root/.cache/blood:/root/.cache/blood`) because a clean container has no
  network-fetched `pkg/verify` cache.

## 1. Before/after suite summary

| Metric | Before | After | Delta |
| --- | ---: | ---: | ---: |
| `*_tests.blood` files (repo only) | 42 | 55 | +13 |
| `test "..."` cases | 394 | 436 | +42 |
| `verify.property` blocks | 0 | 16 | +16 |
| Seeded fuzz-entry tests (`(seed: u64, word: u64)` / `(seed: u64)`) | 0 | 2 | +2 |
| Rust-parity tests added | 0 | 24 | +24 |
| Fixture files with a Blood equivalent | 26/26 (already existed) | 26/26 | 0 missing |

Baseline command (before edits):

```text
ok: check
ok listed=0 picked=394 executed=394 passed=394 failed=0 skipped=0 refused=0
ELAPSED=50s RC=0
```

Post-change targeted checks/tests (all packages changed by this block):

```text
blood check <each changed package>          -> ok: check (10/10 packages)
blood test --engine native \
  packages/runtime/ws_session packages/runtime/replay packages/contracts
  -> ok listed=0 picked=53 executed=53 passed=53 failed=0 skipped=0 refused=0
blood test --engine native \
  packages/platform/archives packages/lifecycle/recover_reader \
  packages/lifecycle/journal_fs tools/dto-gen packages/lifecycle/admin \
  apps/release packages/lifecycle/trust packages/lifecycle/selection \
  packages/lifecycle/journal
  -> ok listed=0 picked=107 executed=107 passed=107 failed=0 skipped=0 refused=0
```

Final full-workspace run is recorded in section 11.

## 2. Package audit (tests per package)

All counts are `blood test --list` / `test "..."` cases in sibling `*_tests.blood` files.
"Boundary/error" means the package suite asserts at least one rejection, limit, overflow, missing
field, rollback, quota, path-escape, stale-marker or negative path. No package was found with a
happy-path-only suite; several have a few individual tests that are happy-path-focused (section 4).

| Package | Test files | Tests before | Tests after | Boundary/error | Property / fuzz / parity added |
| --- | ---: | ---: | ---: | --- | --- |
| `apps/cli` | 2 | 36 | 36 | yes (usage/conflict/exit codes/traversal) | — |
| `apps/controller` | 0 | 0 | 0 | **no tests** (bootstrap shell) | — |
| `apps/daemon` | 2 | 9 | 9 | yes (arg errors, asset traversal, unknown route) | — |
| `apps/installer` | 1 | 5 | 5 | yes (validation, TTY, divergence, drift) | — |
| `apps/recover` | 1 | 12 | 12 | yes (missing/empty/corrupt UUID, limit, symlink escape) | — |
| `apps/release` | 4 | 17 | 22 | yes (archive mutation, checksum, marker abort, version) | +5 Rust parity |
| `apps/signer` | 0 | 0 | 0 | **no tests** (bootstrap shell) | — |
| `packages/contracts` | 3 | 11 | 22 | yes (null/absent args, unknown type, limits, reject) | +3 properties, +8 Rust parity |
| `packages/lifecycle/activation` | 1 | 18 | 18 | yes (10 checkpoints, rollback, invalid request) | — |
| `packages/lifecycle/admin` | 2 | 11 | 18 | yes (299/300/301, 899/900/901, replay, shape) | +7 Rust parity |
| `packages/lifecycle/backup` | 1 | 10 | 10 | yes (schema, size, sha, traversal, abort) | — |
| `packages/lifecycle/boot_fs` | 1 | 4 | 4 | yes (missing/stale/unreadable/future schema) | — |
| `packages/lifecycle/host` | 1 | 12 | 12 | yes (digest, identity skew, ambiguity, uninstall) | — |
| `packages/lifecycle/host_fs` | 1 | 7 | 7 | yes (mode, journal, symlink, privilege gate) | — |
| `packages/lifecycle/journal` | 2 | 6 | 7 | yes (19-fixture corpus, size limit, forbidden path) | +1 Rust parity |
| `packages/lifecycle/journal_fs` | 2 | 7 | 8 | yes (limit, symlink, invalid UUID, missing) | +1 property |
| `packages/lifecycle/recover_reader` | 2 | 5 | 7 | yes (corpus, abort precedence, trust path) | +2 properties |
| `packages/lifecycle/selection` | 2 | 11 | 13 | yes (channel mismatch, pin, downgrade, revocation) | +2 Rust parity |
| `packages/lifecycle/staging` | 1 | 6 | 6 | yes (all byte/entry/time limits, dev override) | — |
| `packages/lifecycle/trust` | 2 | 9 | 10 | yes (sequence, revocations, rollback, expiry, floor) | +1 Rust parity |
| `packages/lifecycle/trust_crypto` | 1 | 9 | 9 | yes (RFC 8032 vectors + non-canonical negatives) | — |
| `packages/platform/archives` | 3 | 12 | 15 | yes (Zip-Slip, symlink, CRC, limits, path guard) | +2 properties, +1 seeded name-fuzz test |
| `packages/platform/network/policy` | 1 | 9 | 9 | yes (loopback/metadata SSRF, IP classes, redirects) | — |
| `packages/platform/notify` | 1 | 4 | 4 | yes (unset/empty/send failure, fd close) | — |
| `packages/platform/processes` | 1 | 10 | 10 | yes (exec error, wrong pid, pdeath, fd leak) | — |
| `packages/platform/storage` | 4 | 26 | 26 | yes (symlink, traversal, modes, limits) | — |
| `packages/platform/storage/pure` | 0 | 0 | 0 | **no dedicated tests** (pure decisions exercised via `storage` and `host_fs` tests) | — |
| `packages/runtime/cef_cdp` | 1 | 6 | 6 | yes (handshake timeout, allowlist, typed errors) | — |
| `packages/runtime/gateway_fetch` | 1 | 6 | 6 | yes (413/504, SSRF, DNS rebinding, redirect cap) | — |
| `packages/runtime/gateway_http` | 1 | 13 | 13 | yes (auth, CORS, limits, close/teardown) | — |
| `packages/runtime/inventory` | 1 | 5 | 5 | yes (invalid settings, limits, filters) | — |
| `packages/runtime/plugins` | 1 | 20 | 20 | yes (preflight, jail, policy, rollback) | — |
| `packages/runtime/replay` | 2 | 12 | 15 | yes (state table, TTL, 256 capacity, quotas) | +3 properties |
| `packages/runtime/steam` | 1 | 43 | 43 | yes (safe mode, budget, stale confirmations, guards) | — |
| `packages/runtime/steam_bundle` | 1 | 6 | 6 | yes (loopback/TLS/userinfo, attempt binding) | — |
| `packages/runtime/ws_session` | 2 | 12 | 16 | yes (16 MiB, RFC errors, quotas, byte retention) | +3 properties, +1 seeded fuzz entry |
| `tools/dto-gen` | 2 | 5 | 7 | yes (schema/kind rejects, golden byte checks) | +2 properties |

### Packages without tests

- `apps/controller` — bootstrap shell, no test files (0 tests).
- `apps/signer` — bootstrap shell, no test files (0 tests).
- `packages/platform/storage/pure` — pure decision package without its own `*_tests.blood`; its
  decisions are exercised indirectly by `packages/platform/storage/*_tests.blood` and
  `packages/lifecycle/host_fs/*_tests.blood` (e.g. `ownership`, `layout`, `durable` tests). It
  remains a candidate for direct pure model tests if the package grows API surface.

### Packages that are happy-path-only

**None.** Every package that has tests asserts at least one rejection/limit/error path (table
column "Boundary/error"). The weakest packages by negative-path density are listed in section 4.

## 3. Tests that do not exercise limit/error (happy-path-focused audit)

A per-test scan was run over each `test "..."` block: blocks containing no negative/limit keyword
(`reject|invalid|error|fail|refuse|missing|overflow|truncate|corrupt|bad|denied|blocked|limit|
quota|escape|symlink|malformed|unknown|wrong|stale|expired|empty|zero|boundary|hostile|fuzz|
forbidden|tamper|mismatch|conflict|duplicate|rollback|revok|downgrade|overrun`) were flagged.
79/436 blocks are happy/boundary-focused under this heuristic (some are exact-boundary tests whose
names do not use those words, e.g. `exact 16 MiB message roundtrips`, `rfc8032 vectors`,
`AfterLock leaves disk untouched`). Grouped by file:

- `apps/cli/cli_tests.blood` (1): `repair accepts check and enforces yes for real reinstall`.
- `apps/daemon/daemon_tests.blood` (1): `generate_auth_token produces distinct 64-char hex tokens`.
- `apps/daemon/vertical_slice_tests.blood` (1): `daemon shuts down on SIGTERM within 12 seconds...`.
- `apps/release/archive_tests.blood` (1): `validates manual and managed pair and reads identity`.
- `apps/release/release_parity_tests.blood` (2): `sha256_matches_a_known_vector`, `parses_packaging_modes`.
- `apps/release/version_tests.blood` (1): `pep440 labels are stable`.
- `packages/contracts/contracts_parity_tests.blood` (2): `ws_full_sync_nested_payloads_decode`,
  `manifest_backend_is_optional_present_and_roundtrips`.
- `packages/contracts/contracts_property_tests.blood` (1): `generated WsMessage frames round-trip`.
- `packages/lifecycle/activation/activation_tests.blood` (3): `AfterLock leaves disk untouched...`,
  `BeforeIntent writes nothing...`, `the ten checkpoint names match activation.rs exactly`.
- `packages/lifecycle/admin/admin_parity_tests.blood` (1): `a_consumed_plan_cannot_be_authorized_or_cancelled`
  (asserts the second-use error but has no negative-keyword in the assertion text).
- `packages/lifecycle/admin/window_tests.blood` (1): `pending transaction stays live past the lease...`.
- `packages/lifecycle/backup/manifest_tests.blood` (1): `uncovered root stays intact...`.
- `packages/lifecycle/boot_fs/boot_fs_tests.blood` (1): `real kernel boot_id works when present`.
- `packages/lifecycle/host/host_tests.blood` (1): `host install happy path validates pair...`.
- `packages/lifecycle/journal/journal_tests.blood` (2): `to_bytes is deterministic...`,
  `reconcile twice is idempotent...`.
- `packages/lifecycle/journal_fs/journal_fs_tests.blood` (2): `write and read journal and marker...`,
  `write_durable_bytes writes durably...`.
- `packages/lifecycle/recover_reader/recover_reader_tests.blood` (3): `the whole journal corpus
  agrees...`, `parse round-trips and enforces explicit max_bytes...`, `reconcile twice...`.
- `packages/lifecycle/recover_reader/recover_reader_property_tests.blood` (1): `arbitrary bytes
  never trap and both journal parsers agree` (the property itself is a negative/agreement invariant).
- `packages/lifecycle/trust/trust_parity_tests.blood` (1): `channel_parses_only_the_signed_loader_channels`
  (contains negative assertions but no matching keyword).
- `packages/lifecycle/trust_crypto/trust_crypto_tests.blood` (2): RFC 8032 vectors 2 and 3.
- `packages/platform/archives/path_guard_property_tests.blood` (1): `normalized entry path output
  always stays inside the archive jail`.
- `packages/platform/archives/tar_reader_tests.blood` (1): `tar counts PAX and GNU metadata blocks...`.
- `packages/platform/network/policy/policy_tests.blood` (1): `ip classification covers IPv4, IPv6,
  mapped, compatible, and metadata addresses`.
- `packages/platform/notify/notify_tests.blood` (2): filesystem and abstract socket sends.
- `packages/platform/processes/spawn_tests.blood` (6): stdout/stderr capture, cwd, envp, new_pgroup,
  drop_privs, and descriptor-leak soak.
- `packages/platform/storage/durable_tests.blood` (3): durable replace, 0600 secret, atomic no-sync.
- `packages/platform/storage/layout_tests.blood` (3): override paths, unprivileged identity,
  generation id/current/quarantine.
- `packages/platform/storage/ownership_tests.blood` (1): root-owned 0755/0644 pass/adopt.
- `packages/platform/storage/safe_path_tests.blood` (1): open serves exact file inside jail.
- `packages/runtime/cef_cdp/cdp_tests.blood` (1): fake CDP `/json` endpoints over loopback.
- `packages/runtime/gateway_fetch/fetch_tests.blood` (3): approved pinned host/header translation,
  chunk streaming, 413 oversized body (limit is in the assertion but not the name).
- `packages/runtime/gateway_http/gateway_tests.blood` (3): healthz, auth token, redaction.
- `packages/runtime/plugins/plugins_tests.blood` (5): rollback restore cases, legacy reconcile,
  journal JSON round-trip.
- `packages/runtime/steam/machine_tests.blood` (12): idling, concurrency guard, non-loopback
  rejection, heartbeat, unmounted bundle, new-context cleanup, ready-without-mount, patch/tab/mount
  uniqueness, bootstrap reuse, loopback/tab filters, 200-char diagnostic bound.
- `packages/runtime/steam_bundle/bundle_tests.blood` (1): CDP `/json` parser.
- `packages/runtime/ws_session/session_tests.blood` (2): exact 16 MiB round-trip, interleaved ping.
- `tools/dto-gen/dto_gen_property_tests.blood` (1): deterministic ordering property.
- `tools/dto-gen/dto_gen_tests.blood` (3): 44 golden files, determinism, `write_all`.

Interpretation: these are not gaps in every case (several are explicit boundary/exact-size tests or
positive companions to negative tests in the same package), but they are the tests that would not
fail if a limit/error guard regressed in isolation. New property/fuzz tests in sections 5 and 6
directly exercise the highest-risk limits (16 MiB/session caps, replay 256/TTL/queue bounds,
archive path jail, journal arbitrary bytes/trust exclusion, DTO ordering).

## 4. Limits/error coverage gaps found in the audit (not production changes)

| Area | Finding | Mitigation added |
| --- | --- | --- |
| `ws_session` | Existing tests covered fixed edge vectors but no randomized framing/byte fuzz and no property that queued bytes stay <= `max_queued_bytes`. | 3 properties + seeded arbitrary-byte fuzz entry; `--fuzz 10s` campaign. |
| `replay` | Fixed state/TTL/capacity tables existed; no randomized sequence invariant that an id cannot be admitted twice or that completed count stays <= 256 under load. | 3 properties (single admission, capacity/pending bounds, exact reply preservation + ACK). |
| `archives` | Zip-Slip forms were explicit vectors; no property that `normalize_entry_path` never emits an unsafe path for random names, and no seeded fuzz of the ZIP reader's entry-path jail. | 2 path-guard properties + seeded `ZipReader` name-fuzz test. |
| `contracts` | Fixture round-trips were fixed literals; no property over arbitrary JSON input / generated messages, and error-code membership only had two positives. | 3 properties + 8 parity tests. |
| `dto-gen` | Determinism was tested with two fixed runs and one fixed order swap; no randomized ordering property or arbitrary `parse_dto` fuzz. | 2 properties. |
| `journal` / `recover_reader` / `journal_fs` | Corpus was exhaustive for fixed fixtures; arbitrary bytes, parser agreement and "no success without marker / no trust restore" were not randomized. | 2 parser/decision properties + 1 bounded-read property + 1 parity test. |
| `packages/runtime/steam` / `cef_cdp` / `gateway_http` | No `verify` models/properties yet. They have deterministic state tables and boundary tests; left as next candidates (model `explore` / `liveness` would add value). | Documented gap; no production edits. |
| `apps/controller`, `apps/signer`, `storage/pure` | No direct test files. | Documented gap; bootstrap packages remain untested by design of this block. |

## 5. Property/model tests added with `pkg/verify`

`pkg/verify` is pinned in `package.lock` (`verify`, path `pkg/verify`, tag `v0.0.22`, commit
`0d07ddcf89721`, hash `blake3:dc40d281…`). It is declared **only as `test_deps`** on the packages
below; no production `caps`/`test_caps` were widened. `archives`, `journal_fs`,
`recover_reader`, and `dto-gen` already had `test_caps: [.Fs]` for their `TempDir` tests;
`contracts`, `replay`, and `ws_session` remain `caps: []`, `test_caps: []`.

| Package | File | Property / test | Seed | Trials | Invariant |
| --- | --- | --- | ---: | ---: | --- |
| `ws_session` | `properties_tests.blood` | `codec round-trips random frames within limits` | `0x5EED0C0D` | 192 | `encode_masked_frame` → `FrameDecoder` two-step decode preserves opcode/fin/payload for data and control frames; control payload <=125. |
| `ws_session` | `properties_tests.blood` | `split reads at arbitrary boundaries still decode the same frame` | `0x5EED51F7` | 96 | Any random 1..7-byte chunking of a valid wire frame decodes exactly the original payload (respecting `consumed`). |
| `ws_session` | `properties_tests.blood` | `begin_call never retains queued bytes past max_queued_bytes` | `0x5EEDB17E` | 96 | Random queue operations keep `queued_bytes() <= max_queued_bytes`; `TooManyQueued` is never returned when the request fits. |
| `ws_session` | `properties_tests.blood` | `arbitrary bytes fed to a session never trap and keep retention bounded` (`seed, word` fuzz entry) | 8 seeds | 8 | Random wire bytes over 8 sessions never trap; retained bytes stay bounded (`max_message_bytes + 14 + 64`), protocols errors move to `Closing`, queue cap holds. |
| `replay` | `replay_property_tests.blood` | `an admitted id is never admitted twice while its completion is retained` | `0x5EEDA111` | 80 | Every `Leader` completed immediately replays the exact reply on re-admission; `completed_count <= capacity` and <= 256. |
| `replay` | `replay_property_tests.blood` | `default cache stays within 256 completions and pending limits under random load` | `0x5EEDCAFE` | 24 | Up to 420 random `CALL`/`FULL_SYNC`/`ACK`/complete/time-advance steps never exceed `DEFAULT_CACHE_CAPACITY` (256), `pending_limit`, or global executing cap. |
| `replay` | `replay_property_tests.blood` | `replaying a completed call preserves the exact reply payload and ACK evicts only it` | `0x5EEDAC4` | 64 | Completed reply replays identically; `RECEIVED_RESPONSE` evicts exactly one entry. |
| `platform/archives` | `path_guard_property_tests.blood` | `normalized entry path output always stays inside the archive jail` | `0x5EEDA2C1` | 256 | Any ASCII/UTF-8 input produces only safe relative output (no leading `/`, NUL, `\`, drive prefix, `..`, empty/`.` or >`NAME_MAX` segments, or >`PATH_MAX`). |
| `platform/archives` | `path_guard_property_tests.blood` | `normalize_entry_path rejects every hostile path class` | `0x5EEDA2C2` | 128 | Generated absolute, `..`, backslash, drive, empty, long-component, NUL, and long-path names are always rejected. |
| `platform/archives` | `zip_reader_tests.blood` | `zip reader never returns an entry path outside the jail for fuzzed names` (`seed`) | 8 seeds | 8 | A real `ZipReader` either refuses the archive or every returned entry path re-normalizes to itself. |
| `contracts` | `contracts_property_tests.blood` | `arbitrary strings never trap WsMessage decoding and decodes re-encode stably` | `0x5EEDC0DE` | 256 | Arbitrary ASCII/UTF-8 never traps; every successful `WsMessage` decode re-encodes to a decodable stable byte string. |
| `contracts` | `contracts_property_tests.blood` | `generated WsMessage frames round-trip through JSON` | `0x5EEDC0DF` | 192 | Generated Error/Call/Reply/Discard/Ack/FullSync/Event frames decode back to the same value and bytes. |
| `contracts` | `contracts_property_tests.blood` | `WsCode, IpcCode and wire error codes round-trip across their domains` | `0x5EEDC0E0` | 192 | `from_wire(wire(x)) == x` for all enum variants; `is_wire_error_code` matches list membership for random ASCII strings. |
| `recover_reader` | `recover_reader_property_tests.blood` | `arbitrary bytes never trap and both journal parsers agree` | `0x5EED10A1` | 256 | Random 0..512-byte blobs: neither parser traps; both return Ok or the same `JournalError.code()`; Ok values match field-for-field. |
| `recover_reader` | `recover_reader_property_tests.blood` | `structured journal mutations preserve parser agreement and fail-closed decisions` | `0x5EED10A2` | 192 | Random schema/id/phase/path journals: parsers agree, byte round-trips hold, trust paths are never restored, `CleanupOnly` is only allowed for confirmed journals or a matching canonical marker, missing marker restores. |
| `journal_fs` | `journal_fs_property_tests.blood` | `bounded descriptor read round-trips random bytes and rejects over-limit files` | `0x5EED1F50` | 24 | Random bytes written with `write_private_atomic` read back exactly when `len <= limit`; `len > limit` yields `OverLimit` with `size > max`. |
| `dto-gen` | `dto_gen_property_tests.blood` | `generator output is invariant under random input ordering and repeated runs` | `0x5EEDD70` | 32 | Random order of parsed DTO inputs yields identical file names/bytes; repeated generation is byte-identical. |
| `dto-gen` | `dto_gen_property_tests.blood` | `parse_dto never traps on arbitrary text and always yields a typed error` | `0x5EEDD71` | 192 | Arbitrary ASCII/UTF-8 never traps; success must be schema 1 with a non-empty name. |

That is **16 `verify.property` blocks** (plus one fuzzable seeded entry in `ws_session`) versus the
requested minimum of 4. One additional seeded name-fuzz test lives in `zip_reader_tests.blood`.

## 6. Fuzz run

- **Command:** `blood test --fuzz 10s packages/runtime/ws_session` (VM engine is chosen
  automatically for `--fuzz`; run inside `zerodeck-blood-dev:0.0.22-verify` with the host package
  cache mounted).
- **Elapsed:** 14 s wall including container startup (requested search budget: 10 s).
- **Result:** `listed=0 picked=1 executed=1 passed=1 failed=0 skipped=15 refused=0`.
- **Campaign stats:** `ws_session.arbitrary bytes fed to a session never trap and keep retention
  bounded`: `pass cases=451 corpus=43 edges=598 milestones=0`.
- **Findings:** no crash, trap, or invariant violation found. (The earlier attempt with
  `--engine vm` correctly skipped the test as "seed only; use --seeds START:COUNT"; the test was
  changed to a fuzzable `(seed: u64, word: u64)` signature so both normal native runs and VM fuzz
  work.)

## 7. Coverage

Blood `0.0.22` exposes **no line/branch coverage flag or coverage command**: `blood --help` lists
only `new check test build run lint map show profile bench pkg toolchain`; `blood test --help`
has no `--coverage`, `--instrument`, or `--llvm-cov` option, and `blood --help-all | grep -i
'coverage|instrument|cov'` returns nothing. This matches
`docs/migration/zerodeck-blood-analysis.md` (C7: "Não há cobertura por linha"). Therefore there is
no line-coverage percentage per package to report.

What is available and was recorded instead:

1. **Per-package test counts** — section 2 table (before/after and boundary coverage).
2. **Fuzz edge coverage** (the BIR VM's opt-in basic-block edge set used by `--fuzz`) for the one
   fuzzed package: `ws_session` reached **598 edges**, **43 corpus entries**, **451 candidates**
   in the 10 s campaign, with **0 failures**.
3. **Property/fuzz/parity counts per package** — section 2 table and section 5 listing.

Recommended follow-up if line coverage becomes mandatory: add a CI-only tool (e.g. LLVM source
coverage over `--emit ir` objects or `llvm-cov` on emitted artifacts); it is not available in the
pinned toolchain today and is not approximated here.

## 8. Fixture parity matrix

All 26 fixture files under `tests/compat` and `tests/fixtures` already had Blood equivalents before
this block. The table records the exact tests so future fixture changes can be checked.

| Rust fixture path | Blood equivalent | Status |
| --- | --- | --- |
| `tests/compat/protocol/plugin_health_entries.json` | `packages/contracts/contracts_tests.blood`: `WsMessage Event is byte-exact for plugin_health_entries fixture`; `contracts_parity_tests.blood`: `health_entries_roundtrip_null_metrics_and_reject_unknown_state` | covered (embedded compact literal + DTO decode) |
| `tests/compat/protocol/plugin_summary_static.json` | `contracts_tests.blood`: `WsMessage Reply is byte-exact for plugin_summary_static fixture`; `contracts_parity_tests.blood`: `static_plugin_summary_defaults_to_stopped_not_running` | covered |
| `tests/compat/protocol/update_status_reply.json` | `contracts_tests.blood`: `WsMessage Reply is byte-exact for update_status_reply fixture` | covered |
| `tests/fixtures/journal/valid_prepared.json` | `journal_tests.blood` corpus + `recover_reader_tests.blood` full-corpus agreement | covered |
| `tests/fixtures/journal/valid_published.json` | same corpus + both `to_bytes` round-trip tests | covered |
| `tests/fixtures/journal/valid_confirmed.json` | same corpus; confirmed cleanup precedence | covered |
| `tests/fixtures/journal/valid_defaults.json` | same corpus; defaults decode assertions | covered |
| `tests/fixtures/journal/valid_large_ok.json` | same corpus; `size limit is explicit...` | covered |
| `tests/fixtures/journal/invalid_missing_id.json` | corpus expected `missing_field` | covered |
| `tests/fixtures/journal/invalid_missing_schema.json` | corpus expected `missing_field` | covered |
| `tests/fixtures/journal/invalid_missing_backups.json` | corpus expected `missing_field` | covered |
| `tests/fixtures/journal/invalid_missing_path.json` | corpus expected `missing_field` | covered |
| `tests/fixtures/journal/invalid_missing_backup.json` | corpus expected `missing_field` | covered |
| `tests/fixtures/journal/invalid_uuid.json` | corpus expected `invalid_uuid`; `journal_fs_tests.blood` invalid UUID | covered |
| `tests/fixtures/journal/invalid_noncanonical_uuid.json` | corpus expected `noncanonical_uuid` | covered |
| `tests/fixtures/journal/invalid_schema_future.json` | corpus expected `unsupported_schema` | covered |
| `tests/fixtures/journal/invalid_phase.json` | corpus expected `invalid_phase` | covered |
| `tests/fixtures/journal/invalid_duplicate_entry.json` | corpus expected `duplicate_entry` | covered |
| `tests/fixtures/journal/invalid_truncated.json` | corpus expected `malformed_json` | covered |
| `tests/fixtures/journal/invalid_empty.json` | corpus expected `malformed_json`; `recover_tests.blood` empty journal | covered |
| `tests/fixtures/journal/invalid_bad_path.json` | corpus expected `invalid_path` | covered |
| `tests/fixtures/journal/invalid_trust_target.json` | corpus expected `forbidden_path`; `journal_parity_tests.blood` trust test | covered |
| `tests/fixtures/journal/marker_matching.txt` | `recover_reader_tests.blood`: `precedence: abort marker wins over confirmation` | covered |
| `tests/fixtures/journal/marker_matching_published.txt` | `recover_reader_tests.blood`: `precedence: missing marker restores...` | covered |
| `tests/fixtures/journal/marker_different.txt` | same test (`different UUID does not confirm`) | covered |
| `tests/fixtures/journal/marker_noncanonical.txt` | same test (`noncanonical` -> `.Nothing`) | covered |

Note: `frontend/tests/fixtures/protocol/` contains 22 Rust-serialized protocol fixtures used by
`crates/zerodeck-protocol/tests/wire_dto.rs`. The 3 in `tests/compat/protocol/` are the Blood
contracts subset; the remaining feature-specific fixtures (admin/cef/update/plugin summaries) are
not all modeled by a Blood DTO yet (some are covered by `packages/lifecycle/admin`, `steam`,
`daemon` tests or remain production gaps). This is recorded as an open gap, not silently claimed.

## 9. Rust `tests/*.rs` parity tests (24 new)

Ported without network/external processes. Each test name in Blood starts with `parity` and names
the upstream Rust module/test.

| # | Blood test (file) | Rust source test |
| ---: | --- | --- |
| 1 | `contracts_parity_tests.blood`: `parity protocol ws_error_code_is_negative_one_and_roundtrips` | `crates/zerodeck-protocol/src/lib.rs` same name |
| 2 | `contracts_parity_tests.blood`: `parity protocol ws_unknown_message_type_returns_protocol_error` | `crates/zerodeck-protocol/src/lib.rs` same name |
| 3 | `contracts_parity_tests.blood`: `parity protocol ws_full_sync_nested_payloads_decode` | `crates/zerodeck-protocol/src/lib.rs`: `ws_full_sync_and_missing_fields_are_validated` (valid branch) |
| 4 | `contracts_parity_tests.blood`: `parity protocol manifest_backend_is_optional_present_and_roundtrips` | `crates/zerodeck-protocol/src/lib.rs` same name |
| 5 | `contracts_parity_tests.blood`: `parity protocol plugin_load_type_serializes_as_integer_zero_and_one` | `crates/zerodeck-protocol/src/lib.rs` same name |
| 6 | `contracts_parity_tests.blood`: `parity wire_dto static_plugin_summary_defaults_to_stopped_not_running` | `crates/zerodeck-protocol/tests/wire_dto.rs` same name |
| 7 | `contracts_parity_tests.blood`: `parity wire_dto health_entries_roundtrip_null_metrics_and_reject_unknown_state` | `crates/zerodeck-protocol/tests/wire_dto.rs` same name |
| 8 | `contracts_parity_tests.blood`: `parity wire_dto plugin_states_serialize_wire_strings_and_reject_unknown` | `crates/zerodeck-protocol/tests/wire_dto.rs` same name |
| 9 | `admin_parity_tests.blood`: `parity admin exact_version_requires_semver_and_no_preview_scope` | `crates/zerodeck-protocol/src/admin.rs` same name |
| 10 | `admin_parity_tests.blood`: `parity admin rollback_and_uninstall_reject_a_target` | `crates/zerodeck-protocol/src/admin.rs` same name |
| 11 | `admin_parity_tests.blood`: `parity admin_security an_expired_plan_is_rejected_before_consumption` | `crates/zerodeck-updater/tests/admin_security.rs` same name |
| 12 | `admin_parity_tests.blood`: `parity admin_plan a_consumed_plan_cannot_be_authorized_or_cancelled` | `crates/zerodeck-updater/src/admin/plan.rs` same name |
| 13 | `admin_parity_tests.blood`: `parity admin_security an_unavailable_authorization_is_rejected` | `crates/zerodeck-updater/tests/admin_security.rs` same name |
| 14 | `admin_parity_tests.blood`: `parity admin_security a_changed_signed_target_is_rejected_before_consumption` | `crates/zerodeck-updater/tests/admin_security.rs` same name |
| 15 | `admin_parity_tests.blood`: `parity admin_check an_exact_version_must_match_the_signed_check` | `crates/zerodeck-updater/src/admin/check.rs` same name |
| 16 | `release_parity_tests.blood`: `parity release parse_accepts_a_valid_manifest` | `crates/zerodeck-release/src/release.rs` same name |
| 17 | `release_parity_tests.blood`: `parity release parse_rejects_unknown_schema` | `crates/zerodeck-release/src/release.rs` same name |
| 18 | `release_parity_tests.blood`: `parity release parse_rejects_empty_build_id` | `crates/zerodeck-release/src/release.rs` same name |
| 19 | `release_parity_tests.blood`: `parity util sha256_matches_a_known_vector` | `crates/zerodeck-release/src/util.rs` same name |
| 20 | `release_parity_tests.blood`: `parity package parses_packaging_modes` | `crates/zerodeck-release/src/package.rs` same name |
| 21 | `trust_parity_tests.blood`: `parity catalog channel_parses_only_the_signed_loader_channels` | `crates/zerodeck-updater/src/catalog.rs` same name |
| 22 | `selection_parity_tests.blood`: `parity update_check selection_is_persisted_with_only_public_identity` | `crates/zerodeck-updater/src/update_check.rs` same name |
| 23 | `selection_parity_tests.blood`: `parity update_check failure_codes_are_stable_for_each_class` | `crates/zerodeck-updater/src/update_check.rs` same name |
| 24 | `journal_parity_tests.blood`: `parity journal trust_state_is_not_restored_because_it_is_never_listed` | `crates/zerodeck-updater/src/journal.rs` same name |

Deliberately not ported (require real network/processes/repository state, or are already covered by
existing Blood tests): updater `/tests/public_*` CLI process tests, backup fault-injection
`LD_PRELOAD` (`backup_found04.rs`), full `zerodeck-core` manager/installer HTTP mock tests,
`zerodeck-release` git/GitHub provenance/qualification tests, and server end-to-end socket tests
(which have Blood loopback slice tests in `apps/daemon/vertical_slice_tests.blood`).
`frontend/tests/fixtures/protocol` DTOs not modeled in Blood remain a documented gap (section 8).

## 10. Proposed CI jobs (not applied — `ci.yml` is owned by `zd-ci`)

Do not edit `.github/workflows/ci.yml` from this block. Proposal for `zd-ci` to apply after the
`refactor/zerodeck-blood` merge:

1. Keep the existing `rust`/`deny`/`python`/`frontend`/`docker` required ids stable.
2. Add a short **`blood-fuzz`** job (non-blocking or allowed-failure until a budget is agreed).
   It needs the pinned dev image plus `git` (or a pre-populated `pkg/verify` cache) and runs the
   fuzzable seeded tests (`ws_session` arbitrary bytes, and optionally the contracts properties).
   Use a bounded 10–30 s budget per target; run on PRs touching `packages/`/`packages/runtime/`
   and nightly otherwise.
3. Add a **`blood-verify`** job that runs the native suite plus a docs-inventory check so
   `docs/migration/test-inventory.md` cannot drift from the live test count/parity matrix.

Proposed YAML shape (illustrative; adapt cache/setup steps to the final `ci.yml` conventions):

```yaml
  blood-verify:
    name: blood-verify
    runs-on: ubuntu-24.04
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@<pin-sha> # v4
        with:
          persist-credentials: false
      - name: Mount Blood package cache
        # restore/reuse the pinned v0.0.22 http/schedule/tls/verify cache
      - name: Native verification and inventory check
        run: |
          docker run --rm --user 0:0 \
            -v "$PWD":/workspace -v "$HOME/.cache/blood:/root/.cache/blood" \
            -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc '
              export PATH=/opt/blood/bin:$PATH
              blood check
              blood test --engine native
              # Fail if docs/migration/test-inventory.md "before/after" or package
              # counts drift from the live suite:
              blood test --list > /tmp/blood-tests.txt
              # compare declared total (436) and per-package counts in the inventory
            '

  blood-fuzz:
    name: blood-fuzz
    runs-on: ubuntu-24.04
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@<pin-sha> # v4
        with:
          persist-credentials: false
      - name: Short fuzz campaign (seeded ws_session entry)
        run: |
          docker run --rm --user 0:0 \
            -v "$PWD":/workspace -v "$HOME/.cache/blood:/root/.cache/blood" \
            -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc '
              export PATH=/opt/blood/bin:$PATH
              blood test --fuzz 10s packages/runtime/ws_session
              blood test --engine vm packages/contracts
            '
```

Inventory check note: this document records the expected `436` test total and the per-package
table in section 2; the `blood-verify` job should compare `blood test --list` output against those
values (and require the 16 `verify.property` blocks) before accepting a PR. `blood` 0.0.22 has no
native `blood verify` subcommand, so the job name `blood-verify` is the proposed CI wrapper around
`blood check && blood test --engine native` plus this docs check.

## 11. Final verification run

Command (same container as the task instruction, with the host package cache mounted read-only;
`zerodeck-blood-dev:0.0.22-verify` is the same pinned Toolchain `0.0.22` plus `git` for package
fetch):

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace \
  -v /root/.cache/blood:/root/.cache/blood -w /workspace \
  zerodeck-blood-dev:0.0.22-verify bash -lc \
  'export PATH=/opt/blood/bin:$PATH; blood check && blood test --engine native'
```

Result:

```text
ok: check
ok listed=0 picked=436 executed=436 passed=436 failed=0 skipped=0 refused=0
FULL_ELAPSED=82s RC=0
```

Fuzz run (`blood test --fuzz 10s packages/runtime/ws_session`) result is in section 6; all 436
tests execute on the native engine with `caps` unchanged and `verify` only in `test_deps`. The same
`blood check && blood test --engine native` command was re-run on the plain
`zerodeck-blood-dev:0.0.22` image with the cache mounted and produced the identical `436/436`
result (`RC=0`).

Note: `./tools/check-graph.sh` was run unchanged and still reports the pre-existing
`std.crypto` references in `apps/installer/host_install.blood`, `apps/release/archive.blood`, and
`packages/runtime/cef_cdp/transport.blood`. Those files are outside this block's test-only scope
and were not touched (the `cef_cdp` item is the known review pending item).


## 12. Runtime environmental skips (wave 4)

Blood 0.0.22 only carries compile-time `@skip` metadata; a test that returned early when a
runtime precondition was absent was silently counted as passed. Tests with environment-dependent
preconditions (root uid, `ZERODECK_LIFECYCLE_*`, `/proc/sys/kernel/random/boot_id`) now call a
small local `test_skip(reason)` helper that emits `BLOOD_TEST_SKIP_V1 <reason>` through `dbg`.
`tools/test-harness.py` (used by `just _blood-test`) adds `--show-output` only to observe those
markers, replaces the affected pass rows with `skipped <test>: <reason>` lines, and rewrites the
final summary counters (`executed`/`passed` minus skips, `skipped=N`). Plain `blood test` still
runs all 778 cases unchanged; the harness only corrects how environmental no-ops are reported.
