# Development preview descriptors

A preview installs one exact, CI-tested pull-request build on a development Steam Deck without
publishing a Stable or Testing release. This document defines the descriptor, the signed index and
the online switch/leave lifecycle. Preview authorization is a separate signing domain; a preview
never authorizes or mutates a Stable/Testing channel.

> **Quick path:** install the official baseline and switch to an approved preview with
> `install.sh --pr <N>` (or `zerodeck switch pr <N>` once installed). Full previews require
> `--full`; `zerodeck switch back` (or `zerodeckctl preview leave --offline`) restores the retained
> anchor offline.

## Trust model

- Preview authorization is a **separate signing domain**. Its keyring
  (`/etc/zerodeck/preview-root.json`, shape `{"keys": ["<64-hex Ed25519 public key>"]}`) is installed
  by the host transaction when the manual archive carries one: release packaging writes it from
  `ZERODECK_PREVIEW_PUBLIC_KEY` or `deploy/update/preview-root.json` when configured; an empty key
  is treated as absent, while a malformed key fails closed. Local development can set
  `ZERODECK_PREVIEW_ROOT` to a copied keyring, and `ZERODECK_PREVIEW_INDEX_URL` /
  `ZERODECK_PREVIEW_TARGETS_URL` to local metadata. The Stable/Testing root is never used to sign or
  verify a preview.
- The descriptor names **bytes**, not a branch: PR number, head commit, tested merge commit, base
  commit, run id, run attempt, artifact id, build identity, digest, size and expiry. A new push
  changes the head and invalidates the candidate as "latest"; it does not rewrite the signed
  identity of an earlier run.
- `head_sha` and `tested_sha` are distinct because CI may test the merge result. A preview installs
  what CI tested, never an untested PR head.
- The publisher verifies the official repository, `ci.yml` workflow, pull-request event, current
  run attempt, artifact id/creation time, archive digest/size and the required jobs (`blood`,
  `infra`, `python`, `frontend`, `docker` and `lifecycle`) before signing. The CI run's `head_sha`
  must be the current PR head; `tested_sha` is derived from the artifact's `ci-<run>-<sha>` build
  id, never from comparing the PR head to the synthetic `refs/pull/<n>/merge` commit. A tested merge
  commit must have the approved head as a parent, and its other parent becomes the descriptor's
  base. A reused descriptor must match the requested PR, head, tested merge, base, run id, run
  attempt, artifact id, version, build id and scope. The uploaded archives are compared with the
  signed descriptor digests and sizes before any release mutation. It must not execute PR-controlled
  code with publishing credentials and must not trust artifact-supplied scripts. The preview signing
  key is written to the runner temp directory, its public half must equal `PREVIEW_PUBLIC_KEY`, and
  it is mounted read-only into the pinned Blood container; it is never placed in `dist/`, an artifact,
  the Docker image or a cache.
- The descriptor is verified before any field is interpreted. An expired descriptor cannot start a
  new activation. A preview cannot authorize a Stable/Testing channel document.

## Descriptor

Schema 1 is used for managed-only previews; schema 2 adds an `assets` table so Full previews bind
the managed archive, manual archive, installer, recovery binary and deterministic units digest:

```json
{
  "schema": 2,
  "pr": 123,
  "head_sha": "<40 hex>",
  "tested_sha": "<40 hex>",
  "base_sha": "<40 hex>",
  "run_id": 987654,
  "run_attempt": 1,
  "artifact_id": 15747054729,
  "scope": "full",
  "version": "0.1.7",
  "build_id": "ci-191-<40 hex>",
  "digest": "<managed 64 hex>",
  "size": 4770313,
  "assets": {
    "managed": {"name": "zerodeck-...managed.tar.gz", "digest": "<64 hex>", "size": 4770313},
    "manual": {"name": "zerodeck-....tar.gz", "digest": "<64 hex>", "size": 1234},
    "installer": {"name": "zerodeck-install-linux-x86_64", "digest": "<64 hex>", "size": 1234},
    "recover": {"name": "zerodeck-recover-linux-x86_64", "digest": "<64 hex>", "size": 1234},
    "units": "<64 hex>"
  },
  "expires": 1767225600
}
```

