# Development preview descriptors

A preview lets a maintainer install one exact, CI-tested pull-request build on a development
Steam Deck without publishing a Stable or Testing release. This document defines the descriptor,
signed index, importable bundle and session lifecycle. Preview authorization is a separate signing
domain; a preview never authorizes or mutates a Stable/Testing channel.

> **Quick path:** install the official baseline and switch to an approved preview with
> `install.sh --pr <N>` (or `zerodeck switch pr <N>` once installed). Full previews require
> `--full`; `zerodeck switch back` restores the retained anchor offline.

## Trust model

- Preview authorization is a **separate signing domain**. Its keyring
  (`/etc/zerodeck/preview-root.json`, shape `{"keys": ["<32-byte hex>"]}`) is installed by the host
  transaction when the manual archive carries one: release packaging writes it from
  `ZERODECK_PREVIEW_PUBLIC_KEY` or `deploy/update/preview-root.json` when configured; an empty key
  is treated as absent, while a malformed key fails closed. Local development can set
  `ZERODECK_PREVIEW_ROOT` to a copied keyring. The Stable/Testing root is never used to sign or
  verify a preview.
- The descriptor names **bytes**, not a branch: PR number, head commit, tested merge commit, base
  commit, run id, run attempt, artifact id, build identity, digest, size and expiry. A new push
  changes the head and invalidates the candidate as "latest"; it does not rewrite the signed
  identity of an earlier run.
- `head_sha` and `tested_sha` are distinct because CI may test the merge result. A preview installs
  what CI tested, never an untested PR head.
- The publisher verifies the official repository, `ci.yml` workflow, pull-request event, current
  run attempt, artifact id/creation time, archive digest/size and the required jobs (including
  `lifecycle`) before signing. The CI run's `head_sha` must be the current PR head; `tested_sha` is
  derived from the artifact's `ci-<run>-<sha>` build id, never from comparing the PR head to the
  synthetic `refs/pull/<n>/merge` commit. A tested merge commit must have the approved head as a
  parent, and its other parent becomes the descriptor's base. A reused descriptor must match the
  requested PR, head, tested merge, base, run id, run attempt, artifact id, version, build id and
  scope. The uploaded archives are compared with the signed descriptor digests and sizes before any
  release mutation. It must not execute PR-controlled code with publishing credentials and must not
  trust artifact-supplied scripts. The preview signing key is written to the runner temp directory,
  its public half must equal `PREVIEW_PUBLIC_KEY`, and it is mounted read-only into the pinned dev
  container; it is never placed in `dist/`, an artifact, the Docker image or a cache.
- The descriptor is verified before any field is interpreted. An expired descriptor cannot start a
  new activation. A preview cannot authorize a Stable/Testing channel document.

## Descriptor

Schema 1 remains accepted for managed-only descriptors. Schema 2 adds an `assets` table so Full
previews bind the managed archive, manual archive, installer, recovery binary and deterministic
units digest:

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
  "scope": "managed",
  "version": "0.1.4",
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
  "qualification": {
    "name": "qualification.json",
    "digest": "<64 hex>",
    "size": 1234
  },
  "expires": 1767225600
}
```

Schema 1 carries only `digest`/`size` and is managed-only. Schema 2 requires the full table for
`full` scope. `scope` is `managed` (daemon, frontend and Python host only) or `full` (manual and
managed archives, controller, units and recovery). A managed preview cannot validate a change to the
controller, host transaction or systemd units; those require `full` and the native host transaction.

The detached signature is the hex-encoded ed25519 signature over the exact descriptor bytes, next to
the descriptor as `<name>.sig`. `qualification` is optional for online previews and required for an
importable bundle: `preview import` re-hashes `qualification.json` and rejects it unless it matches
the signed size and digest. The evidence also carries `suite: "ci-v1"` and exactly the required
`rust` (the retained required check id for the Blood verification), `deny`, `python`, `frontend` and
`docker` jobs.

## Verifying a candidate

```bash
zerodeckctl preview show \
  --descriptor preview.json \
  --signature preview.json.sig \
  --archive zerodeck-v0.1.4-linux-x86_64.managed.tar.gz \
  --json
```

The command is read-only: it verifies the signature, the descriptor fields, the expiry and, when an
archive is supplied, its exact size and SHA-256. It never stages, extracts, elevates or activates
anything. Without a pinned preview keyring the command fails closed; enabling previews is an
explicit operator decision.

## Staging a verified candidate

```bash
sudo zerodeckctl preview stage \
  --descriptor preview.json \
  --signature preview.json.sig \
  --archive zerodeck-v0.1.4-linux-x86_64.managed.tar.gz \
  --check
