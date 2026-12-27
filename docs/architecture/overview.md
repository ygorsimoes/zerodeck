# Architecture overview

ZeroDeck is a clean-room, MIT-licensed plugin loader for Steam Deck built as one Blood `0.0.24`
workspace with 43 members: seven apps, 35 packages and `tools/dto-gen`.
Pure domain packages make decisions (`caps: []`) and adapters composed in `main` perform I/O. The
workspace graph is enforced by [`tools/check-graph.sh`](../../tools/check-graph.sh) and declared in
`workspace.blood`.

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
