# Architecture overview

ZeroDeck is a clean-room, MIT-licensed plugin loader for Steam Deck built as one Blood `0.0.28`
workspace with 44 members: eight apps, 34 packages, `tools/dto-gen` and the non-shipped `bench`
package.
Pure domain packages make decisions (`caps: []`) and adapters composed in `main` perform I/O. The
workspace graph, capability ceilings, FFI/crypto source rules and lock license policy are enforced
by `zerodeck-policy graph` and `zerodeck-policy license` in `apps/policy` (run via
`just check-policy` and the required `blood` CI job's `just check-blood`), with the workspace
declared in `workspace.blood`; `zerodeck-release versions check` verifies the declared version
markers.

`zerodeckd` serves the authenticated HTTP/WebSocket gateway on `127.0.0.1:1337` (rejecting
non-loopback `SERVER_HOST`/`--host` unless `ZERODECK_ALLOW_NON_LOOPBACK=1|true`), serves the React
panel to Steam CEF and supervises plugin workers. Python backends run with the `decky` module, and
plugin frontends are served as ESM or legacy bundles under the path jail. `PluginAssetLoader` splits
`metadata*` (`openat(O_NOFOLLOW)` + `fstat` via `SafePath`) from `load*` so conditional GET `304`
responses avoid reading payload bytes, and `utilities/filepicker` is admitted before directory
listing (`handle_filepicker_call`). Async plugin installs reserve their canonical name and target
directory in `CallCoordinator.plugin_install_reservations` across the swap window. The reactor loop
preserves `ExitReason` (`Requested` exits `0`; fatal HTTP/WS step errors log `reactor.fatal` and exit
`1`), `update_worker_degradation` emits `worker.degraded` on sustained orphaned wire calls without
changing ADR-0002 semantics, and shutdown writes a single bounded `counters.snapshot` log line (no
metrics route or port).

Lifecycle packages own update, activation, trust, recovery and admin decisions. Platform packages
isolate storage, archives, network policy, processes, hashing and the native TLS/DNS adapters.
The isolated `trust_crypto` package holds Ed25519 signing and verification; `pkg/tls` backends
(such as `tls.io` and `tls.awslc`) and `std.crypto` are blocked from production paths, with only
the plaintext-safe `tls.Tls` capability / `tls.Disabled` provider allowed for `gateway_http` and
`apps/daemon`. Trust state and the recovery journal are root-owned, and `zerodeck-recover` restores
installations independently of the controller.

For the rationale behind kept-external and kept-custom boundaries on Blood `0.0.28`, see
[ADR 0023](adr/0023-tls-and-crypto-boundary.md) (OpenSSL 3 / libsodium vs AWS-LC),
[ADR 0024](adr/0024-native-dns-resolver.md) (async DNS shim),
[ADR 0025](adr/0025-kept-custom-codecs-and-boundaries.md) (kept-custom codecs and OS shims), and
the [Blood catalog and language survey](blood-catalog.md).

See the [threat model](threat-model.md), [wire protocol](wire-protocol.md) and
[compatibility matrix](compatibility-matrix.md) for the contracts.
