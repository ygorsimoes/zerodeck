# 0001 — Confirm a plugin update before discarding the previous tree

## Context

The installer renamed a validated staging tree into place and deleted the replaced directory
immediately. A backend that then failed to import left the plugin broken with no way back, and a
crash between the two renames could leave the target missing.

## Decision

Keep the replaced tree parked as `.<directory>.previous-<uuid>` until the new backend reports
ready (`ManagedPlugin::wait_ready`). On failure, restore the parked tree and restart its worker.
Reconcile parked and staging trees at daemon startup. Record the installed artifact digest in
`.zerodeck-revision` and expose it as `PluginSummary.revision`, so a reinstall of the same version is
a new frontend generation.

Frontend-only plugins have no backend to confirm; their package is validated before the swap and
the tree is confirmed immediately.

## Consequences

- Install waits for the worker's readiness observation (about two seconds) before answering.
- A code rollback does not undo data migrations the new version already ran.
- Startup repairs an interrupted replacement instead of leaving the plugin absent.
- `--check-config` stays read-only and never reconciles.

## Status

Accepted.
