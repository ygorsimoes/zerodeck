#!/usr/bin/env bash
# Exercise cut-beta.sh: derived versions, resume, immutability and the marker guard.
#
# Every scenario gets a throwaway clone of this repository, a local bare `origin` and a fake `gh`
# that records draft creation and pipeline dispatches, so the script runs exactly as it does in
# Actions without touching GitHub.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
cut="${repo_root}/deploy/update/cut-beta.sh"
bump="${repo_root}/deploy/update/bump-release-version.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-cut-beta-test.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
export GH_TOKEN="test-token"

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

fake_gh="${tmp}/gh"
cat >"${fake_gh}" <<'PY'
#!/usr/bin/env python3
import json
import os
import sys

path = os.environ["FAKE_GH_STATE"]
args = sys.argv[1:]
state = json.load(open(path, encoding="utf-8"))


def save():
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(state, handle)


if args[:2] == ["pr", "list"]:
    print(json.dumps([{"number": 1}] if state.get("pr") else []))
    raise SystemExit(0)

if args[:1] == ["api"]:
    rest = args[1:]
    method = "GET"
    if rest[:2] == ["--method", "POST"]:
        method = "POST"
        rest = rest[2:]
    url = rest[0]
    if url == "repos/fixture/repo/releases?per_page=100":
        print(json.dumps(state["releases"]))
        raise SystemExit(0)
    if url == "repos/fixture/repo/releases" and method == "POST":
        fields = {}
        index = 1
        while index < len(rest):
            if rest[index] in ("-f", "-F") and index + 1 < len(rest):
                key, _, value = rest[index + 1].partition("=")
                fields[key] = value
                index += 2
            else:
                index += 1
        release_id = state.get("next_id", 100)
        state["next_id"] = release_id + 1
        release = {
            "id": release_id,
            "tag_name": fields.get("tag_name", ""),
            "target_commitish": fields.get("target_commitish", ""),
            "draft": fields.get("draft", "true") == "true",
            "prerelease": fields.get("prerelease", "true") == "true",
        }
        state["releases"].append(release)
        save()
        print(json.dumps(release))
        raise SystemExit(0)
    raise SystemExit(f"unexpected api call: {args}")

if args[:2] == ["workflow", "run"]:
    state.setdefault("dispatches", []).append(args)
    save()
    print("dispatched")
    raise SystemExit(0)

raise SystemExit(f"unexpected gh call: {args}")
PY
chmod 0755 "${fake_gh}"

reset_state() {
    python3 - "${FAKE_GH_STATE}" "$1" "$2" <<'PY'
import json
import sys

path, pr, releases = sys.argv[1:4]
with open(path, "w", encoding="utf-8") as handle:
    json.dump(
        {
            "pr": int(pr),
            "releases": json.loads(releases),
            "next_id": 100,
            "dispatches": [],
        },
        handle,
    )
PY
}

new_fixture() {
    local name="$1"
    fixture="${tmp}/${name}"
    mkdir -p "${fixture}"
    origin="${fixture}/origin.git"
    work="${fixture}/work"
    state="${fixture}/state.json"
    out="${fixture}/out"
    stdout="${fixture}/stdout"
    stderr="${fixture}/stderr"
    export FAKE_GH_STATE="${state}"

    git init --quiet --bare "${origin}"
    # Archive the checkout instead of cloning it: actions/checkout may leave HEAD detached, and the
    # fixture only needs the tree plus one commit of its own.
    mkdir -p "${work}"
    git -C "${repo_root}" archive --format=tar HEAD | tar -x -C "${work}"
    git -C "${work}" init --quiet --initial-branch=main
    git -C "${work}" add -A
    git -C "${work}" -c user.name=test -c user.email=test@example.com \
        commit --quiet -m "fixture"
    git -C "${work}" remote add origin "${origin}"
    git -C "${work}" push --quiet origin main
    git -C "${work}" switch --quiet --create release-please--branches--main
    # Only the marker version is read from the release branch, so a plain bump is enough here.
    python3 - "${work}/Cargo.toml" <<'PY'
import re
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
updated, count = re.subn(
    r'^(version = )"[^"]+"( # x-release-please-version)$',
    r'\1"0.1.8"\2',
    text,
    count=1,
    flags=re.MULTILINE,
)
assert count == 1, path
open(path, "w", encoding="utf-8").write(updated)
PY
    git -C "${work}" -c user.name=test -c user.email=test@example.com \
        commit --quiet -am "chore(main): release 0.1.8"
    git -C "${work}" push --quiet origin release-please--branches--main
    git -C "${work}" switch --quiet main
    reset_state 1 '[]'
}

