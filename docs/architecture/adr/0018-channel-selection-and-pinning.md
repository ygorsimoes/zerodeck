# 0018 — Channel selection, pinning and offline rollback

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

Stable and Testing were the only channels, and the timer always checked Stable. An operator could
not express “follow Beta” or “stay on this exact release” without editing files.

## Decision

- `UpdateState` v2 records `Selection::{Unknown, Follow(Channel), Pinned(ReleaseIdentity)}` inside
  `ConfirmedGeneration`. Stable and Beta are continuous channels; `testing` remains a compatibility
  document for older controllers.
- `zerodeck switch stable|beta` persists the selection before staging; the timer and `update` with no
  explicit `--channel` follow it. `switch back` uses the retained rollback generation and its
  recorded selection.
- `switch vX.Y.Z` verifies `channels/releases/<tag>/install-release.json`, installs that exact
  release through the host transaction and pins it. A later channel upgrade does not move a pinned
  selection.
- Beta never silently returns Stable. Leaving Beta is explicit.
- Old controllers refuse schema 2 rather than silently reading a newer document.

## Consequences

- A timer no longer surprises a Beta or pinned installation by checking Stable.
- The selection is auditable in `status --json` and survives a reboot.
- Pinning is limited to the installed exact identity; installing an arbitrary older tag remains an
  explicit package operation because the signed channel does not authorize it.

## Status

Accepted.
