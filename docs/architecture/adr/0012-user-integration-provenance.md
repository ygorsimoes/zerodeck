# 0012 — Recorded user-level integration and same-build repair

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The installer publishes a link to the root-owned controller and, with `--add-path`, a marked PATH
block. Uninstall only knew the default `~/.local/bin` link and recognised a block by its markers plus
an `export PATH=` line, so a custom bin directory or a user edit could be removed or left behind
without a record of what the installer actually created. A launcher downloaded from release N could
also install Stable N−1 while qualification was pending, and re-running the installer for the build
already active still opened a privileged bootstrap transaction and a new backup.

## Decision

- `install.sh` writes `~/.local/state/zerodeck/install-integration.json` (schema 2) after creating
  the user command, PATH blocks and Desktop entries. It records the target user, the home it wrote
  under, every link with its target and whether this run created it, and for each shell block or
  Desktop entry the exact SHA-256 of the bytes written plus a creation flag. Schema 1 records are
  still read conservatively.
- `--add-path` writes marked blocks to `~/.bashrc` and `~/.profile` for Bash (interactive and login)
  or `~/.zshrc`/`~/.zprofile` for Zsh. Blocks are idempotent and remain opt-in. Fish is reported as
  unsupported instead of writing a POSIX snippet it would not read.
- User-level cleanup is a separate command (`zerodeckctl uninstall --user-integration`) run as the
  desktop user. The privileged uninstall re-executes that command with the `sudo` user's UID/GID,
  or with the owner resolved from `/home/deck` and `/etc/passwd` when a root systemd oneshot has no
  `SUDO_*` environment. It never reads the record or removes anything under the home as root.
  With a valid record, only artifacts marked as created and still matching their target or digest are
  removed. Paths outside the target home, unknown shell files, symlinked files, malformed records,
  unsupported schemas and edited blocks are preserved with their record. A missing record removes
  only an exact legacy `.profile` block; ambiguous links and Desktop entries are preserved with an
  explanation.
- A versioned Desktop launcher passes its own tag as `ZERODECK_INSTALL_PINNED_TAG`. The installer
  refuses a signed channel that selects another tag before any archive download. A universal
  installer that omits the pin keeps the channel behaviour.
- A repeat install takes the user-only repair path only when the active generation digest is exactly
  the authorized managed digest, the public status has no pending transaction and confirms it, the
  controller version matches, the host files exist, and the daemon proves the same version, build,
  invocation and Python readiness. Anything unproven falls back to the normal host plan.
  `--force-reinstall` opts into the host transaction.
- Interactive installation offers PATH setup once; noninteractive callers pass `--add-path`. Blocks
  go to `~/.bashrc` plus the first readable of `.bash_profile`, `.bash_login`, `.profile` (or Zsh
  files), and a fresh login and interactive Bash are verified with an isolated `HOME`.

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

Accepted.
