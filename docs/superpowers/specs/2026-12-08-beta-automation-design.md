# Beta automation: derived versions and a testable cut

**Status:** approved (2026-12-08)

## Intent

Cutting a Beta currently requires a human to know which version the release train will
ship, check which `-beta.N` numbers are taken, and type both into a dispatch. The first
real beta run failed before any artifact existed because the cut logic lives inline in
`.github/workflows/beta.yml` and no test reaches it: the step bumped six release markers
and then ran `git commit` without staging them (`git add` was missing), so the job died
with "no changes added to commit".

The goal is a beta publication that is efficient, simple and reliable: one command with
no arguments derives the correct version, resumes an unfinished beta instead of wasting a
number, and the cut logic is covered by tests that fail when the commit would be empty.

## Goals

- `gh workflow run beta.yml --ref main` cuts the next Beta with no version input.
- The derived base is the version the Release Please train will ship (the open release
  PR), never a version that will not become a Stable.
- A failed beta is retryable with the same command; the tag, generated commit and draft
  are reused when the source commit did not change.
- The cut logic is a script with tests, wired into `just check-release` and CI.
- The guard on release markers compares what is actually staged.

## Non-goals

- Scheduled or per-merge beta cuts. Both pay a full VM qualification and an immutable
  release per run; on-demand already costs nothing when nobody asks.
- Changing build, attestation, VM qualification, publication, channels or OCI aliases.
  Those are already automatic after the dispatch.
- Automating abandonment of beta drafts (deleting draft, tag and branch). It stays a
  documented manual procedure.

## The version decision

Facts that shaped it (2026-12-08): `main` declares `0.1.7`, the Release Please manifest
says `0.1.7`, the newest published Stable is `v0.1.4`, and the open release PR is
`chore(main): release 0.1.8`. The Beta must be `0.1.8-beta.N`: `0.1.7` is a version no
Stable will ever carry because its drafts were abandoned.

Approaches considered:

1. **Base from `Cargo.toml` on `main`** (what `RELEASE.md` said): always available but
   produces `0.1.7-beta.1`, a beta of a version that will not ship. Rejected.
2. **Compute the next version from commit types**: duplicates Release Please's logic
   (`bump-minor-pre-major`, `bump-patch-for-minor-pre-major`) and drifts silently.
   Rejected.
3. **Base from the open Release Please PR branch** (chosen): read `Cargo.toml` from
   `release-please--branches--main`, the same file Release Please commits. No title
   parsing, no duplicated semver rules. If no release PR is open there is nothing new to
   beta, so auto mode fails with guidance instead of guessing.

`N` is the highest existing remote tag for that base plus one. A tag whose release is
still an unpublished draft is resumed when its commit is the commit being built; a tag
whose release is published and whose commit is the current source is an idempotent
"nothing to do" success. A published tag is never re-pointed or reused.

## The cut as a script

`deploy/update/cut-beta.sh` replaces the three inline steps. It takes `--repo`,
`--root`, optional `--version`, `--sha`, `--publish`, injectable `--gh` (the pattern
`release-please-guard.sh` already uses), `--workflow` and `--output`. It owns:

1. fetching `origin` `main` and, when a release PR is open, the release branch;
2. deriving and validating the version (explicit override still accepted for unusual
   cases and tests), including "newer than the newest published Stable" and "same base as
   the next Stable";
3. the generated commit: bump every marker, stage exactly the six allowed markers,
   compare the staged set, and refuse an unexpected file or untracked path before
   committing; push branch and tag atomically;
4. the idempotent draft (create or reuse by tag);
5. dispatching `release-please.yml` at the tag and reporting the release ID and the
   workflow URL.

Pushing uses the existing `origin` remote with an `http.extraheader` built from
`GH_TOKEN`, so a test can point `origin` at a local bare repository.

## Tests

`deploy/update/tests/cut-beta.sh` builds a throwaway clone of this repository, a bare
`origin`, and a fake `gh` that serves the releases list, the PR count, draft creation and
the dispatch. Scenarios: explicit version produces a non-empty commit containing exactly
the six markers and a matching tag (the regression); auto version picks
`0.1.8-beta.<max+1>` from the release branch and existing tags; the same commit resumes
the draft without a second tag; an advanced commit cuts the next number; a published tag
is refused; a dirty or untracked file aborts before any push; no release PR and no
explicit version fails with guidance; an explicit base that disagrees with the release PR
fails.

## What is left to the builder

The exact draft body wording, the commit message, and whether the summary prints the
workflow URL or the run URL (the run ID is not immediately available after dispatch).
