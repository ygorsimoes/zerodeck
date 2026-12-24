# 0020 — Minimal Bash entry and a Rust installer

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

`install.sh` grew into a second implementation of manifest verification, downloads, extraction and
host installation. Two implementations of the same trust checks drift.

## Decision

- `install.sh` is a minimal Bash entry point. It embeds the pinned Rust installer digest and the
  release keys, downloads exactly that helper, verifies its SHA-256, and executes it.
- `zerodeck-install` verifies the signed install manifest, plans the download and free space,
  downloads the exact archives with bounded size and SHA-256 verification, extracts the manual
  archive with path/entry checks, and elevates only for `zerodeck-install host`.
- The helper is copied to a root-only location before execution and revalidated there; there is no
  TOCTOU window between verification and execution.
- The public `zerodeck` command wraps the controller: status/update/upgrade/switch/rollback/repair/
  doctor/logs/backup/restore/uninstall/completions, JSON/quiet/no-color/check/yes/offline, and
  auto-sudo only for mutating commands. `zerodeckctl` keeps administrative semantics.

## Consequences

- The trust-critical path has one implementation, written in Rust and tested with the controller.
- The shell entry is small enough to audit and cannot silently diverge from the manifest rules.
- Users get a stable command name; maintainers keep the explicit controller for recovery scripts.

## Status

Accepted.
