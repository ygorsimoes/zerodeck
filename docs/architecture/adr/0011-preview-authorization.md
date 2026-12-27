# 0011 — Preview authorization and offline return

## Context

A maintainer needs to install one exact CI-tested pull-request build on a development Deck without
publishing it as Stable or Testing. The CI artifact is not a trust anchor by itself, and the Deck
must remain able to return to a known-good release offline.

## Decision

- Preview authorization is a separate signing domain with a dedicated keyring
  (`/etc/zerodeck/preview-root.json`). A preview key cannot sign a Stable/Testing channel document,
  and channel roots never verify a preview.
- A trusted, reviewed publisher verifies the same-repository PR, official `ci.yml` pull-request
  event, current head, tested merge with the approved head parent, run/attempt, artifact creation and
  id, archive size/digest and required jobs, then signs a short-lived descriptor. The descriptor names
  bytes, not a branch; every uploaded archive is bound to the descriptor digest and size.
- The online publisher (ADR 0019) creates one immutable prerelease and updates the signed monotonic
  index last. The client verifies the signed index, descriptor and assets before any mutation; the
  current client has no offline bundle import command.
- `zerodeck switch pr <N> [--full]` resolves the selected signed index entry and activates through
  the normal apply, readiness, quarantine and boot-recovery path.
- A preview may be numerically older than the installed Stable. It keeps the original pre-preview
  anchor and the previous preview generation out of GC. Switching to another PR replaces an active
  preview while preserving the original anchor; entering, replacing and leaving never rewrite the
  signed channel selection.
- While a preview is active, `update`, `upgrade`, channel `switch` and `rollback` refuse.
  `update --check-only` reports the persisted channel candidate without fetching metadata or moving
  a sequence floor.
- Leaving offline (`zerodeck switch back` / `zerodeckctl preview leave --offline`) restores the
  anchor without network access; the signed channel selection is unchanged.
- Managed previews replace the daemon, frontend and Python host only. Full previews replace the
  controller, units and recovery path through the native host transaction and are not a sandbox.
  The session records the anchor host/generation/selection and a retained host backup; Full is never
  selected implicitly.

## Consequences

- A maintainer can install exact CI bytes after review without a public release or a PAT on the
  Deck.
- The preview cannot be confused with a channel release, and the return path survives network
  loss.
- A stale or revoked descriptor cannot start a new activation; an already-running preview keeps
  working until the operator leaves it.
- Full-install previews use the native host transaction; the hosted publisher is the manual
  `preview.yml` workflow and never runs PR code with release secrets.

## Status

Accepted.