A managed descriptor carries only `digest` and `size` and no `assets` table. A Full descriptor
requires the full table. `scope` is `managed` (daemon, frontend and Python host only) or `full`
(manual and managed archives, controller, units and recovery). A managed preview cannot validate a
change to the controller, host transaction or systemd units; those require `full` and the native
host transaction. An optional `qualification` asset (`name`, `digest`, `size`) may also be present.

The detached signature is the hex-encoded Ed25519 signature over the exact descriptor bytes, next to
the descriptor as `<name>.sig`.

## Signed index and publication

The publisher writes `previews.json` plus `previews.json.sig` on the `channels` branch. The index
carries a monotonic `sequence`, an expiry, explicit `pr/digest` revocations and one entry per
published PR build with the immutable release tag and id, scope, tested commit, digest/size and
asset, descriptor and signature names. Expired entries remain in the signed history but selection ignores them;
revoked entries remain publishable so a revocation never requires rewriting history, and selection
rejects them. The client merges index revocations into its local authoritative set and persists the
highest verified sequence in `state/trust.json` even if activation later fails, so a replay cannot
select an older preview and a freshly signed index cannot un-revoke a build this host already
revoked.

A maintainer publishes a Managed or Full preview from an approved same-repository PR with:

```bash
just preview 123          # managed
just preview 123 --full   # full host transaction, not a sandbox
```

`.github/workflows/preview.yml` is the only publisher. It runs only from protected `main`, never
checks out or executes PR code, requires an approved PR (or `preview-approved` label), validates the
exact successful `ci.yml` pull-request run/attempt and retained `ci-package` artifact, builds and
signs the descriptor, creates one immutable prerelease tagged
`preview-pr-<pr>-run-<id>-attempt-<attempt>`, uploads the exact assets and updates the signed index **last**.
If the index update fails, the release exists but is not selectable. Re-running the same build is
idempotent: it reuses the existing signed descriptor, matching assets and the same index entry; a
digest mismatch fails rather than overwriting an immutable release. A failed index fetch is
distinguished from an absent index: only an explicit HTTP 404 starts a new index, so an operational
failure cannot erase the signed history or revocations. Preview and Channels runs share one
concurrency group because both write the unprotected `channels` branch, and Channels signing runs
only from protected `main`.

## Switching and leaving

```bash
zerodeck switch pr 123           # verify index, descriptor, assets and install
zerodeck switch pr 123 --full    # require the full host-preview transaction
zerodeck switch back             # leave the preview and restore the anchor offline
```

`switch pr` verifies the index with the preview keyring and the monotonic
`TrustState.preview_sequence`, selects the newest non-revoked entry, downloads and verifies the
descriptor, signature, managed archive and (for Full) manual/installer/recover assets, then
installs. Managed uses the managed preview path; Full uses the native host transaction, records
`anchor`, `anchor_host` and the retained anchor-host backup, and installs the controller, units and
recover binary from the preview manual archive. Full preview is not a sandbox and is only reached
with the explicit `--full` opt-in.

A preview may be numerically older than the installed Stable; the signed descriptor is the
authorization, and the normal downgrade checks do not apply to it. The signed channel selection is
never rewritten by entering a preview. Replacing an active preview with another PR preserves the
original anchor and records the replaced preview as `previous_preview`; both stay out of garbage
collection. While a preview is active, ordinary `update`, `upgrade`, channel `switch` and `rollback`
refuse with a preview-active error, and `update --check-only` reports the active preview without
fetching metadata or moving a sequence floor.

`zerodeck switch back` (also available as `zerodeckctl preview leave --offline`) leaves an active
preview and restores the anchor generation, selection and, for Full, host files offline from the
retained backup under one lock with a daemon reload and readiness check. With no active preview,
`switch back` falls back to the ordinary rollback. The direct controller alias
`zerodeckctl preview --pr <N> [--full]` enters the same online flow.

The current client implements only this online signed-index path. There is no offline bundle
import, standalone preview staging/show/list command, channel-leave transition or `--replace` flag;
switching directly between preview builds uses `zerodeck switch pr <N>` again. A failed preview
trial is rolled back by the existing activation quarantine/recovery path; the session record is only
written when the candidate confirms. Descriptors expire, and an expired session cannot start a new
activation.
