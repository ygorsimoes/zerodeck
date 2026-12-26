# 0009 — Rootless operation is a privileged-helper change, not a `User=` edit

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The managed daemon currently starts as root because its `ExecStart` is
`zerodeckctl exec-current --root /home/.zerodeck`. That command must read the kernel boot marker
written by `zerodeck-recovery.service` and resolve the active generation under a root-owned store; a
daemon that simply ran with `User=deck` could not read either and would fail closed at every boot.
Activation, recovery and the signed update check also run as root by design, and the panel reads a
snapshot from the same root-owned state directory.

The CEF supervisor and plugin workers already run without privileges relative to the daemon: workers
drop to the host user unless a plugin declares `"root"`, and native backends cannot be root.

## Decision

Do not convert an existing installation to `User=<host user>` by rewriting the unit. That change
would break generation resolution and recovery while appearing to work until the next reboot.

This release ships the safe, independently testable half:

- A `"root"` plugin is refused **before its worker is spawned** when the daemon itself runs without
  privileges (`RootPluginRequiresPrivileges`). Its code, settings and data remain on disk for a
  privileged daemon; it cannot run with fewer privileges than it declared.

The full conversion remains a separate release, gated on a privileged-helper design:

- A small root-only helper (or a redesigned readable generation/recovery contract) must own
  activation, recovery and the boot marker, while the long-running daemon runs as the device user.
- The update-status snapshot needs a contract the unprivileged daemon can read without exposing the
  signing root or mutable privileged state.
- The migration needs a durable journal covering the unit, its drop-ins, enablement, active state and
  the uid/gid/mode of every rewritten path, with recovery in both directions and Docker lifecycle coverage that
  interrupts the conversion and the revert.

It is not a configuration toggle: it changes process identity and the update trust boundary, so it
must be designed against the threat model before adoption.

## Consequences

- No installation silently loses privileged generation resolution.
- A root plugin on a non-root daemon now reports an explicit, actionable failure instead of partial
  behaviour.
- Rootless operation and its migration stay tracked as a separate, lifecycle-gated release.
- The threat model's "privileged helper split" item remains the blocker for that release.

## Status

Accepted. Supersedes no prior decision; it scopes the threat model's "privileged-helper split" item
to a separate release instead of a unit rewrite.
