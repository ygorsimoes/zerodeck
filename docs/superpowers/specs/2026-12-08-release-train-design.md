# Release train: tag-only dispatch releases

Date: 2026-12-08

**Status:** accepted

## Intent

Release Please owns a release PR that stays open and requires CI, review and a merge. In this
repository that PR became the release bottleneck: it failed CI, it stranded versions whose drafts
were abandoned, and the Beta cut depended on the PR branch. The release source of truth must be a
tag and a GitHub Release, cut and published from one action, with no release PR and no push to
`main`.

## Goals

- One `Release` dispatch cuts and publishes Beta or Stable; `prepare` separates qualification from
  publication and `publish` reuses the prepared bytes.
- `git-cliff` is the only version/changelog engine; one implementation for both channels.
- A tag is the identity; `main` is not synchronized and receives no release commit.
- A draft release is the candidate; `candidate.json` is its attested identity; no rebuild on a
  retry or on a digest/provenance disagreement.
- One active candidate globally; channels and aliases promote monotonically.
- New provenance requires the exact tag ref and the executed VM profile; legacy tags are an
  explicit, closed allowlist.
- The final pipeline job verifies the requested operation's real postconditions.

## Non-goals

- Replacing Docker Buildx, `cargo-chef`, `just`, the VM harness, the signed channel format or
  immutable releases.
- A persistent release state database, a release framework, a Rust release crate, long-lived
  release branches, GitFlow, external queues/locks or broad administrative tokens.
- Reusing Beta bytes as Stable. The daemon embeds the version, so Beta and Stable are distinct
  builds; only the candidate of a channel is reused within that channel.

## Approaches considered

1. **Keep Release Please and auto-merge an on-demand release PR.** It preserves the existing
   changelog/version logic, but Release Please only creates a release from a merged release PR.
   The Beta base still needs the PR branch, the repository must enable auto-merge, and the PR
   remains the failure domain. Rejected.
2. **Dispatch-only release train with `git-cliff` (chosen).** The cut is a generated commit
   reachable only from its tag; the draft targets the release commit. GitHub reports a draft's
   public URL as `untagged-*` until publication, but its `tag_name` remains the requested tag as
   long as every draft PATCH resends it: a body-only PATCH replaces it with the placeholder, and
   publishing that draft creates an immutable release under the wrong tag. `publish-release.sh`
   resends the tag with the body update. The pipeline validates the draft, builds/qualifies only
   when necessary and publishes immutable bytes. It is the only option that removes the PR and
   keeps a single version/changelog engine.
3. **Hybrid: Release Please for Stable, git-cliff for Beta.** Two version/changelog engines and
   two provenance policies. Rejected.

## Baseline decision

`main` is not touched, so its declared version can lag. The planner separates:

- `version_floor`: highest reserved or published version, including beta bases.
- `version_base_sha`: commit whose history determines the bump.
- `previous_stable_tag` / `previous_stable_source_sha`: last distributed Stable.
- `notes_base_sha`: last release distributed on the target channel.
- `changelog_base_ref`: the history base, including reserved versions.

The bump uses the reserved development line; the notes use the last bytes users received. The
migration state is `previous stable = 0.1.4`, `declared = 0.1.7`; the next Stable is `0.1.8` and
its notes include the unreleased 0.1.5–0.1.7 work. The one-time migration baseline lives in
`deploy/update/release-migration.json` (version 0.1.7 at the release commit). No remote baseline tag
is fabricated.

`git-cliff` receives a temporary local reference inside an isolated clone to prove the bump; the
reference is never pushed. `candidate.json` binds the tag, version, channel, release id, source and
release SHAs, build ID, OCI digest, required profile and asset table. It is attested and is not part
of `SHA256SUMS.txt` (the manifest hashes the checksum file; including it would be circular).

### GitHub draft API constraints

- A draft's public URL is `untagged-*` until publication. That is expected and is not an error.
- The API `tag_name` stays the requested tag only when every draft PATCH resends `tag_name`.
  Patching only the body replaces it with the placeholder, and publishing then creates an
  immutable release under `untagged-*`. `publish-release.sh` therefore sends `tag_name` with the
  body and re-asserts it before any asset mutation.
- The cut waits for the tag ref to be visible through the API before creating the draft, and
  refuses a draft whose `tag_name` is not the requested tag.

## Candidate lifecycle

Exactly one draft candidate is active globally. The planner refuses a new cut while another draft
exists (or while a published release still has a pending channel promotion). The pipeline's
validation distinguishes:

- no build yet → build;
- partial upload without a manifest → fail closed;
- valid manifest/assets → reuse;
- missing VM evidence → qualify;
- valid qualification → reuse;
- digest or provenance mismatch → fail, never silently rebuild;
- published release → reconcile channels/aliases only.

## Provenance and distribution

New build attestations must come from `.github/workflows/release-pipeline.yml` at
`refs/tags/<tag>`. New VM evidence must come from `qualify-stable.yml` at the same tag, with the
`stable-vm/v1` predicate and `qualificationProfile` matching the channel. `provenance.sh` owns the
policy. The only legacy exception is the closed list `v0.1.1`–`v0.1.4`, whose attestations came from
`release-please.yml` on `main` and lack a profile.

Publishing requires the isolated `GET /repos/{owner}/{repo}/immutable-releases` confirmation using
`PAT_ADM_READ` (`Administration: read` only); all other operations use `GITHUB_TOKEN`. Testing
selection sorts published releases by SemVer; the beta OCI alias only moves forward. Channels and
aliases are idempotent so a post-publication failure reconciles without a rebuild.

## Migration

The `v0.1.8-beta.1` draft is abandoned but its tag is kept as a reservation, so the first Beta of
the train is `0.1.8-beta.2`; the first Stable is `0.1.8`. The Release Please PR and branch are
retired; no 0.1.5–0.1.7 release is fabricated. The remote cleanup is gated on explicit maintainer
authorization and evidence capture.

### Captured evidence (2026-12-08)

- Release Please PR #63, `chore(main): release 0.1.8`, state `OPEN`, head
  `release-please--branches--main` at `7627411657080f8bc0389114e6681065442fb688`,
  `mergeStateStatus=BLOCKED`; it was never merged.
- Unpublished draft `v0.1.8-beta.1`, release id `473994545`, `draft=true`,
  `prerelease=true`, `immutable=false`, `published_at=null`, target
  `3b3e8d9a1887079a27eb6ab1bc6c090a6e191d28`; its auxiliary branch
  `beta/v0.1.8-beta.1` exists at the same commit.
- Remote tags: `v0.1.1`, `v0.1.2`, `v0.1.3`, `v0.1.4`, `v0.1.8-beta.1`. There are no
  `v0.1.5`, `v0.1.6` or `v0.1.7` tags, matching the unpublished draft history.
- The cleanup keeps the `v0.1.8-beta.1` tag, closes PR #63, deletes the Release Please branch,
  deletes the draft release and deletes the auxiliary beta branch. It does not delete the tag.

The gated commands, to be run only after the maintainer's explicit go:

```bash
gh pr close 63 --comment "Superseded by the tag-only release train."
git push origin --delete release-please--branches--main
gh api --method DELETE repos/ygorsimoes/zerodeck/releases/473994545
git push origin --delete beta/v0.1.8-beta.1
# v0.1.8-beta.1 intentionally stays as the version reservation.
```



## What this does not decide

- The exact moment the legacy channels are re-signed is observable only after the first real release.
- `main`'s version/changelog are not synchronized; a future manual metadata sync would be a separate
  decision, not part of the release path.
- The first live attestation/profile verification is exercised by the first real Beta and Stable.
