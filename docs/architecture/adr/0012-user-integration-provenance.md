# 0012 — Recorded user-level integration and same-build repair

## Context

The installer design publishes a link to the root-owned controller and an optional marked PATH
block. Without an ownership record, uninstall cannot tell a link or block the installer created
from a user edit. A launcher downloaded from release N could also install Stable N−1 while
qualification was pending, and re-running the installer for the build already active could open a
privileged bootstrap transaction and a new backup.

## Decision

- The ownership policy in `packages/lifecycle/host/user_integration.blood` validates a schema 2
  `~/.local/state/zerodeck/install-integration.json` record for the target user, the home it wrote
  under, every link with its target and whether the installer created it, and for each shell block
  or Desktop entry the exact SHA-256 of the bytes written plus a creation flag. Schema 1 records are
  read conservatively.
- The same policy defines marked Bash/Zsh PATH blocks (idempotent and opt-in, with Fish reported as
  unsupported) and conservatively removes only artifacts marked as created whose bytes still match.
  Paths outside the target home, unknown shell files, symlinked files, malformed records, newer
  schemas and edited blocks are preserved with their record; a missing record removes only an
  exact legacy `.profile` block.
- User-level cleanup is designed as `zerodeckctl uninstall --user-integration` run as the desktop
  user, never as root. The privileged uninstall resolves the desktop owner from the invoking `sudo`
  user or `/home/deck` and `/etc/passwd`.
- The generated desktop launcher passes its own tag to `install.sh` as `--version <tag>`.
  `install.sh` forwards that selector to `zerodeck-install`, so an exact-version install follows
  that signed descriptor instead of a moving channel pointer.
- `--force-reinstall` opts into the host transaction for a repeat install.

## Consequences

- The user-level artifacts have an explicit, bounded ownership record; ambiguous edits are kept.
- A launcher published for N can no longer silently install N−1, at the cost of requiring the user
  to download the matching installer when Stable has not caught up yet.
- Repairing a damaged menu entry or PATH no longer creates a bootstrap backup or restarts Steam or
  the daemon.
- The record is deliberately outside the root-owned state directory and contains no secret, so it is
  readable by the desktop user and removable without elevation. It does not influence privileged
  writes; the uninstaller validates every path again before using it.

## Status

Accepted. The pure ownership and cleanup policy is implemented and tested in
`packages/lifecycle/host/user_integration.blood` and `host_tests.blood`. The current Blood installer
adapter publishes `/home/.zerodeck/bin/zerodeck` and does not yet create the `~/.local/bin` link,
shell PATH blocks or `install-integration.json` record.
