# 0019 — Manual preview publication and signed index

## Context

Preview support existed in the client, but publication was ad hoc. A preview must never execute PR
code with release secrets, and clients need a monotonic, expiring, revocable index.

## Decision

- Previews are published manually by a maintainer (`just preview <N>` / `--full`), never
  automatically from a pull request.
- The publisher uses a dedicated preview key and root, separate from the release-signing key.
- Each build gets one immutable release. The publisher writes a signed index with a monotonic
  `sequence`, expiry and explicit revocations.
- Managed previews replace the daemon, frontend and Python host only. Full previews replace the
  controller, units and host transaction and are not a sandbox; this is documented to the operator.
- `.github/workflows/preview.yml` is the only publisher. It validates an approved same-repository
  PR, the exact successful CI run/attempt/tested merge and the retained 14-day artifact, creates an
  immutable prerelease, and updates the signed index last. It never executes PR code with secrets.
- `zerodeck switch pr <N>` verifies the index, preview keyring and monotonic `preview_sequence`,
  selects the entry, verifies every asset, and installs. Managed uses the managed preview path; Full
  uses the native host transaction and records `anchor_host`. `switch back` restores the anchor
  host/generation/selection offline.
- A branch can be installed on a physical Deck before merge through the dev key/root and the Full
  preview/host transaction. Official protections stay enabled.

## Consequences

- A fork or unapproved build cannot be published with release credentials.
- Replaying an older index is rejected by the monotonic sequence; a revoked preview is rejected even
  if its descriptor has not expired.
- Full preview is explicitly a trusted-code path, not a security boundary.

## Status

Accepted.
