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

Shipped in #68 for Stable; the Beta alias and prerelease publication shipped with the Stage 5 change.

- [x] Build job pushes by digest only; no mutable tag is written before qualification.
- [x] Pass `image_digest`, `image_version` and archive digests to the publish job as job outputs.
- [x] Publish job verifies the archive digests, publishes the GitHub release, then retags `latest`
      and `<major>.<minor>` by digest with `docker buildx imagetools create`.
- [x] Beta path retags only the version tag and `beta`; it never touches `latest` or Stable minors.
- [ ] Test: cancel qualification after build; assert no public alias moved.

## Stage 3 — path optimization

Partial: #68 added the `pr`/`recovery`/`full` split (ADR 0015) and caches the `v0.0.0` baseline.
The remaining items are open; measure again before choosing an optimization.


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

Partial: #69 added the unpublished-draft guard, #70 keeps `bootstrap-sha` current and refreshes the
release PR after publication, and lockfile synchronization already validates the final branch head.
Still open: the GitHub App token and the Rust-strategy rehearsal.


- [ ] GitHub App token for the release PR (CI on the bot PR without manual approval); keep
      `contents`/`pull-requests` scoped per job.
- [ ] Validate version markers on the final PR head, including `Cargo.lock` and `fuzz/Cargo.lock`.
- [ ] Rehearse the `rust` strategy + `cargo-workspace` plugin in a scratch repository with this
      layout; adopt only if the shared workspace version and both lockfiles agree.
- [ ] Block a new Stable candidate while one is unresolved; document retry/supersede in
      `deploy/update/RELEASE.md`.

## Stage 5 — prerelease flow

Shipped in the beta workflow; verified locally by `just check-release` and `just lint-infra`.

- [x] `beta.yml`: `workflow_dispatch` with version (`X.Y.Z-beta.N`) and an optional source commit on
      `main`; it refuses an older base than the latest Stable, a published tag, or an unreviewed branch.
- [x] The Beta commit writes the prerelease version into every release marker (Cargo workspace and
      dependencies, both lockfiles, frontend, PEP 440 Python, Dockerfile) and tags it, so the daemon,
      the archive identity and the tag agree; the Stable manifest is untouched.
- [x] `beta.yml` creates the tag and a draft, then dispatches the existing release workflow at that
      tag, so build/attestation/qualification/publication are the same code with an honest
      provenance source.
- [x] Qualification runs for prereleases with the `pr` profile and `source_ref=refs/tags/<tag>`;
      publication requires that gate and uses `publish-release.sh --prerelease`.
- [x] Only `testing` and the `beta` OCI alias move; `promote-image-aliases.sh` never sets `latest`
      or Stable minors for a prerelease, and `qualify-stable.sh` accepts a tag ref.
- [x] Documented in `deploy/update/RELEASE.md`; opt-in remains `install.sh --channel testing`.
- [ ] One end-to-end beta run on GitHub Actions to confirm the dispatch-at-tag wiring.

## Stage 6 — operations

- [x] `deploy/update/RELEASE.md`: retry, supersede, verify a candidate, what each channel means, and
      the Beta cut/retry/abandon procedure.
- [ ] Per-stage timing summary in the job summary plus failure evidence artifacts.
