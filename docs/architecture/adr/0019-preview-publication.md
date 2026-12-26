# 0019 — Manual preview publication and signed index

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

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
  The run must be the official `ci.yml` pull-request run and its `head_sha` must be the current PR
  head; the selected artifact must be created after the current attempt started. `tested_sha` comes
  from the artifact's `ci-<run>-<sha>` build id, never from a comparison with the synthetic
  `refs/pull/<n>/merge` ref. A merge commit must have the approved head as a parent, and the other
  parent becomes the descriptor's base. The `lifecycle` job is required alongside the core CI jobs.
  A reused descriptor must match the requested PR, head, tested merge, base, run id, run attempt,
  artifact id, version, build id and scope. The preview key is written to the runner temp directory,
  its public half must equal `PREVIEW_PUBLIC_KEY`, and it is mounted read-only into the
  pinned dev container; it never enters the workspace or `dist/`. Preview and Channels runs share
  one concurrency group because both write the unprotected `channels` branch, and Channels signing
  runs only from protected `main`.
- Before merging, the publisher verifies the existing signed index and descriptor with the preview
  key, preserves revocations, derives the next sequence from the verified document, and re-hashes
  every downloaded asset. Every uploaded archive is also compared with the signed descriptor digest
  and size before any release mutation. A missing or invalid old signature is a hard failure, never
  an unsigned reset. Only an explicit HTTP 404 starts an empty index; any other fetch failure aborts.
  Re-running the same build reuses the existing signed descriptor and index entry instead of
  regenerating a different expiry.
- Expired entries remain in the signed history but are ignored by selection; revoked entries remain
  publishable and are rejected by selection. The local `state/trust.json` revocation set is
  authoritative, so a freshly signed index cannot un-revoke a build this host already revoked.
- `zerodeck switch pr <N> [--full]` verifies the index, preview keyring and monotonic
  `preview_sequence`, selects the entry, verifies every asset, and installs. Managed uses the managed
  preview path; Full uses the native host transaction, records the session in the pending state and
  commits it with the host. `switch back`/`preview leave --offline` restore the anchor
  host/generation/selection under one lock with a daemon reload and readiness check.
- A branch can be installed on a physical Deck before merge through the dev key/root and the Full
  preview/host transaction. Official protections stay enabled.

## Consequences

- A fork or unapproved build cannot be published with release credentials.
- Replaying an older index is rejected by the monotonic sequence; a revoked preview is rejected even
  if its descriptor has not expired.
- Full preview is explicitly a trusted-code path, not a security boundary.

## Status

Accepted.
