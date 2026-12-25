# ZeroDeck Blood — Repository Layout Map (PR #127)

- **Date:** 2026-12-24
- **Branch audited:** `ygorsimoes/zd-hygiene-wip` (hygiene audit on top of `1811733`, PR #127)
- **Workspace size:** 37 Blood manifests — 7 `apps/*`, 29 `packages/**`, 1 `tools/dto-gen`;
  `packages/terminal` is reserved (documentation only, no manifest yet).
- **Tests:** 42 `*_tests.blood` files; `blood test --list` reports **394** tests
  (`listed=394 picked=394`).
- **Verified status:** `blood check` passes (with the fetched package cache mounted),
  `check-version.sh` passes (`0.1.7`), `check-graph.sh` currently fails — see
  `docs/migration/ci-status.md`.

This is the reading map for the PR: use the tables below to go from a directory to its
purpose, capability ceiling and tests.

## Final tree

```text
apps/
  cli/ controller/ daemon/ installer/ recover/ release/ signer/
packages/
  contracts/
  lifecycle/{activation,admin,backup,boot_fs,host,host_fs,journal,journal_fs,
             recover_reader,selection,staging,trust,trust_crypto}/
  platform/{archives,network/policy,notify,processes,storage,storage/pure}/
  runtime/{cef_cdp,gateway_fetch,gateway_http,inventory,plugins,replay,steam,
           steam_bundle,ws_session}/
  terminal/README.md          # reserved for block 16 (tui/dashboard); no manifest yet
tools/
  blood/{Dockerfile,README.md}
  check-graph.sh
  check-version.sh
  dto-gen/{package.blood,dto_gen.blood,dto_gen_tests.blood}
contracts/
  dto/                        # 43 neutral DTO JSON descriptions + README.md
hosts/
  python/                     # zerodeck-py-host, no third-party runtime dependencies
frontend/                     # @zerodeck/frontend (React externalized to Steam CEF globals)
crates/*                      # REMOVED in block 15 — see docs/migration/rust-removal.md
deploy/ scripts/ docs/ notes/ website/   # deployment, helpers, docs, historical notes, site
```

### `packages/terminal` and `contracts` decision

- `packages/terminal/` was empty and therefore absent from a fresh checkout (Git does not
  track empty directories). We created `packages/terminal/README.md` to reserve the path for
  the future terminal/TUI dashboard owner (block 16) instead of leaving an untracked empty
  directory. It has no `package.blood`, no caps and no tests yet.
- `contracts/` contains only `dto/`, which is intentional: it holds the language-neutral DTO
  JSON descriptions (`schema: 1`) consumed by `tools/dto-gen` plus
  `contracts/dto/README.md`. No extra subdirectories or placeholder files were added.

## Package map

### Apps (`apps/*`)

| Path | Package / entry | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `apps/cli` | `cli` / `zerodeck_cli.main` | Public `zerodeck` CLI: argument model, completions, delegation/privilege rules, rendering | `[.Stdio, .Env, .Fs, .Process]` | `cli_tests.blood`, `exec_tests.blood` (36) |
| `apps/controller` | `controller` / `controller.main` | Bootstrap `zerodeckctl` placeholder until the controller executor is wired | `[.Stdio]` | — (0) |
| `apps/daemon` | `daemon` / `daemon.main` | `zerodeckd` vertical slice: HTTP/WS gateway, replay dispatch, real Python worker | `[.Clock, .Env, .Fs, .Net, .Process, .Random, .Scheduler, .Stdio]` | `daemon_tests.blood`, `vertical_slice_tests.blood` (9) |
| `apps/installer` | `installer` / `installer.main` | `zerodeck-install` verified offline host transaction installer | `[.Stdio, .Env, .Fs, .Process, .Clock, .Random]` | `installer_tests.blood` (5) |
| `apps/recover` | `recover` / `recover.main` | Independent `zerodeck-recover` binary (standalone and `recover-boot`) | `[.Fs, .Stdio, .Env, .Process]` | `recover_tests.blood` (12) |
| `apps/release` | `release` / `release.main` | Deterministic release tooling: version, archive, assets, tag, doctor | `[.Stdio, .Fs, .Process, .Env]` | `archive_tests.blood`, `doctor_tests.blood`, `version_tests.blood` (17) |
| `apps/signer` | `signer` / `signer.main` | Bootstrap `zerodeck-sign` placeholder until the offline signer lands | `[.Stdio]` | — (0) |

### Packages — `packages/contracts`

| Path | Package | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `packages/contracts` | `contracts` | Neutral protocol contracts: error, limits, plugin DTOs, routes, version, wire frames (file namespaces `contracts.*`) | `[]` | `contracts_tests.blood` (11) |

### Packages — `packages/lifecycle/*`

| Path | Package | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `packages/lifecycle/activation` | `activation` | Pure 10-checkpoint activation machine and recovery decisions | `[]` | `activation_tests.blood` (18) |
| `packages/lifecycle/admin` | `admin` | Pure admin window, plan validation and operation-state rules | `[]` | `window_tests.blood` (11) |
| `packages/lifecycle/backup` | `backup` | Pure backup manifest (v1/v2) and restore decision rules | `[]` | `manifest_tests.blood` (10) |
| `packages/lifecycle/boot_fs` | `boot_fs` | Per-boot recovery marker adapter (`boot_id`) | `[.Fs]` | `boot_fs_tests.blood` (4) |
| `packages/lifecycle/host` | `host` | Pure host install/uninstall, adoption, boot gate and user-integration state machines | `[]` | `host_tests.blood` (12) |
| `packages/lifecycle/host_fs` | `host_fs` | Filesystem, `systemctl` process and clock adapters for `host` | `[.Fs, .Process, .Clock]` | `host_fs_tests.blood` (7) |
| `packages/lifecycle/journal` | `journal` | Pure v1 durable recovery-journal kernel | `[]` | `journal_tests.blood` (6) |
| `packages/lifecycle/journal_fs` | `journal_fs` | Filesystem adapter for the `journal` kernel (journal/marker I/O) | `[.Fs]` | `journal_fs_tests.blood` (7) |
| `packages/lifecycle/recover_reader` | `recover_reader` | Independent recovery-journal reader for `zerodeck-recover` | `[]` | `recover_reader_tests.blood` (5) |
| `packages/lifecycle/selection` | `selection` | Pure release-channel, pin and preview selection plus anchor/rollback state | `[]` | `selection_tests.blood` (11) |
| `packages/lifecycle/staging` | `staging` | Pure download and extraction `StagePlan` planning for plugins, catalogs and releases | `[]` | `staging_tests.blood` (6) |
| `packages/lifecycle/trust` | `trust` | Pure monotonic trust floor (`state/trust.json`, schema v1) | `[]` | `trust_tests.blood` (9) |
| `packages/lifecycle/trust_crypto` | `trust_crypto` | Isolated Ed25519 `verify_strict` boundary (only allowlisted `std.crypto` user) | `[]` | `trust_crypto_tests.blood` (9) |

### Packages — `packages/platform/*`

| Path | Package | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `packages/platform/archives` | `archives` | Incremental ZIP and TAR readers (streaming DEFLATE/gzip, path guards, limits) | `[.Fs]` | `tar_reader_tests.blood`, `zip_reader_tests.blood` (12) |
| `packages/platform/network/policy` | `network_policy` | Pure outbound HTTP/SSRF policy, DNS pinning and redirect/proxy rules | `[]` | `policy_tests.blood` (9) |
| `packages/platform/notify` | `notify` | Minimal `sd_notify(3)` adapter over Linux abstract/filesystem Unix sockets (FFI) | `[]` (with `ffi`) | `notify_tests.blood` (4) |
| `packages/platform/processes` | `processes` | Single worker-spawn shim (`spawn.c`): pgroup, credential drop, `PDEATHSIG`, inherited fd (FFI) | `[]` (with `ffi`) | `spawn_tests.blood` (10) |
| `packages/platform/storage` | `storage` | Durable atomic writes, platform layouts, ownership checks and `SafePath` jail | `[.Fs, .Clock, .Env]` | `durable_tests.blood`, `layout_tests.blood`, `ownership_tests.blood`, `safe_path_tests.blood` (26) |
| `packages/platform/storage/pure` | `storage_pure` | Pure storage domain rules ported from `zerodeck-platform` | `[]` | — (0; exercised through `storage` and `host_fs` tests) |

### Packages — `packages/runtime/*`

| Path | Package | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `packages/runtime/cef_cdp` | `cef_cdp` | Loopback DevTools HTTP + RFC 6455 WebSocket CDP transport adapter | `[.Net, .Clock]` | `cdp_tests.blood` (6) |
| `packages/runtime/gateway_fetch` | `gateway_fetch` | Streaming `/fetch` CORS proxy adapter over `pkg/http` framing and `network_policy` | `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]` | `fetch_tests.blood` (6) |
| `packages/runtime/gateway_http` | `gateway_http` | HTTP/1.1 router, auth/host guard and WebSocket loop adapter over `pkg/http` | `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]` | `gateway_tests.blood` (13) |
| `packages/runtime/inventory` | `inventory` | Pure filepicker, settings, plugin inventory and debug watch rules | `[]` | `inventory_tests.blood` (5) |
| `packages/runtime/plugins` | `plugins` | Pure plugin install journal, lifecycle/snapshot rules and privilege policy | `[]` | `plugins_tests.blood` (20) |
| `packages/runtime/replay` | `replay` | Pure WebSocket call admission, deduplication, ACK, cache and `FULL_SYNC` machine | `[]` | `replay_tests.blood` (12) |
| `packages/runtime/steam` | `steam` | Pure CEF state machine, QAM mode rules and timings | `[]` | `machine_tests.blood` (43) |
| `packages/runtime/steam_bundle` | `steam_bundle` | Pure QAM bundle injection assembly, confirmation and CDP JSON codecs | `[]` | `bundle_tests.blood` (6) |
| `packages/runtime/ws_session` | `ws_session` | Pure RFC 6455 frame codec and per-connection session state machine | `[]` | `session_tests.blood` (12) |

### Reserved package area

| Path | Package | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `packages/terminal` | — (no manifest yet) | Reserved for the future terminal/TUI dashboard (block 16); currently only `README.md` | — | — |

### Tools (`tools/*`)

| Path | Package / script | Purpose | Caps | Test file(s) |
| --- | --- | --- | --- | --- |
| `tools/dto-gen` | `dto_gen` / `dto_gen.main` | Generates the 44 TypeScript protocol bindings from `contracts/dto/*.json` | `[.Fs]` | `dto_gen_tests.blood` (5) |
| `tools/blood` | Dockerfile + README | Pinned Blood `0.0.22` development image definition and usage | — | — |
| `tools/check-graph.sh` | shell guard | Checks package manifests, caps, `pkg/http`/crypto restrictions and `allow_ffi` boundaries | — | — |
| `tools/check-version.sh` | shell guard | Verifies `VERSION` is the single version source across Rust/Python/frontend | — | — |

### Non-Blood tree

| Path | Purpose |
| --- | --- |
| `contracts/dto` | 43 neutral DTO descriptions (`schema: 1`) plus `README.md`; source of truth for `tools/dto-gen` and the committed `frontend/src/protocol/generated/` files |
| `hosts/python` | `zerodeck-py-host` Python 3.10+ plugin worker host; `dependencies = []`; tests in `hosts/python/tests` |
| `frontend` | `@zerodeck/frontend` React/TypeScript UI for Steam CEF; React externalized to `SP_REACT`/`SP_JSX`/`SP_REACTDOM`; `tests/` (unit), `e2e/` (Playwright), `scripts/` |
| `crates/*` | **Removed in block 15** (see [`rust-removal.md`](rust-removal.md)): former Rust crates `zerodeck-cef`, `zerodeck-core`, `zerodeck-platform`, `zerodeck-plugin-host`, `zerodeck-protocol`, `zerodeck-recover`, `zerodeck-release`, `zerodeck-server`, `zerodeck-tui`, `zerodeck-updater`, `zerodeckd` |
| `deploy`, `scripts`, `website`, `docs`, `notes` | systemd/Polkit/update/perf assets, helper probes, documentation site, architecture/guides/migration docs, historical review/validation notes |

## Naming deviations (list only — no renames in this block)

Checked against `docs/migration/blood-idioms.md` §1 and §7. Renames are intentionally deferred
so in-flight worker branches do not conflict.

### Package name × directory/namespace

| Path | Manifest name | Namespace / entry | Deviation | Suggested follow-up |
| --- | --- | --- | --- | --- |
| `apps/cli` | `cli` | `zerodeck_cli` / `zerodeck_cli.main` | Package/directory name differs from namespace and entry; guide example is kebab-case directory/package (`apps/blood-loc`) with snake_case namespace/entry (`blood_loc.main`) | Rename `apps/cli` to `apps/zerodeck-cli` with `name: "zerodeck-cli"` and keep `zerodeck_cli.main`, or align namespace/entry to `cli` |
| `packages/platform/network/policy` | `network_policy` | `network_policy` | Directory basename `policy` differs from package name; nested under `network/` | Move to `packages/platform/network_policy` (flat) or use dotted `network.policy` with matching `namespace network.policy`; update `Dep` names in `gateway_fetch` |
| `packages/platform/storage/pure` | `storage_pure` | `storage_pure` | Directory basename `pure` differs from package name; dependency uses `source: .Path { path: "pure" }` | Move to `packages/platform/storage_pure` (flat) or dotted `storage.pure`; update `storage/package.blood` |
| `tools/dto-gen` | `dto_gen` | `dto_gen` / `dto_gen.main` | Guide says tools use kebab-case package names with a snake_case source namespace/entry; manifest name is snake_case | Change `name` to `"dto-gen"` (namespace/entry can stay `dto_gen`) and re-run `blood check`/`blood map` |
| `packages/contracts` | `contracts` | `contracts.*` per file | Six files in one package use dotted file namespaces (`contracts.wire`, `contracts.routes`, ...); works today because names are unique | Optional: keep as-is (documented neutral-contract split) or move one namespace to `contracts` if the compiler/prelude prefers a single qualified namespace |

All other package names match their directory basename and namespace (`apps/controller`,
`apps/daemon`, `apps/installer`, `apps/recover`, `apps/release`, `apps/signer`, and the 25
other packages).

### Constructors and aliases (`T.new` / `T.from_*` / `T.try_*` / `T.as_*`)

| File:line | Symbol | Deviation | Suggested follow-up |
| --- | --- | --- | --- |
| `packages/runtime/cef_cdp/transport.blood:400` | `priv fn try_decode_chunked` | Ordinary chunked-body parser, not an immediate non-blocking attempt (guide reserves `try_*` for `try_send`/`try_with`/`try_push`-style calls) | Rename to `decode_chunked` (reserved file — coordinate with the transport owner) |
| `packages/runtime/steam/qam_mode.blood:561` | `MountSlot.try_mount` | In-memory state transition returning `.Mounted`/`.AlreadyMounted`; it does not block or grow, so it is borderline for `try_*` | Rename to `mount` or document it as an immediate attempt |
| `packages/runtime/replay/cache.blood:334` | `ReplayCache.try_acquire_permit` | Immediate non-blocking permit check — compliant | None |
| `packages/runtime/cef_cdp/transport.blood:155,179` | `try_recv`, `try_send` | Private non-blocking socket calls — compliant | None |
| `packages/platform/storage/safe_path.blood:177,249,368,396` | `SafePath.new`, `SafePath.open`, `SafePathSet.new`, `SafePathSet.from_existing` | Fallible constructors/validators; guide distinguishes `new` from validating `from_*`. `SafePathSet.new` and `from_existing` are both fallible root-set builders | Later pass: consider `SafePath.from_root` / `SafePathSet.from_roots` (keep `new` only if it becomes infallible); no alias rename now |
| `packages/runtime/cef_cdp/transport.blood:1249` | `CdpAdapter.new` | Fallible config validator returning `Result`; guide suggests `from_*` for validating constructors | Rename to `from_config` in a later pass (reserved file) |
| 19 files (below) | `Enum.as_str` | Guide retires copying `as_str(...) -> str` helpers in favor of `to_str` or a borrowed `view str` | Rename to `to_str` (or return borrowed view) in a later mechanical pass |

The 19 `as_str` helpers are at:
`packages/lifecycle/admin/decision.blood:35`,
`packages/lifecycle/trust/trust.blood:45`,
`packages/lifecycle/backup/manifest.blood:39`,
`packages/lifecycle/host/install_manifest.blood:476`,
`packages/lifecycle/activation/activation.blood:54`,
`packages/runtime/steam/qam_mode.blood:65,122,141`,
`packages/runtime/steam/machine.blood:356,385`,
`packages/runtime/plugins/install.blood:36`,
`packages/runtime/plugins/lifecycle.blood:50`,
`apps/release/archive.blood:50`,
`apps/release/doctor.blood:27`,
`apps/installer/report.blood:22`,
`apps/cli/commands.blood:69,95,124`,
`apps/cli/exec.blood:44`.

No duplicate `try_from_*` aliases were found. `to_*` helpers (`to_bytes`, `to_http_method`,
`to_socket_addr`, ...) return owned values as expected.

### Test file layout

- All 42 test files follow the sibling `*_tests.blood` pattern; no test file was renamed.
- Only `packages/contracts` declares explicit `Batch` entries in its `package.blood`; the other
  28 packages, the 5 apps with tests and `tools/dto-gen` rely on the implicit default test
  batch (allowed by Blood 0.0.22, tests are skipped by builds).
- Apps without test files: `apps/controller`, `apps/signer` (bootstrap shells).
- Package without its own test file: `packages/platform/storage/pure` (pure helpers are covered
  indirectly through `storage` and `host_fs` tests).

## Open TODOs and accidental leftovers

### `TODO` / `FIXME` / `XXX` / placeholder markers in Blood code

| File:line | Marker | Note |
| --- | --- | --- |
| `packages/lifecycle/activation/package.blood:6` | `TODO(verify)` | Deferred `verify` models because `pkg/verify` is not cached in the pinned offline image |
| `packages/lifecycle/activation/activation_tests.blood:6` | `TODO(verify)` | Same cache gap |
| `packages/lifecycle/admin/window_tests.blood:5` | `TODO(verify)` | Same cache gap |
| `packages/runtime/ws_session/session_tests.blood:4` | deferred comment | Optional property test deferred until `verify` is available |
| `packages/lifecycle/trust_crypto/trust_crypto.blood:1` | `TODO(libsodium)` | Replace single-file `std.crypto` backend with audited libsodium; reserved area |
| `packages/runtime/gateway_fetch/package.blood:7` | `TODO(tls_native)` | Outbound HTTPS not implemented |
| `packages/runtime/gateway_fetch/fetch_client.blood:13,58,78,606` | `TODO(tls_native)` | Same; line 78 is the user-visible error string asserted by tests |
| `packages/runtime/gateway_fetch/fetch_tests.blood:9,526,534` | `TODO(tls_native)` | Tests assert the `501 TODO(tls_native)` refusal |
| `apps/release/archive.blood:12` | `TODO(13b/13c)` | Docker extraction/`node --check` follow-up; reserved area |
| `apps/controller/main.blood:1` | `placeholder` | Bootstrap `zerodeckctl` shell |
| `apps/signer/main.blood:1` | `placeholder` | Bootstrap `zerodeck-sign` shell |
| `packages/contracts/contracts_tests.blood:301,328-330` | `placeholder` | Version constants are intentionally empty `DECLARED_*` placeholders tested by parity assertions |

Benign `temporary` word matches (ordinary temporary-file/space wording, not debt):
`apps/cli/exec_tests.blood:3`, `apps/installer/host_install.blood:1225`,
`apps/installer/main.blood:57,63`, `apps/recover/recover.blood:62`,
`packages/lifecycle/host/install_tx.blood:327`.

### Dead comments / cleanup

- Removed the stale `TODO(storage)`/“until `packages/platform/storage` lands” note in
  `packages/platform/archives/path_guard.blood` (storage now exists on this branch).
- No obvious unused-variable dead code was found in the non-reserved audit scope.

### Accidental junk scan

`find . -name '*.orig' -o -name '*.rej' -o -name '*.bak' -o -name '*.log' -o -name 'TODO*'`
outside `.git`/`node_modules` returned no files. No `.orig`, `.rej`, `.bak`, `.log` or `TODO*`
leftovers are present.
