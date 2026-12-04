# 0012 — Recorded user-level integration and same-build repair

## Context

The installer publishes a link to the root-owned controller and, with `--add-path`, a marked PATH
block. Uninstall only knew the default `~/.local/bin` link and recognised a block by its markers plus
an `export PATH=` line, so a custom bin directory or a user edit could be removed or left behind
without a record of what the installer actually created. A launcher downloaded from release N could
also install Stable N−1 while qualification was pending, and re-running the installer for the build
already active still opened a privileged bootstrap transaction and a new backup.

## Decision

- `install.sh` writes `~/.local/state/zerodeck/install-integration.json` (schema 1) after creating
  the user command and any PATH blocks. It records the target user, the home it wrote under, the
  link and, for each shell file, the exact SHA-256 of the bytes written.
- `--add-path` writes marked blocks to `~/.bashrc` and `~/.profile` for Bash (interactive and login)
  or `~/.zshrc`/`~/.zprofile` for Zsh. Blocks are idempotent and remain opt-in. Fish is reported as
  unsupported instead of writing a POSIX snippet it would not read.
- Uninstall with a valid record removes the recorded link and block only while they still resolve to
  this installation and match the recorded digest. Paths outside the target home, unknown shell
  files, symlinked files, malformed records and edited blocks are preserved with their record. A
  legacy installation without a record keeps the previous marker heuristic.
- A versioned Desktop launcher passes its own tag as `ZERODECK_INSTALL_PINNED_TAG`. The installer
  refuses a signed channel that selects another tag before any archive download. A universal
  installer that omits the pin keeps the channel behaviour.
- A repeat install of the active version and build ID, with a healthy service, repairs only the
  link, PATH blocks and menu entries. `--force-reinstall` opts into the host transaction.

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
