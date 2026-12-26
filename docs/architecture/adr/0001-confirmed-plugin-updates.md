# 0001 — Confirm a plugin update before discarding the previous tree

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The installer renamed a validated staging tree into place and deleted the replaced directory
immediately. A backend that then failed to import left the plugin broken with no way back, and a
crash between or after the renames could leave an ambiguous plugin store. Parking the previous tree
alone does not prove which tree is valid after an abrupt death.

## Decision

Park the replaced tree as `.<directory>.previous-<uuid>` and write a durable per-install journal at
`.zerodeck-install-<directory>.json` before moving anything. The journal is written atomically and
records the directory, the candidate revision, a unique install identity, the optional parked-tree
name, and one of three states:

- `prepared` — the journal exists, but the swap may not have started or completed.
- `published` — the candidate is in place and no ready worker has confirmed it.
- `confirmed` — the candidate is confirmed and only cleanup remains.

The candidate tree carries the unique identity in `.zerodeck-install-id`; the revision marker
remains the frontend generation identity. The staged tree, its markers and their directories are
fsynced before the journal can publish or confirm the candidate.

`PendingReplacement::confirm` writes `confirmed` before removing the parked tree and journal. If the
confirmation write fails, it leaves the replacement unfinalized so Drop restores the previous tree
instead of reporting a success that the next boot would undo. `rollback` restores the parked tree
and leaves the journal for startup recovery if it cannot finish. Dropping an unfinalized replacement
attempts a best-effort rollback, but the journal is the recovery source when the process dies
abruptly.

At startup, `reconcile_plugin_installations` trusts the journal state rather than the existence of
the target:

- `prepared` or `published` is unconfirmed. Recovery deletes a target only when its
  `.zerodeck-install-id` matches the journal; it restores the parked tree, or removes a first
  install entirely. A `prepared` journal whose swap never started leaves the old tree in place. A
  missing expected backup, a missing identity, or a mismatched identity fails closed; recovery never
  deletes a tree it cannot prove is the candidate.
- `confirmed` is cleaned up only: the parked tree and journal are removed, and the installed tree is
  kept even if the journal points at a missing backup. A cleanup failure is logged and retried on a
  later startup; it does not make the daemon unbootable.
- A legacy parked tree without a journal is restored only when the target is absent and exactly one
  backup exists. A parked tree beside a present target is preserved and warned about, never deleted.
- Uninstall removes the install journal and every parked tree for that directory before deleting the
  target, so a later startup cannot resurrect a plugin the user removed.

A reconciliation failure is fatal to daemon startup. `--check-config` remains read-only and does not
reconcile.

Record the installed artifact digest in `.zerodeck-revision` and expose it as
`PluginSummary.revision`, so a reinstall of the same version is a new frontend generation.
Frontend-only plugins have no backend to confirm; their package is validated before the swap and
the tree is confirmed immediately.

## Consequences

- An abrupt death after the swap can no longer promote unconfirmed code; startup rolls it back or
  refuses to guess.
- A first install that dies before confirmation is removed, leaving no target.
- An ambiguous store now stops the daemon instead of silently choosing a tree; an operator may need
  to inspect the journal and parked trees.
- Install waits for the worker's readiness observation (about two seconds) before answering.
- A code rollback does not undo data migrations the new version already ran.
- `--check-config` stays read-only and never reconciles.

## Status

Accepted; revised in place to require a durable install journal.