```

`--check` verifies and prints the plan. Replacing `--check` with `--yes` extracts the archive into
`<root>/generations/<digest>` through the same entry limits, manifest identity check and atomic
promotion used by a downloaded release. It does **not** switch the active generation, start the
service, or change the Stable/Testing selection, and a later GC may remove an unactivated staging
tree.

Full scope is installed by `zerodeck switch pr <N>` through the native host transaction, not by
`preview stage`: it records `anchor`, `anchor_host` and a retained anchor-host backup so
`zerodeck switch back` can restore the exact prior host and generation offline. Full preview is not a
sandbox.

## Importing an approved bundle

An offline approval bundle is one directory with the signed descriptor, its signature, exactly one
`payload/<managed>.tar.gz` and `qualification.json`. The online publisher verifies every uploaded
archive against the signed descriptor digest and size, then uploads the descriptor and assets
directly to the immutable preview release; the bundle import path remains for air-gapped review.
Import verifies all four before copying them under `<root>/previews/<pr>/<digest>/` (`0700`); it
never stages or activates and is idempotent for the same digest. The qualification evidence must name
the signed identity exactly: `suite: "ci-v1"`, `run_id`, `run_attempt`, `tested_sha`, `artifact_id`,
`digest`, `size` and exactly the required jobs `rust` (retained check id for the Blood verification),
`deny`, `python`, `frontend` and `docker` (no
VM or arbitrary job names). Evidence that does not match those bytes is rejected before anything is
copied, and the copied bundle is verified again in its final layout.

```bash
sudo zerodeckctl preview import --bundle ./approved-preview --check
sudo zerodeckctl preview import --bundle ./approved-preview --yes
sudo zerodeckctl preview list --pr 123
```

After import, an install resolves the immutable record by identity rather than a mutable path:

```bash
sudo zerodeckctl preview install --pr 123 --run 987654 --attempt 1 --sha <tested-sha> --check
```

## Signed index and switching

The publisher writes `previews.json` plus `previews.json.sig` on the `channels` branch. The index
carries a monotonic `sequence`, expiry, explicit `pr/digest` revocations and one entry per PR/scope
with the immutable release tag, release id, tested commit, assets and descriptor names. Expired
entries remain in the signed history but selection ignores them; revoked entries remain publishable
so a revocation never requires rewriting history, and selection rejects them. The client merges
index revocations into its local authoritative set and persists the highest verified sequence in
`state/trust.json` even if activation later fails, so a replay cannot select an older preview and a
freshly signed index cannot un-revoke a build this host already revoked.

```bash
zerodeck switch pr 123           # verify index, descriptor, assets and install
zerodeck switch pr 123 --full    # require the full host-preview transaction
zerodeck switch back             # leave the preview and restore the anchor offline
```

`switch pr` downloads only the entry selected from the signed index, verifies every exact digest and
size, then installs. Managed uses the managed preview path; Full uses the host transaction and
records the preview session in the host pending state so the host and runtime commit together.
`switch back` restores the anchor generation/selection and, for Full, the retained controller,
units and recovery files under one lock with a daemon reload and readiness check. Replacing a preview keeps the original anchor. With no active preview,
`switch back` falls back to rollback.

## Entering and leaving a preview directly

```bash
sudo zerodeckctl preview install \
  --descriptor preview.json \
  --signature preview.json.sig \
  --archive zerodeck-v0.1.4-linux-x86_64.managed.tar.gz \
  --check
```

`preview install --check` verifies and prints the plan. With `--yes` it stages the exact archive,
records a durable `PreviewSession` (PR, tested commit, scope, build, digest, expiry and the
pre-preview **anchor**) and requests activation through the same apply unit, readiness check and
crash recovery as a channel upgrade. The anchor is kept out of garbage collection even after
several previews.

While a session is active, ordinary `update`, `upgrade` and `rollback` refuse with `PreviewActive`.
A preview may be numerically older than the installed Stable; the signed descriptor is the
authorization, and the normal downgrade checks do not apply to it. The signed channel selection is
never rewritten by entering a preview.

```bash
# Restore the retained pre-preview anchor without network access.
sudo zerodeckctl preview leave --offline --yes

# Or select the freshest signed Stable/Testing release, even if it is numerically older.
sudo zerodeckctl preview leave --channel stable --yes
```

Offline leave restores the anchor without network access. Channel leave verifies the freshest signed
release for that channel and activates it through the normal apply path; for Full it first restores
the anchor host, so the preview controller/units do not survive the leave. The downgrade guard is
relaxed only for this explicit leave transition, and normal `update` keeps enforcing downgrade and
version-reuse rules afterwards. Confirming either transition clears the session.

Switching directly between preview builds requires `preview install --replace`. The new session keeps
the original pre-preview anchor and records the replaced preview as `previous_preview`; both stay out
of GC. While a preview is active, channel `update`/`upgrade` refuse and `update --check-only` reports
without fetching metadata or moving a sequence floor.

The channel-leave path is implemented and exercised by the packaged lifecycle; the offline path and
session lifecycle are covered by the activation tests.

A failed preview trial is rolled back by the existing activation quarantine/recovery path; the
session record is only written when the candidate confirms. Descriptors expire, and an expired
session cannot start a new activation.
