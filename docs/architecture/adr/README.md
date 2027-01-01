# Architecture decision records

Short, durable records of decisions that shape ZeroDeck. Each ADR states the context, the decision
and what it costs, so a later change can either follow it or supersede it explicitly.

**Rule of thumb:** do not rewrite an accepted ADR. Add a new one and mark the old one
`Superseded by ADR-NNNN`.

**Format:** `NNNN-title.md` with Context, Decision, Consequences and Status (`Accepted`,
`Superseded`).

## Index

| ADR | Decision | Area | Status |
|---|---|---|---|
| [0001](0001-confirmed-plugin-updates.md) | Confirm a plugin update before discarding the previous tree | Plugins | Accepted |
| [0002](0002-bounded-plugin-calls.md) | Bound plugin calls without retrying them | IPC and host | Accepted |
| [0003](0003-safe-mode.md) | Safe mode is a process flag, not a persisted setting | CEF and diagnostics | Accepted |
| [0004](0004-backup-and-restore.md) | Back up settings and data, never plugin code | Plugin data | Accepted |
| [0006](0006-streaming-plugin-archives.md) | Stream plugin archives to disk instead of buffering them | Plugin installs | Accepted |
| [0007](0007-native-plugin-backends.md) | Compiled native plugin backends use a private socket | Plugins | Accepted |
| [0008](0008-cef-runtime-diagnostics.md) | The page reports its runtime to the CEF supervisor | CEF and diagnostics | Accepted |
| [0009](0009-rootless-migration-requires-a-privileged-helper.md) | Rootless operation is a privileged-helper change, not a `User=` edit | Privilege model | Accepted |
| [0010](0010-installer-trust-boundary.md) | Installer trust boundary and shared install planning | Installer | Accepted |
| [0011](0011-preview-authorization.md) | Preview authorization and offline return | Previews | Accepted |
| [0012](0012-user-integration-provenance.md) | Recorded user-level integration and same-build repair | Installer | Accepted |
| [0013](0013-qualify-drafts-and-release-descriptors.md) | Qualify the draft, then publish and verify promotion | Release train | Accepted |
| [0016](0016-container-qualification.md) | Release qualification runs the Docker lifecycle suite | Qualification | Accepted |
| [0017](0017-native-host-transaction-and-recovery.md) | Native host transaction and independent recovery journal | Installer and recovery | Accepted |
| [0018](0018-channel-selection-and-pinning.md) | Channel selection, pinning and offline rollback | Updates | Accepted |
| [0019](0019-preview-publication.md) | Manual preview publication and signed index | Previews | Accepted |
| [0021](0021-native-qam-adapter.md) | The native QAM adapter is a reversible contract over Steam's UI | Steam UI | Accepted |
| [0022](0022-qam-admin-authorization.md) | QAM administration requires authorization outside the Steam page | Security and QAM | Accepted |
| [0023](0023-tls-and-crypto-boundary.md) | Keep OpenSSL 3 and libsodium instead of `pkg/tls/awslc` and `pkg/crypto/awslc` | Security and TLS | Accepted |
| [0024](0024-native-dns-resolver.md) | Keep the native async DNS resolver shim (`dns_native`) | Networking | Accepted |
| [0025](0025-kept-custom-codecs-and-boundaries.md) | Kept-custom codecs and low-level OS boundaries | Platform and runtime | Accepted |
| [0026](0026-website-web-stack.md) | Keep the modern web stack for `website/` (`EXT-16` / `EXT-19`) | Documentation website | Superseded by [0028](0028-blood-web-docs-site.md) |
| [0027](0027-test-placement.md) | Place Blood tests at package roots and host-language e2e tests under the owning component's `tests/` | Repository structure and testing | Accepted |
| [0028](0028-blood-web-docs-site.md) | Blood Web replaces Astro and Fumadocs for the website | Documentation website | Accepted |

## Related references

- [Blood catalog and language survey](../blood-catalog.md) — snapshot of `std`/`pkg` utilization and language constructs.
- [Compatibility matrix](../compatibility-matrix.md) — current tested behavior.
- [Threat model](../threat-model.md) — assets, trust boundaries and residual risks.
- [Release runbook](../../../deploy/update/RELEASE.md) — operational contract for the release train.
- [Documentation map](../../README.md) — all canonical pages.
