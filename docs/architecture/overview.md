# Architecture overview

ZeroDeck is a clean-room, MIT-licensed plugin loader for Steam Deck built as one Blood `0.0.24`
workspace with 45 members: eight apps, 35 packages, `tools/dto-gen` and the non-shipped `bench`
package.
Pure domain packages make decisions (`caps: []`) and adapters composed in `main` perform I/O. The
workspace graph, capability ceilings, FFI/crypto source rules and lock license policy are enforced
by `zerodeck-policy graph` and `zerodeck-policy license` in `apps/policy` (run via
`just check-policy` and the required `blood` CI job's `just check-blood`), with the workspace
declared in `workspace.blood`; `zerodeck-release versions check` verifies the declared version
markers.

`zerodeckd` serves the authenticated HTTP/WebSocket gateway on `127.0.0.1:1337`, serves the React
panel to Steam CEF and supervises plugin workers. Python backends run with the `decky` module, and
plugin frontends are served as ESM or legacy bundles under the path jail.

Lifecycle packages own update, activation, trust, recovery and admin decisions. Platform packages
isolate storage, archives, network policy, processes, hashing and the native TLS/DNS adapters.
The isolated `trust_crypto` package holds Ed25519 signing and verification; `pkg/tls` and
`std.crypto` are blocked from production paths. Trust state and the recovery journal are
root-owned, and `zerodeck-recover` restores installations independently of the controller.

See the [threat model](threat-model.md), [wire protocol](wire-protocol.md) and
[compatibility matrix](compatibility-matrix.md) for the contracts.
