# Beta Automation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cut a Beta with one argument-free command by deriving the version from the open Release Please PR, resuming unfinished betas, and moving the cut into a tested script.

**Architecture:** A new `deploy/update/cut-beta.sh` owns validation, version derivation, the generated version commit, the atomic branch+tag push, the idempotent draft and the release-pipeline dispatch. `beta.yml` becomes a thin wrapper. A new shell test drives the script against a throwaway clone, a local bare `origin` and a fake `gh`, and runs in `just check-release`.

**Tech Stack:** Bash, git plumbing, `gh` CLI, Python 3 for JSON/semver snippets, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-08-beta-automation-design.md`

## Global Constraints

- Rust toolchain pinned `1.100.0`; Python `>=3.10`; frontend `pnpm` only. This change touches none of them.
- Shell scripts use `set -euo pipefail`, fail closed, and never re-point a published tag.
- Release markers are exactly: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`, `Dockerfile`, `frontend/package.json`, `hosts/python/pyproject.toml`.
- The Stable Release Please manifest (`.release-please-manifest.json`) and `bootstrap-sha` are never modified by a beta.
- CI jobs call `just` recipes; new recipes follow the public/private pattern.
- Workflow changes require `just ci` (includes `just lint-infra`, actionlint and zizmor).

## Review Focus

- A cut that changes the tree but stages nothing must abort, not commit empty (the original failure).
- A retry of the same source commit must not burn a new `-beta.N` or create a second tag.
- A published beta tag/commit must be reported as already done and never rebuilt or re-pointed.
- An explicit `--version` whose base disagrees with the open release PR must fail, not ship a mislabeled beta.
- A dirty or untracked checkout must abort before any remote write.

---

### Task 1: The cut script and its tests

**Files:**
- Create: `deploy/update/cut-beta.sh`
- Create: `deploy/update/tests/cut-beta.sh`
- Modify: `justfile` (`_release-scripts`)

**Interfaces:**
- Consumes: `deploy/update/bump-release-version.sh <root> <version>` (updates all six markers and both lockfiles), `deploy/update/tests/release-versions.py` (called by the bump).
- Produces: `cut-beta.sh --repo <owner/repo> [--root <dir>] [--version <X.Y.Z-beta.N>] [--sha <40hex>] [--publish <true|false>] [--gh <path>] [--workflow <file>] [--output <path>]`. With `--output`, it appends `tag=`, `version=`, `beta_sha=`, `release_id=`, `resumed=` lines. It pushes to the existing `origin` remote and requires `GH_TOKEN` for the auth header. Exit 0 on success or nothing-to-do, 1 on failure, 2 on usage.

- [ ] **Step 1: Write the failing test harness**

Create `deploy/update/tests/cut-beta.sh` with this shape:

```bash
#!/usr/bin/env bash
# Exercise cut-beta.sh: derived versions, resume, immutability and the marker guard.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
cut="${repo_root}/deploy/update/cut-beta.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-cut-beta-test.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
export GH_TOKEN="test-token"
```

Inside it, build the fixture: `git init --bare "${tmp}/origin.git"`; `git clone --quiet "${repo_root}" "${tmp}/work"`; inside `work`, `git remote set-url origin "${tmp}/origin.git"`, push `main`, then create the release branch:

```bash
git switch --quiet --create release-please--branches--main
bash deploy/update/bump-release-version.sh . 0.1.8
git -c user.name=test -c user.email=test@example.com commit --quiet -am "chore(main): release 0.1.8"
git push --quiet origin release-please--branches--main
git switch --quiet main
```

A fake `gh` (Python, `chmod 0755`, like `tests/release-please-guard.sh`) reads/writes a JSON state file and implements exactly:

- `gh pr list --repo <r> --head release-please--branches--main --state open --json number` → `[]` or `[{"number": 1}]` from `state["pr"]`.
- `gh api "repos/<r>/releases?per_page=100"` → `state["releases"]`.
- `gh api --method POST "repos/<r>/releases" -f tag_name=... -f target_commitish=... -f name=... -f body=... -F draft=true -F prerelease=true` → append a release with the next id, `draft: true`, print the release JSON.
- `gh workflow run <file> --repo <r> --ref <tag> -f tag=... -f release_id=... -F publish=...` → append `argv` to `state["dispatches"]`.

Every scenario runs `bash "${cut}" --repo fixture/repo --root "${tmp}/work" --gh "${fake_gh}" --output "${tmp}/out"`.

The scenarios, each asserting with `grep -qx` (outputs, state JSON via `python3 -c`) and `git` queries:

