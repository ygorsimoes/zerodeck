# Release pipeline hardening

Date: 2026-12-04

## Intent

ZeroDeck's release pipeline must be fast enough to run per pull request, honest about what it proves,
and structured so a draft can never become the public Stable artifact without the exact bytes passing
the VM gate. Today a qualification-only failure (`v0.1.7`, uninstall ownership) and two API failures
in the draft path (`v0.1.5` 403, `v0.1.6` 404) each stranded a draft while Release Please advanced the
manifest. The pipeline also published `latest` and `0.1` container tags for a candidate that never
qualified.

## Goals

- A failed or cancelled qualification leaves no new public bytes: no Stable GitHub release, no Stable
  channel, no `latest`/minor container tags.
- A PR that changes the updater, installer, systemd units or packaging exercises the same
  install/update/rollback/uninstall contracts that gate a release.
- Prereleases (Beta) and Stable are explicit, published from one code path, and distinguishable by
  channel and by GitHub release type.
- Resume/retry of a release continues from verified bytes instead of rebuilding an unverifiable
  artifact.
- Release Please produces a mergeable release PR (versions and both lockfiles) with attributable,
  least-privilege automation.

## Non-goals

- Replacing the VM harness, the signed channel format, or the immutable-release policy.
- Shipping the same binary bytes as both prerelease and Stable. ZeroDeck embeds version and build ID,
  so `1.2.3-beta.1` and `1.2.3` are different builds; reuse is guaranteed *within* a version, from
  qualification through publication.
- Automatically publishing Stable from every merge. Stable stays gated by the release PR merge.

## Constraints

- `zerodeckd`, `zerodeckctl` and the installer embed `version` + `build_id`; `build_id` must be unique
  per build (`ZERODECK_REQUIRE_BUILD_ID=1` in release builds).
- Versions live in `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`, `hosts/python/pyproject.toml`,
  `frontend/package.json` and the `Dockerfile`. Python normalizes `0.1.8-beta.1` to `0.1.8b1`.
- Immutable releases are enabled; every publication path starts from a draft and is verified by
  release ID, never by tag.
- Required checks are `rust`, `deny`, `python`, `frontend`, `docker`; job ids must stay stable.
- CI must call `just` recipes; infra changes run `just ci`.
- The private channel key exists only in the `release-signing` environment.

## Approaches considered

1. **Prerelease branch with its own Release Please configuration.** Best when a release line must be
   stabilized while `main` moves on. Cost: a second long-lived branch, back-merges, duplicated
   configuration and two bots racing on versions.
2. **One `main`, on-demand prerelease, Stable via Release Please (chosen).** Release Please keeps
   owning the Stable version/CHANGELOG PR; a `workflow_dispatch` builds an explicit
   `vX.Y.Z-beta.N` from a green commit on `main`, publishes it as a GitHub prerelease and promotes it
   only to `testing`/`beta`. Pick the approach per release; no branch to keep in sync.
3. **Publish everything automatically from `main` and let consumers choose channels.** Cheapest to
   operate, but it makes every merge a public download and removes the "reviewed release" step.

Approach 2 preserves the current Signed-channel model (`--channel stable|testing`), needs no new
branch policy, and keeps a reviewed Stable.

## Pipeline shape

```text
PR:  ci.yml
     rust | deny | python | frontend ──> docker (+ browser smoke)
                              └────────> vm (pr profile: install/update/rollback/uninstall)

main push: release-please (version PR) ──> publish (draft build + attest)

tag/draft: qualify (full VM on the draft's exact bytes) ──> publish stable release
                                                          └─> channels (stable + testing)

dispatch: beta (explicit vX.Y.Z-beta.N) ──> build+attest ──> qualify (pr profile)
                                          └─> prerelease ──> channels (testing only)
```

Invariants:

- The build job produces **one** artifact set keyed by `(tag, commit, build_id)` and records the OCI
  digest and archive SHA-256 digests. Qualification and publication consume those records.
- Only the publication job holds `contents: write` on the draft. The build/qualify jobs read.
- Stable publication requires a qualification attestation bound to the archive digest and source
  commit. Container aliases (`latest`, `<major>.<minor>`, `beta`) are created **by digest** after the
  gate, never pushed by the build.
- A failed run resumes at the first incomplete stage; a superseded draft is recorded as superseded,
  not silently reused.

## Stages

1. **VM gate fidelity (this change).** The harness logs in as the desktop user, exercises the recorded
   user integration and uninstall ownership, and runs the uninstall contract in the PR profile.
2. **Publication ordering.** Build pushes only the immutable version tag; the publish job re-verifies
   the archive and image, publishes the GitHub release, then adds `latest`/minor tags by digest.
   Beta never moves Stable aliases.
3. **Path optimization.** Measure queue/build/boot/SSH/scenario time separately; cache the pinned
   cloud image by digest (re-verified each run) and keep a per-run overlay; replace fixed sleeps with
   control files; start the runtime image build in parallel with frontend output; consider a
   qualified-baseline fixture instead of rebuilding `v0.0.0` per PR.
4. **Release Please operation.** GitHub App token (short-lived) for the release PR so CI runs without
   manual approval; least-privilege per job; lockfile synchronization validated on the final PR head;
   evaluate the Rust strategy/`cargo-workspace` in a sandbox against this shared-version workspace
   before replacing the current `simple` strategy; one outstanding Stable candidate at a time.
5. **Prerelease flow.** `workflow_dispatch` with an explicit version and source commit; publish as a
   GitHub prerelease with `make_latest=false`; update `testing` (and a `beta` OCI alias) only; keep
   `stable`, `latest` and Stable minors untouched.
6. **Observability.** Emit a per-stage timing summary and keep console/journal evidence on failure;
   document retry and supersede procedures in `deploy/update/RELEASE.md`.

## What this change does not decide

- Whether Beta should also be built automatically on a schedule; start on demand.
- Whether the Rust release strategy replaces the current extra-file synchronization; that needs the
  sandbox rehearsal first.
