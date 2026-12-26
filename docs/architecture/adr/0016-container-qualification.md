# 0016 — Release qualification runs the Docker lifecycle suite

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The previous gate booted a generic Linux/systemd VM under QEMU, installed the package with the retired `bootstrap.sh`, and produced `stable-vm/v1` attestations. It required KVM, a pinned cloud image,
SSH credentials, and root-only recovery scenarios. That infrastructure duplicated the controller
lifecycle in a second environment, made pull-request feedback depend on runner privileges, and
kept a VM code path alive long after the controller and recovery logic moved to Rust.

## Decision

- Qualify a release with the Docker lifecycle suite. The test runs the real packaged archives and
  the real controller inside the pinned `dev` image. `systemctl`, readiness, and process faults are
  explicit seams in Rust, not a simulated operating system.
- Evidence is `release-qualification/v2`: an in-toto predicate bound to the tag, source SHA/ref,
  release id, workflow run/attempt, platform, profile, scenario list, and the digests of every
  shipped asset (`manual`, `managed`, `installer`, `launcher`, `install.sh`, `host`, `units`,
  `recover`).
- The qualification workflow checks out protected `main` for its harness and must run at the
  release tag (`--ref <tag>`), so the attestation source ref is `refs/tags/<tag>`; a caller-supplied
  source ref that disagrees is rejected. Candidate archives are downloaded by release id and never
  executed; the candidate's own test code never runs.
- Published releases built before this schema are accepted only through an explicit
  `tag + source + manual digest + managed digest + profile` allowlist in
  `deploy/update/qualification-allowlist.json`. There is no fallback to the retired VM evidence.
  The current `v0.1.8` entry is a reviewed historical bridge backed by its verified `stable-vm/v1`
  attestation and exact archive digests.
- The Stable profile runs the full lifecycle, recovery, host-transaction, channel-switch, and
  preview scenarios. The `pr` profile runs the same install/confirm/recover core without the
  long-running fault matrix.

## Consequences

- CI no longer installs QEMU, provisions a cloud image, or needs `/dev/kvm`.
- Qualification and ordinary development use one environment, so a passing lifecycle test is the
  same code path maintainers run locally.
- A Docker daemon is required. The suite never enables Docker-in-Docker; the dev container runs
  the test process directly.
- The historical allowlist is intentionally small and explicit. It exists to avoid rebuilding
  already-published immutable releases, not as a general bypass.

## Status

Accepted. Supersedes ADR 0005, ADR 0014, and ADR 0015.