1. `explicit`: `--version 0.1.8-beta.1` → tag `v0.1.8-beta.1` exists in `origin.git`; `git show --name-only --format= <tag>` lists exactly the six markers; the tag commit has no parent diff outside them; draft created; one dispatch with that tag, the draft id and `publish=true`.
2. `auto-derives`: fresh fixture, no `--version`, `state["pr"] = 1`, and pre-create tags `v0.1.8-beta.1` and `v0.1.8-beta.3` in `origin.git` → version `0.1.8-beta.4`.
3. `resumes`: run `explicit` again with the same `--version` and commit → tag unchanged (`git rev-parse` before/after equal), `resumed=true`, release id matches the existing draft, no second draft id.
4. `nothing-new`: publish the beta in state (`draft=false`), rerun auto at the same commit → exit 0 with "already published" and no new tag.
5. `advances`: add a commit to `origin.git` `main` and fast-forward `work`, run auto → `0.1.8-beta.5`.
6. `refuses-published`: explicit version whose release is published → non-zero exit, message mentions immutable.
7. `refuses-dirty-tree`: `touch extra.txt` in `work` before a cut → non-zero exit, no tag pushed.
8. `requires-pr`: fresh fixture, `state["pr"] = 0`, no `--version` → non-zero exit mentioning the release PR.
9. `base-mismatch`: `state["pr"] = 1`, `--version 0.1.7-beta.1` → non-zero exit.
10. `tag-version-mismatch`: tag `v0.1.9-beta.1` created pointing at a commit whose `Cargo.toml` declares `0.1.8`, explicit `--version 0.1.9-beta.1` → non-zero exit.

Pass criteria: prints `cut beta tests passed`.

- [ ] **Step 2: Run the test to verify it fails**

Run: `bash deploy/update/tests/cut-beta.sh`
Expected: FAIL because `deploy/update/cut-beta.sh` does not exist.

- [ ] **Step 3: Implement the script**

`deploy/update/cut-beta.sh` with `usage()`, an argument loop identical in style to `release-please-guard.sh`, and these phases:

1. `git -C "${root}" fetch --quiet --no-tags origin '+refs/heads/main:refs/remotes/origin/main'`; `sha` defaults to `refs/remotes/origin/main`; validate 40 hex, `git cat-file -e`, ancestor check.
2. `pr_count="$(gh pr list --repo "${repo}" --head release-please--branches--main --state open --json number)"`, parsed with Python `len`.
3. If `pr_count > 0`: fetch `+refs/heads/release-please--branches--main:refs/remotes/origin/release-please--branches--main`, read `refs/remotes/origin/release-please--branches--main:Cargo.toml`, extract the `# x-release-please-version` line, validate `X.Y.Z`.
4. Derive: explicit `--version` wins but its base must equal the release-PR version when one exists; auto requires the release-PR version. Error text names the missing release PR.
5. Newest published Stable: parse `releases` for `draft=false && prerelease=false && tag matches vX.Y.Z`, take the max core; require `core(base) > core(latest)`.
6. Tags: `git ls-remote --tags origin "refs/tags/v${base}-beta.*"`, strip `^{}`, keep `^v<base>-beta\.([1-9][0-9]*)$`, take max.
7. Resume rules: explicit version with an existing tag must match the requested `sha` exactly, otherwise fail with "cut a new beta number"; auto resumes the max tag only when its release is a draft (or absent) and its commit equals `sha`; if the max tag is published at `sha`, print already-published and exit 0; otherwise `version=<base>-beta.<max+1>`.
8. Generated commit: `git switch --quiet --create "beta/${tag}" "${sha}"`, run the bump, then collect `{ git diff --name-only; git ls-files --others --exclude-standard; } | LC_ALL=C sort` and compare to the six markers sorted with `LC_ALL=C sort`; stage the six with `git add -- ...`, assert `git diff --cached --name-only | LC_ALL=C sort` equals that set and `git diff --cached --quiet` is false; commit with the bot identity; atomic push `HEAD:refs/heads/beta/${tag} HEAD:refs/tags/${tag}` with the base64 `GH_TOKEN` header (mirror `beta.yml` today).
9. Draft: find the release for the tag in the releases list; published → fail; draft → reuse; absent → POST with the tag, `beta_sha` as target, `draft=true`, `prerelease=true`.
10. Dispatch: `gh workflow run "${workflow}" --repo "${repo}" --ref "${tag}" -f "tag=${tag}" -f "release_id=${release_id}" -F "publish=${publish}"`; echo a summary to stdout including the workflow URL `https://github.com/${repo}/actions/workflows/${workflow}`.
11. Write the five outputs when `--output` is set.

