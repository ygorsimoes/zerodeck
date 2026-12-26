# ZeroDeck Blood — Repository Layout Map (PR #127)

- **Date:** 2026-12-25
- **Branch / HEAD:** `refactor/zerodeck-blood` (PR #127, wave 3 close-out)
- **Workspace size:** **43** Blood manifests — `7` `apps/*`, `35` `packages/**`, `1` `tools/dto-gen`.
- **Source size:** **373** `.blood` files / **135,719** lines under `packages/` + `apps/` (**380** / **137,174** incl. `tools/dto-gen`).
- **Tests:** **90** `*_tests.blood` files; **750** native tests passing with
  `BLOOD_TEST_TIMEOUT_MS=60000`
  (`picked=750 executed=750 passed=750 failed=0 skipped=0 refused=0`).
- **Verified status:** `blood check` (`ok: check`), `check-graph.sh` (`ok (43 pacotes)`),
  `check-version.sh` (`ok (0.1.7)`), `check-license.sh`
  (`ok (5 dependencias travadas, licencas e origens verificadas)`).

This is the reading map for PR #127: use the tables below to go from a directory to its purpose,
capability ceiling, C shims and tests. See [`final-report.md`](final-report.md) for the full
migration close-out and [`ci-status.md`](ci-status.md) for the CI pipeline.

## Final tree

```text
apps/
  cli/
  controller/                 # split modules: main, admin_ops, dashboard, doctor, entry_ops,
                              # network, preview_net, release_download, state_store, status,
                              # steam_preflight, operations, operations_{activate,backup,install,
                              # logs,qam,restore,restore_command,switch,uninstall,update,
                              # update_cli,upgrade}.blood
  daemon/
  installer/
  recover/
  release/
  signer/
packages/
  contracts/
  lifecycle/
    activation/ admin/ backup/ boot_fs/ host/ host_fs/ journal/ journal_fs/
    recover_reader/ selection/ staging/
    state/                    # state_{codec,json,model,parse,preview,transitions}.blood
    trust/
    trust_crypto/             # sodium_ed25519.c (audited libsodium Ed25519)
  platform/
    archives/
    dns_native/               # dns_native.c (POSIX getaddrinfo resolver)
    hash/
    network/policy/
    notify/
    processes/                # spawn.c (worker spawn + credential drop)
    storage/                  # safe_open.c (path jail)
    storage/pure/
    tls_native/               # tls_native.c (OpenSSL 3 client TLS 1.2+)
  runtime/
    cef_cdp/ gateway_fetch/ gateway_http/ http_policy/ inventory/ plugins/
    replay/ steam/ steam_bundle/ ws_session/
  terminal/                   # canvas, input, machine, model, parse, render, theme
tools/
  blood/{Dockerfile,README.md}
  check-graph.sh              # package graph, caps, crypto and FFI boundary guard
  check-license.sh            # fail-closed lockfile SPDX/source/commit/hash policy
  check_licenses.sh           # compatibility wrapper forwarding to check-license.sh
  check-version.sh            # single version source guard (VERSION = 0.1.7)
  gen-version.sh              # declared version synchronization tool
  dto-gen/                    # deterministic 44-file TypeScript binding generator
contracts/dto/                # 43 neutral DTO JSON descriptions + README.md
package.lock                  # pinned Blood dependencies
package-licenses.json         # reviewed SPDX metadata for every locked entry
hosts/python/                 # zerodeck-py-host, no third-party runtime dependencies
frontend/                     # @zerodeck/frontend (React externalized to Steam CEF globals)
deploy/ scripts/ docs/ notes/ website/   # deployment, helpers, docs, historical notes, site
```

## Package map

### Apps (`apps/*`)

| Path | Package / entry | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `apps/cli` | `cli` / `zerodeck_cli.main` | Public `zerodeck` CLI: parser, completions, delegation and rendering | `[.Stdio, .Env, .Fs, .Process]` | 44 |
| `apps/controller` | `controller` / `controller.main` | `zerodeckctl`: state, status, doctor, admin, network and split `operations_*` modules (including `bootstrap`/`unquarantine`/`adopt-plugin`) | `[.Clock, .Env, .Fs, .Net, .Process, .Random, .Scheduler, .Stdio]` | 56 |
| `apps/daemon` | `daemon` / `daemon.main` | `zerodeckd`: HTTP/WS gateway, replay dispatch, supervised Python/native workers, plugin events, transactional installs, admin/CEF wiring | `[.Clock, .Env, .Fs, .Net, .Process, .Random, .Scheduler, .Stdio]` | 68 |
| `apps/installer` | `installer` / `installer.main` | `zerodeck-install`: verified local-archive host transaction and online channel/exact/preview installer | `[.Stdio, .Env, .Fs, .Process, .Clock, .Random]` | 21 |
| `apps/recover` | `recover` / `recover.main` | Independent `zerodeck-recover` binary (depends only on `recover_reader`) | `[.Fs, .Stdio, .Env, .Process]` | 20 |
| `apps/release` | `release` / `release.main` | Release tooling: version, archive, doctor, signing, publish, attestation, packaging, plan/cut, channels, previews and qualification | `[.Stdio, .Fs, .Process, .Env, ...]` | 52 |
| `apps/signer` | `signer` / `signer.main` | Offline `zerodeck-sign` Ed25519 signer backed by `trust_crypto` | `[.Stdio, .Fs, .Random]` | 4 |

### Packages — `packages/contracts`

| Path | Package | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `packages/contracts` | `contracts` | Neutral wire DTOs, error codes, limits, routes and versions (`contracts.*`) | `[]` | 26 |

### Packages — `packages/lifecycle/*`

| Path | Package | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `packages/lifecycle/activation` | `activation` | Pure 10-checkpoint activation machine and recovery decisions | `[]` | 18 |
| `packages/lifecycle/admin` | `admin` | Pure admin window, plan validation (ADR 0024) and operation-state rules | `[]` | 19 |
| `packages/lifecycle/backup` | `backup` | Pure backup manifest (v1/v2) and restore decision rules | `[]` | 12 |
| `packages/lifecycle/boot_fs` | `boot_fs` | Per-boot recovery marker adapter (`boot_id`) | `[.Fs]` | 5 |
| `packages/lifecycle/host` | `host` | Pure host install/uninstall, adoption, boot gate and integration machines | `[]` | 15 |
| `packages/lifecycle/host_fs` | `host_fs` | Filesystem, `systemctl` process and clock adapters for `host` | `[.Fs, .Process, .Clock]` | 12 |
| `packages/lifecycle/journal` | `journal` | Pure v1 durable recovery-journal kernel | `[]` | 7 |
| `packages/lifecycle/journal_fs` | `journal_fs` | Filesystem adapter for the `journal` kernel | `[.Fs]` | 9 |
| `packages/lifecycle/recover_reader` | `recover_reader` | Independent recovery-journal reader for `zerodeck-recover` | `[]` | 9 |
| `packages/lifecycle/selection` | `selection` | Pure channel, pin, preview selection, anchor and rollback state | `[]` | 13 |
| `packages/lifecycle/staging` | `staging` | Pure download and extraction `StagePlan` planning | `[]` | 6 |
| `packages/lifecycle/state` | `state` | Shared `UpdateState` v2 codec, strict JSON parser and SemVer 2.0.0 (`state_*.blood`) | `[]` | 19 |
| `packages/lifecycle/trust` | `trust` | Pure monotonic trust floor (`state/trust.json`, schema v1) | `[]` | 16 |
| `packages/lifecycle/trust_crypto` | `trust_crypto` | Audited `libsodium` Ed25519 `verify_strict` boundary (`sodium_ed25519.c`) | `[]` (with `ffi`) | 14 |

### Packages — `packages/platform/*`

| Path | Package | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `packages/platform/archives` | `archives` | Incremental ZIP/TAR readers, path guards, seeded Zip-Slip fuzz | `[.Fs]` | 19 |
| `packages/platform/dns_native` | `dns_native` | Narrow POSIX `getaddrinfo` DNS resolver shim (`dns_native.c`) | `[.Net]` (with `ffi`) | 4 |
| `packages/platform/hash` | `hash` | Pure SHA-256 implementation and test vectors | `[]` | 4 |
| `packages/platform/network/policy` | `network_policy` | Pure outbound HTTP/SSRF policy, DNS pinning and redirect/proxy rules | `[]` | 9 |
| `packages/platform/notify` | `notify` | Minimal `sd_notify(3)` adapter over Unix sockets | `[]` (with `ffi`) | 4 |
| `packages/platform/processes` | `processes` | Worker-spawn shim (`spawn.c`): pgroup, uid/gid drop, `PDEATHSIG`, inherited fd | `[]` (with `ffi`) | 14 |
| `packages/platform/storage` | `storage` | Durable atomic writes, layouts, ownership checks, `statvfs` and `SafePath` (`safe_open.c`) | `[.Fs, .Clock, .Env]` | 35 |
| `packages/platform/storage/pure` | `storage_pure` | Pure storage domain rules (exercised via `storage` and `host_fs`) | `[]` | 0 |
| `packages/platform/tls_native` | `tls_native` | OpenSSL 3 client TLS 1.2+ boundary (`tls_native.c`, `BIO_NOCLOSE`) | `[.Net, .Clock]` (with `ffi`) | 4 |

### Packages — `packages/runtime/*`

| Path | Package | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `packages/runtime/cef_cdp` | `cef_cdp` | Loopback DevTools HTTP + RFC 6455 WebSocket CDP transport | `[.Net, .Clock]` | 9 |
| `packages/runtime/gateway_fetch` | `gateway_fetch` | Streaming `/fetch` CORS proxy over `pkg/http`, `network_policy` and `FetchTls` | `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]` | 6 |
| `packages/runtime/gateway_http` | `gateway_http` | HTTP/1.1 router, auth/host guard and WebSocket loop over `pkg/http` | `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]` | 30 |
| `packages/runtime/http_policy` | `http_policy` | Pure HTTP policy helpers (exercised via gateway suites) | `[]` | 0 |
| `packages/runtime/inventory` | `inventory` | Pure filepicker, settings, plugin inventory and debug watch rules | `[]` | 5 |
| `packages/runtime/plugins` | `plugins` | Pure plugin install journal, lifecycle/snapshot rules and privilege policy | `[]` | 20 |
| `packages/runtime/replay` | `replay` | Pure WebSocket call admission, deduplication, ACK, cache and `FULL_SYNC` | `[]` | 19 |
| `packages/runtime/steam` | `steam` | Pure CEF state machine, QAM mode rules and timings | `[]` | 44 |
| `packages/runtime/steam_bundle` | `steam_bundle` | Pure QAM bundle assembly (`BOOTSTRAP_PAGE_JS`), confirmation and CDP codecs | `[]` | 7 |
| `packages/runtime/ws_session` | `ws_session` | Pure RFC 6455 frame codec and per-connection state machine (seeded fuzz) | `[]` | 20 |

### Packages — `packages/terminal`

| Path | Package | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `packages/terminal` | `terminal` | Pure dashboard state machine, data models, key decoder, theme and renderer | `[]` (`test_caps: [.Fs]`) | 21 |

### Tools (`tools/*`)

| Path | Package / script | Purpose | Caps | Tests |
| --- | --- | --- | --- | ---: |
| `tools/dto-gen` | `dto_gen` / `dto_gen.main` | Generates 44 TypeScript protocol bindings from `contracts/dto/*.json` | `[.Fs]` | 11 |
| `tools/blood` | Dockerfile + README | Pinned Blood `0.0.22` image with Clang/lld 18, `libsodium-dev`, `libssl-dev` | — | — |
| `tools/check-graph.sh` | shell guard | Enforces package graph, caps, `pkg/http`, crypto bans and `allow_ffi` | — | — |
| `tools/check-license.sh` | shell guard | Fail-closed SPDX/source/commit/hash check against `package-licenses.json` | — | — |
| `tools/check_licenses.sh` | shell wrapper | Compatibility wrapper forwarding to `tools/check-license.sh` | — | — |
| `tools/check-version.sh` | shell guard | Verifies `VERSION` (`0.1.7`) matches all declared version markers | — | — |
| `tools/gen-version.sh` | shell tool | Synchronizes declared version markers from `VERSION` | — | — |

### Non-Blood tree

| Path | Purpose |
| --- | --- |
| `contracts/dto` | 43 neutral DTO descriptions (`schema: 1`) plus `README.md` |
| `hosts/python` | `zerodeck-py-host` Python 3.10+ plugin worker host (`dependencies = []`) |
| `frontend` | `@zerodeck/frontend` React/TypeScript UI for Steam CEF (`SP_REACT`/`SP_JSX`/`SP_REACTDOM`) |
| `deploy`, `scripts`, `website`, `docs`, `notes` | systemd/Polkit/update/perf assets, helpers, docs site, canonical docs, historical notes |

Former Rust crates (`crates/*`), Cargo manifests, `rust-toolchain.toml`, `rustfmt.toml`,
`deny.toml`, and Rust `fuzz/*.rs` targets were removed in block 15 — see
[`rust-removal.md`](rust-removal.md).

## Open TODOs in Blood code (snapshot post-wave-3)

| File:line | Marker | Note |
| --- | --- | --- |
| `packages/lifecycle/activation/package.blood:6` | `TODO(verify)` | `pkg/verify` not cached in the pinned offline dev image |
| `packages/lifecycle/activation/activation_tests.blood:6` | `TODO(verify)` | Same offline cache gap |
| `packages/lifecycle/admin/window_tests.blood:5` | `TODO(verify)` | Same offline cache gap |

The former `apps/release/archive.blood` `TODO(13b/13c)` was closed by D1 Docker packaging and
`docs-links`; no release workflow gate remains disabled.

## C shims (exact list of 5)

- `packages/lifecycle/trust_crypto/sodium_ed25519.c` — audited `libsodium` Ed25519 boundary
- `packages/platform/dns_native/dns_native.c` — POSIX `getaddrinfo` DNS resolution shim
- `packages/platform/processes/spawn.c` — worker spawn, credential drop, `PDEATHSIG`, inherited fd
- `packages/platform/storage/safe_open.c` — path-jail descriptor open helpers and `statvfs`
- `packages/platform/tls_native/tls_native.c` — OpenSSL 3 client TLS 1.2+ (`BIO_NOCLOSE`)
