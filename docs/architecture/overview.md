# Architecture overview

ZeroDeck is a clean-room, MIT-licensed plugin loader for Steam Deck built as one Blood `0.0.30`
workspace whose membership is declared in [`workspace.blood`](../../workspace.blood). Pure domain
packages make decisions (`caps: []`); I/O adapters carry per-package capability ceilings and are
composed in `main`. The package graph, capability ceilings, FFI/crypto source rules and lock
license policy are enforced by `zerodeck-policy graph` and `zerodeck-policy license` in `apps/policy`
(run via `just check-policy` and the required `blood` CI job's `just check-blood`);
`zerodeck-policy graph --json` (or `just graph`) is the machine-readable package map (`nodes`
and `edges`), and `zerodeck-release versions check` verifies the declared version markers.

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

[`workspace.blood`](../../workspace.blood) declares the member globs, toolchain and grants, and each
workspace member owns a `package.blood` whose first `///` line states its responsibility. The
generated map is the single source for the current member list and dependency graph:
`zerodeck-policy graph --json` (wrapped by `just graph`) emits deterministic `nodes` (`dir`,
`name`, `caps`, `test_caps`, `deps`, `doc`) and `edges` (`from`, `to`) derived from those manifests.
Read that JSON (or the manifests) rather than copying member lists or counts into prose; review
ownership falls back to [`.github/CODEOWNERS`](../../.github/CODEOWNERS).

The Python worker host (`hosts/python`) and React frontend (`frontend`) are separate non-Blood
components of the product.

## Source-of-truth pointers

| Topic | Canonical source |
|---|---|
| Workspace membership, toolchain and grants | [`workspace.blood`](../../workspace.blood) and each `package.blood` |
| Generated package map (`nodes`/`edges`, caps, deps, doc) | `zerodeck-policy graph --json` / `just graph` |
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
