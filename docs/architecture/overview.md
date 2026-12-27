# Architecture overview

ZeroDeck is a clean-room, MIT-licensed Decky plugin loader built as one Blood `0.0.22` workspace.
Pure domain packages make decisions (`caps: []`) and adapters composed in `main` perform I/O. The
workspace graph is enforced by [`tools/check-graph.sh`](../../tools/check-graph.sh) and mapped in the
[repository layout](../migration/layout.md).

`zerodeckd` serves the authenticated HTTP/WebSocket gateway on `127.0.0.1:1337`, serves the React
panel to Steam CEF and supervises plugin workers. Python backends run with the `decky` module, and
plugin frontends are served as ESM or legacy bundles under the path jail.

Lifecycle packages own update, activation, trust, recovery and admin decisions. Platform packages
isolate storage, archives, network policy, processes and hashing. The isolated `trust_crypto`
package holds Ed25519 signing and verification; `pkg/tls` and `std.crypto` are blocked from
production paths. Trust state and the recovery journal are root-owned, and `zerodeck-recover`
restores installations independently of the controller.

The Rust → Blood migration is recorded in
[ADR 0023](adr/0023-blood-migration-in-one-pull-request.md); the close-out numbers are in the
[final migration report](../migration/final-report.md). See the [threat model](threat-model.md),
[wire protocol](wire-protocol.md) and [compatibility matrix](compatibility-matrix.md) for the
contracts.
