# Architecture overview

ZeroDeck is a clean-room, MIT-licensed plugin loader for Steam Deck built as one Blood `0.0.29`
workspace with 45 members: nine apps, 34 packages, `tools/dto_gen` and the non-shipped `bench`
package. Pure domain packages make decisions (`caps: []`); I/O adapters carry per-package
capability ceilings and are composed in `main`. The workspace graph, capability ceilings,
FFI/crypto source rules and lock license policy are enforced by `zerodeck-policy graph` and
`zerodeck-policy license` in `apps/policy` (run via `just check-policy` and the required `blood`
CI job's `just check-blood`), with the workspace declared in `workspace.blood`;
`zerodeck-release versions check` verifies the declared version markers.

`zerodeckd` serves the authenticated HTTP/WebSocket gateway on `127.0.0.1:1337` (rejecting
non-loopback `SERVER_HOST`/`--host` unless `ZERODECK_ALLOW_NON_LOOPBACK=1|true`), serves the React
panel to Steam CEF, and supervises Python plugin workers (`decky` module) and static plugin
frontends under the path jail. Plugin frontend assets are served through `SafePath` with separate
metadata and load paths so conditional GET `304` responses avoid reading payload bytes; file
picker calls are admitted before directory listing; async plugin installs reserve canonical name
and target directory across the swap window. The reactor loop exits `0` on requested shutdown and
`1` on fatal HTTP/WS errors. Sustained orphaned worker calls are an observability signal only (no
replay, per ADR 0002), and shutdown writes a single bounded counters summary line with no metrics
route or port.

Lifecycle packages own update, activation, trust, recovery, admin, host-install and backup
decisions; platform packages isolate storage, archives, network policy, processes, hashing, notify
and native TLS/DNS adapters. The isolated `trust_crypto` package holds Ed25519 signing and
verification; `pkg/tls` backends (such as `tls.io` and `tls.awslc`) and `std.crypto` are blocked
from production paths, with only the plaintext-safe `tls.Tls` capability / `tls.Disabled` provider
allowed for `gateway_http` and `apps/daemon`. Trust state and the recovery journal are root-owned,
and `zerodeck-recover` restores installations independently of the controller.

## Workspace layout

| Member | Kind | Responsibility |
|---|---|---|
| `apps/daemon` (`zerodeckd`) | app | Authenticated loopback HTTP/WS gateway, Steam CEF panel serving and plugin supervision |
| `apps/cli` (`zerodeck`) | app | Public user command; delegates privileged operations to the controller |
| `apps/controller` (`zerodeckctl`) | app | Administrative controller for root-owned state and host operations |
| `apps/installer` (`zerodeck-install`) | app | Verified host transaction installer |
| `apps/recover` (`zerodeck-recover`) | app | Independent recovery binary; depends only on `packages/lifecycle/recover_reader` |
| `apps/release` (`zerodeck-release`) | app | Offline release packaging, archive validation, policy/version/badge tooling |
| `apps/signer` (`zerodeck-signer`) | app | Offline release/document signing helper |
| `apps/dev` (`zerodeck-dev`) | app | Developer CLI behind `./scripts/dev` |
| `apps/policy` (`zerodeck-policy`) | app | Graph, license, symbol-floor and sysroot policy verifier |
| `packages/contracts` | package | Dependency-free wire DTOs, route/limit tables and protocol errors (`caps: []`) |
| `packages/lifecycle/activation` | package | Pure activation checkpoint machine |
| `packages/lifecycle/admin` | package | Pure admin window, plan validation and operation-state rules |
| `packages/lifecycle/backup` | package | Pure backup manifest, archive validation and restore planning |
| `packages/lifecycle/boot_fs` | package | Per-boot recovery marker adapter |
| `packages/lifecycle/host` | package | Pure host install/upgrade/uninstall transaction machine |
| `packages/lifecycle/host_fs` | package | Filesystem, process and clock adapters for `host` |
| `packages/lifecycle/journal` | package | Pure recovery-journal schema, parser, serializer and crash decisions |
| `packages/lifecycle/recover_reader` | package | Independent recovery-journal reader and planner |
| `packages/lifecycle/selection` | package | Pure release-channel, pin and preview selection rules |
| `packages/lifecycle/staging` | package | Pure download and extraction planning |
| `packages/lifecycle/state` | package | Pure `UpdateState` v2 model, codec and migration |
| `packages/lifecycle/trust` | package | Pure monotonic trust state, admission and revocation rules |
| `packages/lifecycle/trust_crypto` | package | Isolated audited libsodium Ed25519 boundary |
| `packages/platform/archives` | package | Incremental ZIP and TAR readers for plugin and release archives |
| `packages/platform/dns_native` | package | Narrow POSIX `getaddrinfo` DNS boundary |
| `packages/platform/hash` | package | Pure SHA-256/SHA-1 helpers without `std.crypto` |
| `packages/platform/network_policy` | package | Pure outbound HTTP/SSRF and proxy-header policy |
| `packages/platform/notify` | package | `sd_notify(3)` support for the daemon unit |
| `packages/platform/processes` | package | Single shim for spawning long-lived worker processes |
| `packages/platform/storage` | package | Durable file/directory primitives, path jails and ownership adapters |
| `packages/platform/storage_pure` | package | Pure path-jail, ownership, generation and privilege rules |
| `packages/platform/tls_native` | package | Narrow OpenSSL 3 client TLS boundary |
| `packages/runtime/cef_cdp` | package | Loopback DevTools HTTP/WS transport adapter for Steam CEF |
| `packages/runtime/gateway_fetch` | package | Streaming `/fetch` CORS proxy adapter |
| `packages/runtime/gateway_http` | package | HTTP/1.1 and WebSocket transport adapter for the daemon |
| `packages/runtime/http_policy` | package | Pure HTTP loopback/auth helper predicates |
| `packages/runtime/inventory` | package | Pure plugin inventory settings, file picker and scope policy |
| `packages/runtime/plugins` | package | Pure plugin lifecycle, install journal, privilege and call-admission rules |
| `packages/runtime/replay` | package | Pure WebSocket replay deduplication and call-admission policy |
| `packages/runtime/steam` | package | Pure Steam/CEF supervision and QAM mode policy |
| `packages/runtime/steam_bundle` | package | Pure QAM bundle assembly and CDP/page-message codecs |
| `packages/runtime/ws_session` | package | Pure WebSocket frame codec and session state machine |
| `packages/terminal` | package | Pure dashboard state machine, models, key decoding and rendering |
| `tools/dto_gen` | tool | Offline generator from `contracts/dto/*.json` to TypeScript bindings |
| `bench` | non-shipped | Benchmark suite; never enters the runtime image or release archives |

The Python worker host (`hosts/python`) and React frontend (`frontend`) are separate non-Blood
components of the product.

## Source-of-truth pointers

| Topic | Canonical source |
|---|---|
| Workspace membership, toolchain and grants | [`workspace.blood`](../../workspace.blood) and each `package.blood` |
| Package, FFI, crypto and license policy | [`apps/policy/graph.blood`](../../apps/policy/graph.blood); run `just check-policy` |
| Security policy and threat model | [`SECURITY.md`](../../SECURITY.md) and [`threat-model.md`](threat-model.md) |
| Wire, IPC and manifest contracts | [`wire-protocol.md`](wire-protocol.md) and [`plugin-frontend-abi.md`](plugin-frontend-abi.md) |
| Architecture decisions | [`ADR index`](adr/README.md) |
| Toolchain, images and native builds | [`tools/blood/README.md`](../../tools/blood/README.md) |
| Contributor commands and workflows | [`docs/guides/development.md`](../guides/development.md) |
| Documentation map | [`docs/README.md`](../README.md) |

For the rationale behind kept-external and kept-custom boundaries, see
[ADR 0023](adr/0023-tls-and-crypto-boundary.md) (OpenSSL 3 / libsodium vs AWS-LC),
[ADR 0024](adr/0024-native-dns-resolver.md) (async DNS shim),
[ADR 0025](adr/0025-kept-custom-codecs-and-boundaries.md) (kept-custom codecs and OS shims), and
the historical [Blood catalog and language survey](blood-catalog.md).

See the [threat model](threat-model.md), [wire protocol](wire-protocol.md) and
[compatibility matrix](compatibility-matrix.md) for the contracts.
