# 0013 — Qualify the draft, then publish and verify promotion

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

Release v0.1.4 showed the release page before Stable qualification finished. A versioned Desktop
launcher then selected the mutable Stable pointer and installed v0.1.3. Qualifying a published
release is circular: the candidate must be immutable before it is tested, but the test result must
gate publication. The launcher also had no release-specific authorization, so it stopped working as
soon as Stable advanced to another tag.

## Decision

- The release workflow builds once, uploads and verifies the assets on the unpublished draft, and
  attests the exact bytes. It does not publish.
- A reusable `Qualify Stable` workflow accepts a draft **release ID** and the exact source SHA. It
  downloads draft assets by asset ID (never by tag), verifies the historical release provenance
  attestation, runs the same Docker lifecycle scenarios, and attests the
  `release-qualification/v2` predicate on the candidate digest. Historical baselines come from
  published immutable releases with v2 evidence or an explicit allowlist entry.
- Only after qualification succeeds does the publication job re-download the draft bytes, re-verify
  them against the attested candidate, and publish the immutable release. A failed, cancelled or missing
  required gate leaves the candidate as a draft. A `--from-draft` reconciliation re-downloads every
  release asset before validating the local set, so leftover files cannot become publication input;
  `candidate.json` records every asset except itself, so its integrity comes from the build
  attestation rather than a circular self-reference. The publisher compares every authenticated
  manifest record (SHA-256 and size) with the local file and requires `SHA256SUMS.txt` to list
  exactly the checksummed release assets. Qualification verification passes the expected source
  digest and compares the predicate's source SHA/ref, release id and asset digests with the release
  assets.
- Release planning and publish reconciliation consider only immutable `v<SemVer>` releases; preview
  tags and mutable releases are ignored, and selection errors are propagated instead of falling back
  to another release.
- A `Channels` workflow performs signing and promotion after publication from protected `main`. The
  release workflow passes the expected Stable tag and fails unless the signed `stable.json` selects
  it, so a green release run means promotion was verified, not merely dispatched.
- `zerodeck-release update-channels` writes a signed `releases/<tag>/install-release.json` beside the channel
  documents. It binds tag, version, build ID, source SHA, expiry and the exact manual, managed,
  installer, launcher and helper digests. The versioned launcher fetches and verifies it and installs
  those bytes even after Stable advances; a universal installer without a descriptor keeps the
  channel behaviour. The client also requires the descriptor tag to match the requested tag, so a
  valid descriptor for another release cannot be replayed into the requested release path.
- Descriptors expire. A fresh authorization for the same immutable digest can be written to the
  channels branch without changing the published release bytes. Renewal first verifies the previous
  detached signature with `deploy/update/trusted-root.json` and checks the document identity, expiry
  agreement and `sequence` against the immutable release; unauthenticated metadata is never re-signed.
  Metadata writes are atomic and replace symlinks rather than following them. Normal downgrade checks
  still apply to the installed version.

## Consequences

- A failed lifecycle qualification cannot expose a Stable candidate publicly.
- Testing and prereleases are promoted by the same verified channels job; Stable only advances to
  the qualified tag.
- A versioned launcher remains usable for its own release, within the descriptor expiry, and never
  follows a moving channel pointer.
- Signing moves before publication only for the descriptor, which lives on the channels branch; the
  release assets themselves remain built once and never rebuilt after qualification.
- Reusable-workflow attestation identity must be verified on the first real release; signing fails
  closed if the signer does not match.