run_cut() {
    : >"${out}"
    bash "${cut}" --repo fixture/repo --root "${work}" --gh "${fake_gh}" --output "${out}" "$@" \
        >"${stdout}" 2>"${stderr}"
}


output_value() {
    sed -n "s/^$1=//p" "${out}" | tail -n 1
}

expect_output() {
    local key="$1" value="$2"
    local actual
    actual="$(output_value "${key}")"
    [[ "${actual}" == "${value}" ]] || fail "expected ${key}=${value}, got '${actual}'"
}

expect_tag() {
    git -C "${origin}" rev-parse -q --verify "refs/tags/$1^{commit}" >/dev/null || fail "tag $1 is missing"
}

expect_no_tag() {
    if git -C "${origin}" rev-parse -q --verify "refs/tags/$1^{commit}" >/dev/null 2>&1; then
        fail "tag $1 unexpectedly exists"
    fi
}

release_field() {
    python3 - "${state}" "$1" "$2" <<'PY'
import json
import sys

path, tag, field = sys.argv[1:4]
for release in json.load(open(path, encoding="utf-8"))["releases"]:
    if release["tag_name"] == tag:
        print(release[field])
        break
else:
    raise SystemExit(1)
PY
}

markers_wanted=$'Cargo.lock\nCargo.toml\nDockerfile\nfrontend/package.json\nfuzz/Cargo.lock\nhosts/python/pyproject.toml'

# 1. An explicit version cuts a non-empty commit that moves exactly the six markers and tags it.
#    The regression this pins: the old inline workflow bumped the markers and committed nothing.
new_fixture explicit
run_cut --version 0.1.8-beta.1 || fail "explicit cut failed: $(cat "${stderr}")"
expect_output version 0.1.8-beta.1
expect_output tag v0.1.8-beta.1
expect_output resumed false
expect_tag v0.1.8-beta.1
tag_sha="$(output_value beta_sha)"
[[ "${tag_sha}" == "$(git -C "${origin}" rev-parse 'refs/tags/v0.1.8-beta.1^{commit}')" ]] || fail "tag does not point at beta_sha"
changed="$(git -C "${origin}" diff --name-only "${tag_sha}^" "${tag_sha}" | LC_ALL=C sort)"
[[ "${changed}" == "${markers_wanted}" ]] || fail "commit changed unexpected files: ${changed}"
[[ "$(release_field v0.1.8-beta.1 draft)" == "True" ]] || fail "draft was not created"
[[ "$(release_field v0.1.8-beta.1 target_commitish)" == "${tag_sha}" ]] || fail "draft target is not beta_sha"
python3 - "${state}" "${tag_sha}" <<'PY'
import json
import sys

path, sha = sys.argv[1:3]
dispatches = json.load(open(path, encoding="utf-8"))["dispatches"]
assert len(dispatches) == 1, dispatches
args = dispatches[0]
assert "tag=v0.1.8-beta.1" in args, args
assert "publish=true" in args, args
assert any(item.startswith("release_id=") for item in args), args
PY

# 2. Without a version the base comes from the open release PR and N continues existing tags.
new_fixture derived
run_cut --version 0.1.8-beta.1 || fail "beta.1 failed: $(cat "${stderr}")"
git -C "${work}" switch --quiet main
git -C "${work}" -c user.name=test -c user.email=test@example.com commit --quiet --allow-empty -m "feat: second"
git -C "${work}" push --quiet origin main
run_cut --version 0.1.8-beta.3 || fail "beta.3 failed: $(cat "${stderr}")"
git -C "${work}" switch --quiet main
git -C "${work}" -c user.name=test -c user.email=test@example.com commit --quiet --allow-empty -m "feat: third"
git -C "${work}" push --quiet origin main
run_cut || fail "derived cut failed: $(cat "${stderr}")"
expect_output version 0.1.8-beta.4
expect_tag v0.1.8-beta.4

