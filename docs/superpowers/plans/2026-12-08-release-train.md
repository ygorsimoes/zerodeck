# Release Train Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Publish Beta and Stable from one `workflow_dispatch`, without a release PR, with `git-cliff` as the only version/changelog engine.

**Architecture:** `release.yml` plans/cuts/dispatches; the tag is the identity; `release-pipeline.yml` validates a draft candidate, builds/attests only when needed, qualifies, publishes, promotes channels/aliases, and a final job verifies postconditions.

**Tech Stack:** GitHub Actions, bash, Python stdlib, `git-cliff` 2.14.2, Docker Buildx, `gh`, `just`.

**Spec:** this plan and the conversation that approved it.

## Global Constraints

- No release PR, no push to `main`, no fake remote tags.
- One active candidate globally.
- Tag + GitHub Release are the source of truth; `main` is not synchronized.
- A candidate is never rebuilt on digest/provenance inconsistency.
- New attestations require signer, exact tag ref, digest, predicate type, tag/version, and qualification profile. Legacy tags `v0.1.1`–`v0.1.4` are the only exception.
- `GITHUB_TOKEN` for everything except `GET /repos/{owner}/{repo}/immutable-releases`, which uses `PAT_ADM_READ` (`Administration: read`).
- Only new dependency: `git-cliff`, pinned in the Dockerfile and workflows.
- `just check` and, for infra changes, `just ci`.

## Task 0: Prove the local git-cliff baseline

**Files:** Create `cliff.toml`, `deploy/update/tests/git_cliff_baseline.sh`.

- [ ] Test: temp clone with baseline `zerodeck-baseline/v0.1.7`, then `feat`, `fix`, `perf`, `revert`, `chore`, breaking; assert `--bumped-version` = `zerodeck-baseline/v0.1.8` and no remote refs.
- [ ] Test: `feat` pre-1.0 bumps patch, breaking pre-1.0 bumps minor, ignored types do not bump.
- [ ] Add the pinned `git-cliff` to the dev image with SHA-256 (amd64/arm64) and the test to `just check-release`.

## Task 1: Versioning and release notes

**Files:** `deploy/update/release.py`, `deploy/update/release-migration.json`, `deploy/update/release-notes/body.md.tera`, `deploy/update/bump-release-version.sh`, `deploy/update/tests/release-versions.py`, `deploy/update/tests/release_train.sh`.

- [ ] `release.py plan` emits `version_floor`, `version_base_sha`, `previous_stable_tag`, `previous_stable_source_sha`, `notes_base_sha`, `changelog_base_ref`, `source_sha`, `version`, `tag`, `reserved_beta`, `active_draft`.
- [ ] Migration fixture: v0.1.4 published, main declared 0.1.7, migration SHA 9e5c947, beta.1 tag reserved → stable 0.1.8; notes range since v0.1.4; changelog base 0.1.7; beta next = beta.2.
- [ ] `feat`/breaking/ignored policy pinned by fixtures using the exact `git-cliff`.
- [ ] Stable and prerelease marker bump; no manifest check.
- [ ] Notes body: sections, PR links/authors, contributors, compare link, assets placeholder, beta warning.

## Task 2: Release workflow and candidate

**Files:** `.github/workflows/release.yml`, `.github/workflows/release-pipeline.yml`, `deploy/update/release.py`, tests.

- [ ] `workflow_dispatch` inputs: `operation` (`release|prepare|publish`), `channel`, optional `version`/`sha`.
- [ ] Cut creates a detached commit, tag only (no branch/main), draft, and dispatches the pipeline at the tag with `return_run_details`.
- [ ] One global active candidate; same source/tag resumes, any other draft blocks; pending channel promotion blocks a new cut.
- [ ] `publish` operation finds the prepared candidate and dispatches without cutting.
- [ ] `queue: max` concurrency group `zerodeck-release-train`.

## Task 3: Build, provenance and qualification

**Files:** `deploy/update/provenance.sh`, `deploy/update/publish-release.sh`, `deploy/update/qualify-stable.sh`, `deploy/update/sign-channel.sh`, `.github/workflows/release-pipeline.yml`, tests.

- [ ] `candidate.json` fields exactly: schema, tag, version, channel, releaseId, sourceSha, releaseSha, buildId, imageDigest, qualificationProfile, assets. No mutable state; not in `SHA256SUMS.txt`.
- [ ] Candidate states: no build → build; valid manifest → reuse; missing qualification → qualify; digest/attestation divergence → fail; published → reconcile.
- [ ] `provenance.sh` verifies new signer `release-pipeline.yml` + `refs/tags/<tag>` + profile; legacy only for `v0.1.1`–`v0.1.4`.
- [ ] VM predicate records `qualificationProfile`; stable requires `full`, beta `pr`.
- [ ] Immutable policy check isolated with `PAT_ADM_READ`; publish fails without `IMMUTABLE_RELEASES_CONFIRMED=1`.

## Task 4: Publication, channels and recovery

**Files:** `deploy/update/publish-release.sh`, `.github/workflows/release-pipeline.yml`, `deploy/update/update-channels.sh`, `deploy/update/promote-image-aliases.sh`, tests.

- [ ] `Publish` verifies and publishes the draft bytes without a build; already-published releases only reconcile.
- [ ] Testing selection is monotonic SemVer (prerelease included); beta alias never moves backward; stable aliases only forward.
- [ ] Final `verify-final-state` job runs with `if: always()` and enforces the requested operation's postconditions.
- [ ] `Release` requires published/immutable/qualified/reconciled; `Prepare` requires a complete attested qualified draft; `Publish` requires publication and reconciliation.

## Task 5: Migration, removal and validation

**Files:** remove the previous release automation files/workflows/scripts/tests; update `justfile`, `AGENTS.md`, `CONTRIBUTING.md`, `RELEASE.md`, `docs/README.md`, compatibility matrix, tests README.

- [ ] Capture evidence for the previous release PR and the `v0.1.8-beta.1` draft; keep the tag as a reservation; remove draft/branches only with explicit authorization.
- [ ] Remove the previous release config/manifest/guard/bootstrap/beta workflow and recipes.
- [ ] Validate the train's provenance and channel selection.
- [ ] `just ci`; dry-run prepare/publish beta and stable; verify final state.
