#!/usr/bin/env bash
# Prove the local baseline strategy used by zerodeck-release against the exact git-cliff.
#
# The release cut needs a version bump from a baseline that is not an ancestor of
# main (release commits live only on tags). git-cliff is given a temporary local
# tag `zerodeck-baseline/v<version>` in a throwaway clone; the tag is never pushed.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cliff="${GIT_CLIFF_BIN:-git-cliff}"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-git-cliff.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

command -v "${cliff}" >/dev/null || {
    echo "git_cliff_baseline: ${cliff} not found; run inside the dev image or install git-cliff 2.14.2" >&2
    exit 77
}
version="$("${cliff}" --version | awk '{print $2}')"
[[ "${version}" == "2.14.2" ]] || {
    echo "git_cliff_baseline: expected git-cliff 2.14.2, found ${version}" >&2
    exit 1
}

pattern='^(?:zerodeck-baseline/)?v[0-9]+\.[0-9]+\.[0-9]+$'
fail() {
    echo "FAIL: $*" >&2
    exit 1
}

# new_fixture <name>: a bare origin plus a work tree whose main has a baseline
# tag and one commit. The tag is local-only, exactly like zerodeck-release's baseline.
new_fixture() {
    local name="$1"
    fixture="${tmp}/${name}"
    origin="${fixture}/origin.git"
    work="${fixture}/work"
    mkdir -p "${fixture}"
    git init --quiet --bare "${origin}"
    git init --quiet --initial-branch=main "${work}"
    git -C "${work}" config user.name test
    git -C "${work}" config user.email test@example.com
    echo base >"${work}/file"
    git -C "${work}" add file
    git -C "${work}" commit --quiet -m "chore: baseline"
    git -C "${work}" tag -a "zerodeck-baseline/v0.1.7" -m "local baseline"
    git -C "${work}" remote add origin "${origin}"
    git -C "${work}" push --quiet origin main
}

commit() {
    echo "$1" >>"${work}/file"
    git -C "${work}" commit --quiet -am "$1"
}

bumped() {
    "${cliff}" --config "${repo_root}/cliff.toml" --workdir "${work}" \
        --bumped-version --tag-pattern "${pattern}" 2>/dev/null
}

# 1. feat and fix below 1.0 bump only the patch component.
new_fixture feature
commit 'feat(ui): add a thing'
commit 'fix: repair a thing'
[[ "$(bumped)" == "zerodeck-baseline/v0.1.8" ]] || fail "feat/fix did not bump to 0.1.8: $(bumped)"

# The local baseline must never reach the remote.
if git -C "${origin}" tag --list | grep -q 'zerodeck-baseline'; then
    fail "the baseline tag was pushed to origin"
fi

# 2. Breaking changes below 1.0 bump minor, and perf/revert bump patch.
new_fixture breaking
commit 'feat!: change the contract'
[[ "$(bumped)" == "zerodeck-baseline/v0.2.0" ]] || fail "breaking change did not bump to 0.2.0: $(bumped)"

new_fixture performance
commit 'perf: make it faster'
commit 'revert: take it back'
[[ "$(bumped)" == "zerodeck-baseline/v0.1.8" ]] || fail "perf/revert did not bump to 0.1.8: $(bumped)"

# 3. Ignored types do not manufacture a release.
new_fixture ignored
commit 'chore: tidy'
commit 'docs: explain'
commit 'refactor: reshape'
commit 'test: cover'
commit 'ci: wire'
[[ "$(bumped)" == "zerodeck-baseline/v0.1.7" ]] || fail "ignored types bumped the version: $(bumped)"

echo "git-cliff baseline test passed"
