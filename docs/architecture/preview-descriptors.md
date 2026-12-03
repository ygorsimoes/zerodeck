# Development preview descriptors

A preview lets a maintainer install one exact, CI-tested pull-request build on a development
Steam Deck without publishing a Stable or Testing release. This document defines the descriptor and
its trust boundary. Preview activation (sessions, return to Stable and recovery) is a separate
change; only read-only verification ships today.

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
controller and units). A managed preview cannot validate a change to the controller, bootstrap or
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
zerodeckctl preview stage \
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
controller upgrade and recovery path. Preview activation, sessions and return to Stable are not
implemented in this build; they are the next step.
