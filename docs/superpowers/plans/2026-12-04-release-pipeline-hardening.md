# Release pipeline hardening — implementation plan

Design: `docs/superpowers/specs/2026-12-04-release-pipeline-hardening-design.md`.
Work happens on a task branch from `origin/main`, never directly on `main`.

## Stage 1 — VM gate fidelity (this branch: `fix/vm-gate-desktop-user`)

- [x] `vm-ci.sh` provisions `deck` from cloud-init (SSH key, passwordless sudo) and logs in as it
      instead of `arch`.
- [x] `vm.sh` gains `desktop_script`/`desktop_cmd`; a root local run delegates with `runuser`.
- [x] Preflight installs the `deck` sudoers drop-in and requires `runuser` for root delegation.
- [x] `uninstall` runs through `sudo` as the desktop user with a recorded Desktop entry, and asserts
      the record and managed paths are gone while `~/homebrew` data survives.
- [x] `uninstall` joins the `pr` profile (no reboot); the reboot proof stays in `full`.
- [x] `published-installer` runs `install.sh` as the desktop user, drops
      `ZERODECK_INSTALL_ALLOW_ROOT=1`, and asserts the integration record and command link exist.

Verification:

```bash
just check-release
just test-updater-vm-selftest
just lint-infra
```

Then push and watch the PR `vm` job: it must reach the new `uninstall` scenario and pass. Only a
qualification run exercises the reboot proof and the published installer.

Rollout: reproduce on the failing draft with `just qualify-stable <repo> v0.1.7 <dir>` once a green
build exists; record `v0.1.5`/`v0.1.6` as superseded and carry their notes into the next Stable.

## Stage 2 — publication ordering

- [ ] Build job tags the image with the version only; no `latest`, no `major.minor`.
- [ ] Pass `image_digest` and archive digests to the publish job as job outputs.
- [ ] Publish job verifies the archive image reference against the recorded digest, then publishes
      the GitHub release, then retags `latest` and `<major>.<minor>` with `docker buildx imagetools
      create` by digest.
- [ ] Beta path retags only `beta`; it must never touch `latest` or Stable minors.
- [ ] Test: cancel qualification after build; assert no public alias moved.

## Stage 3 — path optimization

- [ ] Emit per-stage timings (download, boot, SSH, each scenario) into the job summary.
- [ ] Upload console/journal/`systemd-analyze` on failure, not only on scenario failure.
- [ ] Replace the `ExecStartPre=/bin/sleep 30` delay with a harness-controlled gate file.
- [ ] Cache the pinned Arch image by SHA-256 (re-verify every run) and always boot a fresh overlay.
- [ ] Investigate the ~60 s unhealthy-candidate timeout; replace with a deterministic failure only if
      it still exercises the same rollback contract.
- [ ] Replace the per-PR `v0.0.0` rebuild with a qualified baseline pinned by tag+digest, if the
      harness proves compatible.
- [ ] Re-measure p50/p95 for the short and full profiles; targets: ≤3 min and ≤5 min of VM time.

## Stage 4 — Release Please operation

- [ ] GitHub App token for the release PR (CI on the bot PR without manual approval); keep
      `contents`/`pull-requests` scoped per job.
- [ ] Validate version markers on the final PR head, including `Cargo.lock` and `fuzz/Cargo.lock`.
- [ ] Rehearse the `rust` strategy + `cargo-workspace` plugin in a scratch repository with this
      layout; adopt only if the shared workspace version and both lockfiles agree.
- [ ] Block a new Stable candidate while one is unresolved; document retry/supersede in
      `deploy/update/RELEASE.md`.

## Stage 5 — prerelease flow

- [ ] `workflow_dispatch` inputs: version (`X.Y.Z-beta.N`), source commit, channel.
- [ ] Reuse the Stable build/qualify jobs; publish as GitHub prerelease with `make_latest=false`.
- [ ] Update only `testing` (and `beta` alias); assert `stable.json`, `latest` and Stable minors are
      unchanged after the run.
- [ ] Document opt-in: `install.sh --channel testing`; panel/CLI selection already supports Testing.

## Stage 6 — operations

- [ ] Per-stage timing summary in the job summary plus failure evidence artifacts.
- [ ] `deploy/update/RELEASE.md`: how to retry, supersede, and verify a candidate; what each channel
      means; how long drafts may stay open.
