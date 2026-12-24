# 0011 — Importable preview authorization

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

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
  index last. The approved offline bundle contains `descriptor.json`, `descriptor.json.sig`, exactly
  one `payload/*.tar.gz` and `qualification.json`. `zerodeck preview import` verifies the whole bundle
  before copying it under `<root>/previews/<pr>/<digest>/`; import never stages or activates.
- `zerodeck preview install --pr … --run … --attempt … --sha …` resolves the immutable record and
  activates through the normal apply, readiness, quarantine and boot-recovery path.
- A preview may be numerically older than the installed Stable. It keeps the original pre-preview
  anchor and the previous preview generation out of GC. Replacing an active preview requires
  `--replace`; entering, replacing and leaving never rewrite the signed channel selection.
- While a preview is active, `update` and `upgrade` refuse. `update --check-only` reports the
  persisted channel candidate without fetching metadata or moving a sequence floor.
- Leaving offline restores the anchor without network access; leaving to a channel selects a fresh
  signed release and relaxes the downgrade guard only for that explicit transition.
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