- [ ] **Step 4: Run the test to verify it passes**

Run: `bash deploy/update/tests/cut-beta.sh`
Expected: `cut beta tests passed`.

- [ ] **Step 5: Wire the test into the release suite**

Add `bash deploy/update/tests/cut-beta.sh` to `_release-scripts` in `justfile`, after `beta-version.sh`.

- [ ] **Step 6: Run the suite**

Run: `bash deploy/update/tests/cut-beta.sh && bash deploy/update/tests/release-versions.sh`
Expected: both pass.

- [ ] **Step 7: Commit**

```bash
git add deploy/update/cut-beta.sh deploy/update/tests/cut-beta.sh justfile
git commit -m "fix(release): make the beta cut testable and fail closed"
```

### Task 2: Thin workflow

**Files:**
- Modify: `.github/workflows/beta.yml`

**Interfaces:**
- Consumes: `cut-beta.sh` from Task 1 with `--repo`, `--root .`, `--version`, `--sha`, `--publish`, `--output`.
- Produces: job `cut` with `outputs.tag`, `outputs.version`, `outputs.beta_sha`, `outputs.release_id` (informational; no downstream job in this workflow).

- [ ] **Step 1: Rewrite the workflow**

Keep the header comment (updated to say the version is derived), `on.workflow_dispatch` inputs with `version` optional (`default: ""` and description "Prerelease version; empty derives the next one from the open Release Please PR"), `permissions: {}`, `defaults.run.shell: bash`. Change `concurrency.group` to `beta` (all cuts serialize) with `cancel-in-progress: false`. Keep `cut.if: github.ref == 'refs/heads/main'` and its `permissions: contents: write, actions: write`. Keep the checkout with `fetch-depth: 0` and `persist-credentials: false`. Replace the three inline steps with one:

```yaml
      - name: Cut the beta prerelease
        id: cut
        env:
          GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}
          INPUT_VERSION: ${{ inputs.version }}
          INPUT_SHA: ${{ inputs.sha }}
          PUBLISH: ${{ inputs.publish }}
        run: |
          set -euo pipefail
          args=(--repo "${GITHUB_REPOSITORY}" --root . --publish "${PUBLISH}" --output "${GITHUB_OUTPUT}")
          [[ -z "${INPUT_VERSION}" ]] || args+=(--version "${INPUT_VERSION}")
          [[ -z "${INPUT_SHA}" ]] || args+=(--sha "${INPUT_SHA}")
          bash deploy/update/cut-beta.sh "${args[@]}"
```

Then a summary step writing tag/version/commit/draft id/workflow link from `steps.cut.outputs`, and expose the job `outputs`.

- [ ] **Step 2: Lint the infra**

Run: `just lint-infra` (Docker). Expected: actionlint and zizmor report no findings; hadolint unchanged.

- [ ] **Step 3: Commit**

```bash
git add .github/workflows/beta.yml
git commit -m "ci(release): derive the beta version in the cut workflow"
```

### Task 3: Documentation

**Files:**
- Modify: `deploy/update/RELEASE.md` (Beta section, lines 99-132)

- [ ] **Step 1: Rewrite the Beta section**

Replace the manual-version instructions with: the single command `gh workflow run beta.yml --ref main` (no inputs); the derivation rule (open Release Please PR's `Cargo.toml`; auto mode fails when no PR is open); the optional `version` override requiring the same base; retry semantics (same commit resumes tag/draft, advanced commit cuts the next number, already-published is a no-op); and the unchanged "what a successful Beta run changes" list. Fix the stale sentence about `Cargo.toml` on `main` in the same section.

- [ ] **Step 2: Verify links and docs scripts**

Run: `bash deploy/update/tests/docs-links.sh`
Expected: pass.

- [ ] **Step 3: Commit**

```bash
git add deploy/update/RELEASE.md
git commit -m "docs(release): document argument-free beta cuts"
```

### Task 4: Whole-repository verification

**Files:** none.

- [ ] **Step 1: Run the CI set**

Run: `just ci`
Expected: `check`, the Python matrix, `lint-infra`, `smoke` and `test-privileged` pass.

- [ ] **Step 2: Report**

Summarize the failure cause, the derived-version behavior, and the exact command to retry the failed run. Do not dispatch a real beta from this branch; the end-to-end run happens on `main` after merge.
