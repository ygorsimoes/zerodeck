# Development preview descriptors

A preview lets a maintainer install one exact, CI-tested pull-request build on a development
Steam Deck without publishing a Stable or Testing release. This document defines the descriptor, the
importable bundle and the session lifecycle. Preview authorization is a separate signing domain; a
preview never authorizes or mutates a Stable/Testing channel.

## Trust model

- Preview authorization is a **separate signing domain**. Its keyring
  (`/etc/zerodeck/preview-root.json`, shape `{"keys": ["<32-byte hex>"]}`) is installed only when an
  operator explicitly opts in. The Stable/Testing root is never used to sign or verify a preview.
- The descriptor names **bytes**, not a branch: PR number, head commit, tested merge commit, base
  commit, run id, run attempt, artifact id, build identity, digest, size and expiry. A new push
  changes the head and invalidates the candidate as "latest"; it does not rewrite the signed
  identity of an earlier run.
- `head_sha` and `tested_sha` are distinct because CI may test the merge result. A preview installs
  what CI tested, never an untested PR head.
- The publisher verifies the official repository, workflow, event, run attempt, artifact id,
  archive digest/size and the required jobs before signing. It must not execute PR-controlled code
  with publishing credentials and must not trust artifact-supplied scripts.
- The descriptor is verified before any field is interpreted. An expired descriptor cannot start a
  new activation. A preview cannot authorize a Stable/Testing channel document.

## Descriptor

```json
{
  "schema": 1,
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
  "digest": "<64 hex>",
  "size": 4770313,
  "expires": 1767225600
}
```

`scope` is `managed` (daemon, frontend and Python host only) or `full` (manual and managed archives,
controller and units). A managed preview cannot validate a change to the controller, host transaction or
systemd units; those require `full` scope and a trusted controller upgrade/rollback path.

The detached signature is the hex-encoded ed25519 signature over the exact descriptor bytes, next to
the descriptor as `<name>.sig`.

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

Only `managed` scope is accepted today. `full` scope fails closed because it needs the trusted
controller upgrade and recovery path.

## Importing an approved bundle

The approval workflow publishes one directory with the signed descriptor, its signature, exactly one
`payload/<managed>.tar.gz` and `qualification.json`. Import verifies all four before copying them
under `<root>/previews/<pr>/<digest>/` (`0700`); it never stages or activates and is idempotent for
the same digest. The qualification evidence must name the signed identity exactly: `run_id`,
`run_attempt`, `tested_sha`, `artifact_id`, `digest`, `size` and the completed `jobs`. Evidence that
does not match those bytes is rejected before anything is copied, and the copied bundle is verified
again in its final layout.

```bash
sudo zerodeckctl preview import --bundle ./approved-preview --check
sudo zerodeckctl preview import --bundle ./approved-preview --yes
sudo zerodeckctl preview list --pr 123
```

After import, an install resolves the immutable record by identity rather than a mutable path:

```bash
sudo zerodeckctl preview install --pr 123 --run 987654 --attempt 1 --sha <tested-sha> --check
```

## Entering and leaving a preview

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
release for that channel and activates it through the normal apply path; the downgrade guard is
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
