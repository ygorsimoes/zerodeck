# Architecture decision records

Short, durable records of decisions that shape ZeroDeck. Each ADR states the context, the decision
and what it costs, so a later change can either follow it or supersede it explicitly.

**Rule of thumb:** do not rewrite an accepted ADR. Add a new one and mark the old one
`Superseded by ADR-NNNN`.

**Format:** `NNNN-title.md` with Context, Decision, Consequences and Status (`Accepted`,
`Superseded`). Accepted ADRs keep their original text; where the contract still applies, an
implementation note at the top points to [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Index

| ADR | Decision | Area |
|---|---|---|
| [0001](0001-confirmed-plugin-updates.md) | Confirm a plugin update before discarding the previous tree | Plugins |
| [0002](0002-bounded-plugin-calls.md) | Bound plugin calls without retrying them | IPC and host |
| [0003](0003-safe-mode.md) | Safe mode is a process flag, not a persisted setting | CEF and diagnostics |
| [0004](0004-backup-and-restore.md) | Back up settings and data, never plugin code | Plugin data |
| [0006](0006-streaming-plugin-archives.md) | Stream plugin archives to disk instead of buffering them | Plugin installs |
| [0007](0007-native-plugin-backends.md) | Compiled native plugin backends use a private socket | Plugins |
| [0008](0008-cef-runtime-diagnostics.md) | The page reports its runtime to the CEF supervisor | CEF and diagnostics |
| [0009](0009-rootless-migration-requires-a-privileged-helper.md) | Rootless operation is a privileged-helper change, not a `User=` edit | Privilege model |
| [0010](0010-installer-trust-boundary.md) | Installer trust boundary and shared install planning | Installer |
| [0011](0011-preview-authorization.md) | Importable preview authorization | Previews |
| [0012](0012-user-integration-provenance.md) | Recorded user-level integration and same-build repair | Installer |
| [0013](0013-qualify-drafts-and-release-descriptors.md) | Qualify the draft, then publish and verify promotion | Release train |
| [0016](0016-container-qualification.md) | Release qualification runs the Docker lifecycle suite | Qualification |
| [0017](0017-native-host-transaction-and-recovery.md) | Native host transaction and independent recovery journal | Installer and recovery |
| [0018](0018-channel-selection-and-pinning.md) | Channel selection, pinning and offline rollback | Updates |
| [0019](0019-preview-publication.md) | Manual preview publication and signed index | Previews |
| [0020](0020-native-installer-entry.md) | Minimal Bash entry and a Rust installer | Installer |
| [0021](0021-native-qam-adapter.md) | The native QAM adapter is a reversible contract over Steam's UI | Steam UI |
| [0022](0022-qam-admin-authorization.md) | QAM administration requires authorization outside the Steam page | Security and QAM |
| [0023](0023-blood-migration-in-one-pull-request.md) | The ZeroDeck runtime migrates to Blood in a single pull request | Migration |
| [0024](0024-blood-lifecycle-strict-administration.md) | Blood lifecycle persistence mirrors Rust; admin plans keep strict validation | Updates and security |

## Related references

- [Compatibility matrix](../compatibility-matrix.md) — current tested behavior.
- [Threat model](../threat-model.md) — assets, trust boundaries and residual risks.
- [Release runbook](../../../deploy/update/RELEASE.md) — operational contract for the release train.
- [Documentation map](../../README.md) — all canonical pages.
