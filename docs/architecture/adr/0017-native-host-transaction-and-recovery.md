# 0017 — Native host transaction and independent recovery journal

## Context

The old `bootstrap.sh` combined archive verification, file installation, service changes and
readiness in a Bash program. Recovery was another Bash path, so a controller regression or a broken
shell parser could make an interrupted install unrecoverable.

## Decision

- `zerodeck-install host` runs the host transaction in Rust. It verifies the manual and managed
  archives, writes `state/recovery-journal.json` before the first mutation, backs up the controller,
  units, recovery binary and `UpdateState`, installs the generation, enables/starts units, waits for
  the real authenticated `/readyz` identity, records `UpdateState.host`, and writes the commit marker
  only after the state commit is durable.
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