# 3. Re-running the same version at the same commit reuses the tag and the draft.
new_fixture resume
run_cut --version 0.1.8-beta.1 || fail "first run failed: $(cat "${stderr}")"
first_sha="$(git -C "${origin}" rev-parse 'refs/tags/v0.1.8-beta.1^{commit}')"
first_id="$(output_value release_id)"
run_cut --version 0.1.8-beta.1 || fail "resume failed: $(cat "${stderr}")"
expect_output resumed true
[[ "$(output_value release_id)" == "${first_id}" ]] || fail "resume created a second draft"
[[ "$(git -C "${origin}" rev-parse 'refs/tags/v0.1.8-beta.1^{commit}')" == "${first_sha}" ]] || fail "resume moved the tag"
[[ "$(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))["releases"]))' "${state}")" == "1" ]] || fail "resume created a second release"

# 4. Auto mode at an already-published beta commit is an idempotent no-op.
new_fixture published-noop
run_cut --version 0.1.8-beta.1 || fail "first run failed: $(cat "${stderr}")"
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
state["releases"][0]["draft"] = False
json.dump(state, open(path, "w", encoding="utf-8"))
PY
run_cut || fail "no-op failed: $(cat "${stderr}")"
grep -q "already published" "${stdout}" || fail "no-op did not report the published beta"
[[ "$(git -C "${origin}" tag --list 'v0.1.8-beta.*' | wc -l | tr -d ' ')" == "1" ]] || fail "no-op cut a new beta"

# 5. A newer main commit cuts the next number once the old beta is published.
new_fixture advance
run_cut --version 0.1.8-beta.1 || fail "first run failed: $(cat "${stderr}")"
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
state["releases"][0]["draft"] = False
json.dump(state, open(path, "w", encoding="utf-8"))
PY
git -C "${work}" switch --quiet main
git -C "${work}" -c user.name=test -c user.email=test@example.com commit --quiet --allow-empty -m "feat: new work"
git -C "${work}" push --quiet origin main
run_cut || fail "advance failed: $(cat "${stderr}")"
expect_output version 0.1.8-beta.2

# 6. A published beta is immutable, even when the version is explicit.
new_fixture published
run_cut --version 0.1.8-beta.1 || fail "first run failed: $(cat "${stderr}")"
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
state["releases"][0]["draft"] = False
json.dump(state, open(path, "w", encoding="utf-8"))
PY
if run_cut --version 0.1.8-beta.1; then
    fail "a published beta was rebuilt"
fi
grep -qi "immutable" "${stderr}" || fail "published refusal did not explain immutability"

# 7. A dirty checkout aborts before any tag or dispatch is written.
new_fixture dirty
touch "${work}/extra.txt"
if run_cut --version 0.1.8-beta.1; then
    fail "a dirty checkout was cut"
fi
expect_no_tag v0.1.8-beta.1
python3 - "${state}" <<'PY'
import json
import sys

state = json.load(open(sys.argv[1], encoding="utf-8"))
assert not state.get("dispatches"), state.get("dispatches")
PY

# 8. Auto mode without an open release PR refuses instead of guessing a version.
new_fixture no-pr
reset_state 0 '[]'
if run_cut; then
    fail "auto mode guessed a version without a release PR"
fi
grep -qi "release please" "${stderr}" || fail "missing-PR refusal did not name the release PR"

# 9. An explicit base that disagrees with the open release PR is refused.
new_fixture mismatch
if run_cut --version 0.1.7-beta.1; then
    fail "a beta for a superseded base was cut"
fi
grep -qi "release please" "${stderr}" || fail "base mismatch refusal did not name the release PR"

# 10. A tag whose commit declares another version is refused.
new_fixture tag-mismatch
reset_state 0 '[]'
git -C "${origin}" tag v0.1.9-beta.1 "$(git -C "${origin}" rev-parse refs/heads/main)"
if run_cut --version 0.1.9-beta.1; then
    fail "a tag carrying another version was reused"
fi
grep -qi "carries version" "${stderr}" || fail "tag mismatch refusal did not explain the declared version"

# 11. A base older than the newest published Stable is refused.
new_fixture stale-base
reset_state 0 '[{"id": 300, "tag_name": "v0.1.9", "draft": false, "prerelease": false}]'
if run_cut --version 0.1.8-beta.1; then
    fail "a beta older than the published Stable was cut"
fi
grep -qi "newer than the latest published Stable" "${stderr}" || fail "stale base refusal did not explain the ordering"

echo "cut beta tests passed"
