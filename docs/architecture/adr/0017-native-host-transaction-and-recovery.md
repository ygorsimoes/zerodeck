# 0017 — Native host transaction and independent recovery journal

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The old `bootstrap.sh` combined archive verification, file installation, service changes and
readiness in a Bash program. Recovery was another Bash path, so a controller regression or a broken
shell parser could make an interrupted install unrecoverable.

## Decision

- `zerodeck-install host` runs the host transaction in Rust. It copies both archives into a
  root-private directory, verifies the descriptor digests, compares the manual and managed
  `release.json` identity with the signed expected version/build, and writes one recovery journal
  covering every mutated controller, unit, config, keep-list, `current` and `UpdateState` path.
- It switches `current` before stopping the old unit, starts the new unit, and verifies the full
  authenticated identity (unit invocation, main PID, version, build, Python host, frontend and RPC
  ping) before recording `UpdateState.host` and writing the commit marker.
- The bootstrap prepare/confirm steps reuse the host journal instead of starting a second one. A
  failure stops/disables whatever the transaction started and restores every journaled path.
- `crates/zerodeck-recover` is a separate, minimal binary. It understands only the journal and
  marker; it does not link the controller or parse `UpdateState`. It restores backups unless the
  committed transaction id matches.
- The monotonic trust file (`state/trust.json`) is never listed in a journal and is never restored.

## Consequences

- A controller bug cannot make the recovery journal unreadable, and a rollback cannot rewind channel
  sequences, preview revocations or trusted time.
- The host transaction is testable with the same fake systemd/readiness seams as the runtime
  lifecycle, without root or a VM.
- The packaged manual archive ships both `zerodeck-install` and `zerodeck-recover`.

## Status

Accepted.
