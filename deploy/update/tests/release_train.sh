#!/usr/bin/env bash
# Exercise release.py end to end against a throwaway repository and a fake gh.
#
# The fixture mirrors the migration state: v0.1.4 is the last published Stable,
# main declares 0.1.7, v0.1.7 was never tagged, and v0.1.8-beta.1 is reserved.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-release-train.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

# The dispatcher is YAML, but its argument vector is the contract: without the `cut`
# subcommand release.py exits at argparse before planning anything.
grep -q -- "cut --operation" "${repo_root}/.github/workflows/release.yml" ||
    fail "release.yml must invoke release.py cut"

assert_eq() {
    [[ "$1" == "$2" ]] || fail "expected '$2', got '$1'"
}

# The release body lists contributors once, not after every change.
if grep -q 'pr_author' "${repo_root}/deploy/update/release-notes/body.md.tera"; then
    fail "release body template must not attribute each commit to its PR author"
fi

# --- fixture -----------------------------------------------------------------
origin="${tmp}/origin.git"
work="${tmp}/work"
state="${tmp}/state.json"
gh="${tmp}/gh"
git init --quiet --bare "${origin}"
git init --quiet --initial-branch=main "${work}"
git -C "${work}" config user.name test
git -C "${work}" config user.email test@example.com
mkdir -p "${work}/crates/zerodeck-test" "${work}/fuzz" "${work}/hosts/python" "${work}/frontend"
mkdir -p "${work}/deploy/update/tests" "${work}/deploy/update/release-notes"
cp "${repo_root}/cliff.toml" "${work}/cliff.toml"
cp "${repo_root}/deploy/update/bump-release-version.sh" "${work}/deploy/update/"
cp "${repo_root}/deploy/update/tests/release-versions.py" "${work}/deploy/update/tests/"
cp "${repo_root}/deploy/update/release-notes/body.md.tera" "${work}/deploy/update/release-notes/"

cat >"${work}/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.1.4" # x-zerodeck-version
edition = "2024"

[workspace.dependencies]
# x-zerodeck-start-version
zerodeck-test = { version = "0.1.4", path = "crates/zerodeck-test" }
# x-zerodeck-end
EOF
cat >"${work}/crates/zerodeck-test/Cargo.toml" <<'EOF'
[package]
name = "zerodeck-test"
version.workspace = true
EOF
cat >"${work}/fuzz/Cargo.toml" <<'EOF'
[package]
name = "zerodeck-fuzz"
version = "0.1.0"
EOF
cat >"${work}/fuzz/Cargo.lock" <<'EOF'
version = 3

[[package]]
name = "zerodeck-test"
version = "0.1.4"

[[package]]
name = "zerodeck-fuzz"
version = "0.1.0"
EOF
cat >"${work}/Cargo.lock" <<'EOF'
version = 3

[[package]]
name = "zerodeck-test"
version = "0.1.4"
EOF
cat >"${work}/Dockerfile" <<'EOF'
ARG VERSION=0.1.4
EOF
cat >"${work}/frontend/package.json" <<'EOF'
{
  "name": "frontend",
  "version": "0.1.4"
}
EOF
cat >"${work}/hosts/python/pyproject.toml" <<'EOF'
[project]
name = "zerodeck-host"
version = "0.1.4"
EOF
cat >"${work}/CHANGELOG.md" <<'EOF'
# Changelog

## [0.1.4](https://example.test/compare/v0.1.3...v0.1.4) (2026-01-01)

### ✨ Features
* old feature
EOF
git -C "${work}" add -A
git -C "${work}" commit --quiet -m "chore: baseline 0.1.4"
git -C "${work}" tag -a v0.1.4 -m v0.1.4
git -C "${work}" remote add origin "${origin}"
git -C "${work}" push --quiet origin main --tags

# A feature users never received, followed by the 0.1.7 reservation commit.
echo feature >>"${work}/CHANGELOG.md"
git -C "${work}" add -A
git -C "${work}" commit --quiet -m "feat(unreleased): hidden feature"
python3 - "${work}" <<'PY'
import json
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
cargo = root / "Cargo.toml"
cargo.write_text(
    cargo.read_text().replace('"0.1.4" # x-zerodeck-version', '"0.1.7" # x-zerodeck-version', 1)
    .replace('version = "0.1.4", path', 'version = "0.1.7", path', 1)
)
for name in ("Cargo.lock", "fuzz/Cargo.lock", "Dockerfile", "frontend/package.json", "hosts/python/pyproject.toml"):
    path = root / name
    path.write_text(path.read_text().replace("0.1.4", "0.1.7", 1))
changelog = root / "CHANGELOG.md"
changelog.write_text(
    "# Changelog\n\n## [0.1.7](https://example.test/compare/v0.1.6...v0.1.7) (2026-01-02)\n\n"
    "### ✨ Features\n* reserved\n\n" + changelog.read_text().split("\n", 2)[2]
)
PY
git -C "${work}" add -A
git -C "${work}" commit --quiet -m "chore(main): release 0.1.7"
migration="$(git -C "${work}" rev-parse HEAD)"
cat >"${work}/deploy/update/release-migration.json" <<EOF
{"version":"0.1.7","sha":"${migration}","reason":"fixture migration baseline"}
EOF
git -C "${work}" add -A
git -C "${work}" commit --quiet -m "chore(release): record migration baseline"

echo new >>"${work}/Cargo.toml"
git -C "${work}" commit --quiet -am "feat(release): new release train (#70)" -m "Release-train fixture body."
echo new >>"${work}/Cargo.toml"
git -C "${work}" commit --quiet -am "fix(release): harden the train (#71)"
source="$(git -C "${work}" rev-parse HEAD)"
git -C "${work}" tag -a v0.1.8-beta.1 -m "reserved beta"
git -C "${work}" push --quiet origin main --tags

# --- fake gh -----------------------------------------------------------------
cat >"${gh}" <<'PY'
#!/usr/bin/env python3
import base64
import json
import os
import sys

state_path = os.environ["FAKE_GH_STATE"]
with open(state_path, encoding="utf-8") as handle:
    state = json.load(handle)


def save():
    with open(state_path, "w", encoding="utf-8") as handle:
        json.dump(state, handle)


args = sys.argv[1:]
if args[:1] != ["api"]:
    raise SystemExit(f"unexpected gh call: {args}")
rest = args[1:]
method = "GET"
if rest[:2] == ["--method", "POST"]:
    method = "POST"
    rest = rest[2:]
url = rest[0]
if method == "GET" and url.startswith("repos/fixture/repo/git/ref/"):
    ref = url.split("git/ref/", 1)[1]
    print(json.dumps({"ref": f"refs/{ref}", "object": {"sha": "a" * 40}}))
    raise SystemExit(0)
if method == "GET" and url == "repos/fixture/repo/releases?per_page=100":
    print(json.dumps(state["releases"]))
    raise SystemExit(0)
if method == "GET" and url.startswith("repos/fixture/repo/contents/"):
    name = url.split("contents/", 1)[1].split("?", 1)[0]
    document = state["channels"].get(name)
    if document is None:
        raise SystemExit(1)
    print(json.dumps({"content": base64.b64encode(json.dumps(document).encode()).decode()}))
    raise SystemExit(0)
if method == "GET" and url.startswith("repos/fixture/repo/commits/"):
    ref = url.rsplit("/", 1)[-1]
    import subprocess
    origin = os.environ["FAKE_ORIGIN"]
    sha = subprocess.check_output(["git", "--git-dir", origin, "rev-parse", f"{ref}^{{commit}}"], text=True).strip()
    parent = subprocess.check_output(["git", "--git-dir", origin, "rev-parse", f"{sha}^"], text=True).strip()
    print(json.dumps({"sha": sha, "parents": [{"sha": parent}]}))
    raise SystemExit(0)
if method == "GET" and url.startswith("repos/fixture/repo/releases/"):
    key = url.rsplit("/", 1)[-1]
    for release in state["releases"]:
        if str(release["id"]) == key or release["tag_name"] == key:
            print(json.dumps(release))
            raise SystemExit(0)
    raise SystemExit(1)
if method == "POST" and url == "repos/fixture/repo/releases":
    payload = json.load(sys.stdin)
    release = {
        "id": state["next_id"],
        "tag_name": payload["tag_name"],
        "target_commitish": payload.get("target_commitish", "main"),
        "name": payload["name"],
        "body": payload["body"],
        "draft": payload["draft"],
        "prerelease": payload["prerelease"],
        "immutable": False,
        "assets": [],
    }
    state["next_id"] += 1
    state["releases"].append(release)
    save()
    print(json.dumps(release))
    raise SystemExit(0)
if method == "POST" and url.endswith("/release-pipeline.yml/dispatches"):
    payload = json.load(sys.stdin)
    state.setdefault("dispatches", []).append(payload)
    save()
    print(json.dumps({"workflow_run_id": 77, "run_url": "https://example.test/runs/77", "html_url": "https://example.test/77"}))
    raise SystemExit(0)
raise SystemExit(f"unexpected gh: {args}")
PY
chmod 0755 "${gh}"
cat >"${state}" <<EOF
{
  "next_id": 10,
  "releases": [
    {"id": 1, "tag_name": "v0.1.4", "draft": false, "prerelease": false, "immutable": true, "assets": []}
  ],
  "channels": {
    "stable.json": {"version": "0.1.4", "target": "v0.1.4/zerodeck-v0.1.4-linux-x86_64.managed.tar.gz"},
    "testing.json": {"version": "0.1.4", "target": "v0.1.4/zerodeck-v0.1.4-linux-x86_64.managed.tar.gz"}
  },
  "dispatches": []
}
EOF
export FAKE_GH_STATE="${state}"
export FAKE_ORIGIN="${origin}"
export GH_TOKEN="fixture-token"

release_py=("${repo_root}/deploy/update/release.py" --repo fixture/repo --root "${work}" --gh "${gh}" --cliff git-cliff)

# --- plan: separate version and distribution baselines -----------------------
plan_stable="$("${release_py[@]}" plan --channel stable --sha "${source}")"
python3 - "${plan_stable}" "${source}" "${migration}" <<'PY'
import json
import sys

plan, source, migration = json.loads(sys.argv[1]), sys.argv[2], sys.argv[3]
assert plan["version"] == "0.1.8", plan
assert plan["tag"] == "v0.1.8", plan
assert plan["stable_floor"] == "0.1.7", plan
assert plan["version_base_sha"] == migration, plan
assert plan["changelog_base_ref"] == migration, plan
assert plan["notes_base_tag"] == "v0.1.4", plan
assert plan["previous_stable_tag"] == "v0.1.4", plan
assert plan["reserved_beta"] == 1, plan
assert plan["source_sha"] == source, plan
assert plan["blocked_reason"] is None, plan
PY

plan_beta="$("${release_py[@]}" plan --channel beta --sha "${source}")"
python3 - "${plan_beta}" <<'PY'
import json
import sys

plan = json.loads(sys.argv[1])
assert plan["version"] == "0.1.8-beta.2", plan
assert plan["tag"] == "v0.1.8-beta.2", plan
assert plan["notes_base_tag"] == "v0.1.4", plan
assert plan["reserved_beta"] == 1, plan
PY

# --- cut: tag-only, draft, dispatch -----------------------------------------
cut="$("${release_py[@]}" cut --channel stable --operation prepare --sha "${source}" --offline)"
python3 - "${cut}" <<'PY'
import json
import sys

cut = json.loads(sys.argv[1])
assert cut["tag"] == "v0.1.8", cut
assert cut["release_id"] == 10, cut
assert cut["workflow_run_id"] == 77, cut
PY
git -C "${origin}" rev-parse --verify 'refs/tags/v0.1.8^{commit}' >/dev/null || fail "release tag missing"
git -C "${origin}" tag --list 'zerodeck-baseline*' | grep -q . && fail "local baseline leaked to origin"
tag_sha="$(git -C "${origin}" rev-parse 'refs/tags/v0.1.8^{commit}')"
assert_eq "$(git -C "${origin}" for-each-ref --format='%(refname)' refs/heads)" "refs/heads/main"
assert_eq "$(git -C "${origin}" rev-parse "${tag_sha}^")" "${source}"
changed="$(git -C "${origin}" diff --name-only "${tag_sha}^" "${tag_sha}" | LC_ALL=C sort)"
expected=$'CHANGELOG.md\nCargo.lock\nCargo.toml\nDockerfile\nfrontend/package.json\nfuzz/Cargo.lock\nhosts/python/pyproject.toml'
assert_eq "${changed}" "${expected}"
changelog="$(git -C "${origin}" show v0.1.8:CHANGELOG.md)"
if ! grep -q "New release train" <<<"${changelog}"; then
    echo "${changelog}" >&2
    fail "release tooling missing from the changelog"
fi
if grep -q "(#70)" <<<"${changelog}" || grep -q "(#71)" <<<"${changelog}"; then
    fail "the changelog duplicates a PR reference"
fi
if grep -q -- "— @" <<<"${changelog}"; then
    fail "the changelog should not attribute authors"
fi
python3 - "${state}" <<'PY'
import json
import re
import sys

state = json.load(open(sys.argv[1], encoding="utf-8"))
drafts = [release for release in state["releases"] if release["draft"]]
assert len(drafts) == 1, drafts
assert drafts[0]["tag_name"] == "v0.1.8", drafts
body = drafts[0]["body"]
assert "## ✨ Features" in body, body
assert "Hidden feature" in body, body
assert "zerodeck-assets" in body, body
assert not re.search(r"(?m)^- [^\n]+\n\n- ", body), body
assert "<details>" in body, body
assert "<summary>🛠️ Release Tooling</summary>" in body, body
assert "New release train" in body, body
assert "(#70)" not in body, body
assert "(#71)" not in body, body
assert "## 👥 Contributors" not in body, body
assert "[Changelog](https://github.com/fixture/repo/blob/v0.1.8/CHANGELOG.md)" in body, body
assert "[Compare](https://github.com/fixture/repo/compare/v0.1.4...v0.1.8)" in body, body
assert state["dispatches"][-1]["inputs"]["operation"] == "prepare", state["dispatches"]
assert state["dispatches"][-1]["inputs"]["channel"] == "stable", state["dispatches"]
PY

# Bot accounts (release automation) are not people and must not be listed as contributors.
python3 - "${repo_root}" <<'PY'
import sys

sys.path.insert(0, sys.argv[1] + "/deploy/update")
import release

body = release.compose_body(
    channel="stable",
    repo="fixture/repo",
    version="0.1.8",
    tag="v0.1.8",
    source="a" * 40,
    previous_tag="v0.1.4",
    changes="## 👥 Contributors\n\n- @github-actions[bot]\n- @ygorsimoes\n",
    highlights="",
)
assert "github-actions[bot]" not in body, body
assert "@ygorsimoes" in body, body
assert body.count("## 👥 Contributors") == 1, body

bot_only = release.compose_body(
    channel="stable",
    repo="fixture/repo",
    version="0.1.8",
    tag="v0.1.8",
    source="a" * 40,
    previous_tag="v0.1.4",
    changes="## 👥 Contributors\n\n- @github-actions[bot]\n",
    highlights="",
)
assert "## 👥 Contributors" not in bot_only, bot_only
PY

# --- resume: same source/tag reuses the draft --------------------------------
# The dispatcher checkout fetches tags; reproduce that so v0.1.8 is visible locally.
git -C "${work}" fetch --quiet --tags origin
resumed="$("${release_py[@]}" cut --channel stable --operation prepare --sha "${source}" --offline)"
python3 - "${resumed}" "${state}" <<'PY'
import json
import sys

resumed = json.loads(sys.argv[1])
state = json.load(open(sys.argv[2], encoding="utf-8"))
assert resumed["tag"] == "v0.1.8", resumed
assert resumed.get("resumed") is True, resumed
assert len([r for r in state["releases"] if r["tag_name"] == "v0.1.8"]) == 1, state
PY

# --- a second candidate is blocked globally ---------------------------------
echo test >>"${work}/Cargo.toml"
git -C "${work}" commit --quiet -am "feat: another change"
echo tooling >>"${work}/Cargo.toml"
git -C "${work}" commit --quiet -am "fix(release): beta tooling (#72)"
git -C "${work}" push --quiet origin main
source2="$(git -C "${work}" rev-parse HEAD)"
blocked="$("${release_py[@]}" plan --channel beta --sha "${source2}" || true)"
python3 - "${blocked}" <<'PY'
import json
import sys

plan = json.loads(sys.argv[1])
assert plan["blocked_reason"], plan
assert "v0.1.8" in plan["blocked_reason"], plan
PY

# --- publish operation dispatches the prepared candidate ---------------------
published="$("${release_py[@]}" cut --channel stable --operation publish --offline)"
python3 - "${published}" "${state}" <<'PY'
import json
import sys

published = json.loads(sys.argv[1])
state = json.load(open(sys.argv[2], encoding="utf-8"))
assert published["tag"] == "v0.1.8", published
assert state["dispatches"][-1]["inputs"]["operation"] == "publish", state["dispatches"]
PY

# --- publish honors an explicit version for the candidate -------------------
versioned="$("${release_py[@]}" cut --channel stable --operation publish --version 0.1.8 --offline)"
python3 - "${versioned}" <<'PY'
import json
import sys

published = json.loads(sys.argv[1])
assert published["tag"] == "v0.1.8", published
PY

# --- publish reconciles an already published release ------------------------
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
for release in state["releases"]:
    if release["tag_name"] == "v0.1.8":
        release["draft"] = False
        release["immutable"] = True
json.dump(state, open(path, "w", encoding="utf-8"))
PY
reconciled="$("${release_py[@]}" cut --channel stable --operation publish --offline)"
python3 - "${reconciled}" "${state}" <<'PY'
import json
import sys

reconciled = json.loads(sys.argv[1])
state = json.load(open(sys.argv[2], encoding="utf-8"))
assert reconciled["tag"] == "v0.1.8", reconciled
assert state["dispatches"][-1]["inputs"]["operation"] == "publish", state["dispatches"]
PY

# --- beta cut uses testing.json for the channel guard -----------------------
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
state["channels"]["testing.json"] = {
    "version": "0.1.8",
    "target": "v0.1.8/zerodeck-v0.1.8-linux-x86_64.managed.tar.gz",
}
json.dump(state, open(path, "w", encoding="utf-8"))
PY
beta_cut="$("${release_py[@]}" cut --channel beta --operation prepare --sha "${source2}" --offline)"
python3 - "${beta_cut}" "${state}" <<'PY'
import json
import sys

cut = json.loads(sys.argv[1])
state = json.load(open(sys.argv[2], encoding="utf-8"))
assert cut["tag"] == "v0.1.9-beta.1", cut
assert state["dispatches"][-1]["inputs"]["channel"] == "beta", state["dispatches"]
assert state["dispatches"][-1]["inputs"]["operation"] == "prepare", state["dispatches"]
assert any(r["tag_name"] == "v0.1.9-beta.1" and r["draft"] for r in state["releases"]), state
PY
markers_wanted=$'Cargo.lock\nCargo.toml\nDockerfile\nfrontend/package.json\nfuzz/Cargo.lock\nhosts/python/pyproject.toml'
beta_sha="$(git -C "${origin}" rev-parse 'refs/tags/v0.1.9-beta.1^{commit}')"
assert_eq "$(git -C "${origin}" for-each-ref --format='%(refname)' refs/heads)" "refs/heads/main"
beta_changed="$(git -C "${origin}" diff --name-only "${beta_sha}^" "${beta_sha}" | LC_ALL=C sort)"
assert_eq "${beta_changed}" "${markers_wanted}"
python3 - "${state}" <<'PY'
import json
import sys

state = json.load(open(sys.argv[1], encoding="utf-8"))
body = next(r["body"] for r in state["releases"] if r["tag_name"] == "v0.1.9-beta.1")
assert "## ✨ Features" in body, body
assert "Pre-release" in body, body
assert "zerodeck-assets" in body, body
assert "CHANGELOG.md" not in body, body
assert "🛠️ Release Tooling" in body, body
assert "Beta tooling" in body, body
assert "(#72)" not in body, body
assert "[Compare](https://github.com/fixture/repo/compare/" in body, body
PY

# --- publish fails closed when more than one draft is active -----------------
python3 - "${state}" <<'PY'
import json
import sys

path = sys.argv[1]
state = json.load(open(path, encoding="utf-8"))
for tag in ("v0.1.10-beta.1", "v0.1.10-beta.2"):
    state["releases"].append({
        "id": 90 + len(state["releases"]),
        "tag_name": tag,
        "target_commitish": "a" * 40,
        "draft": True,
        "prerelease": True,
    })
json.dump(state, open(path, "w", encoding="utf-8"))
PY
if "${release_py[@]}" cut --channel beta --operation publish --offline >"${tmp}/multi.log" 2>&1; then
    fail "publish accepted multiple active drafts"
fi
grep -q "more than one active draft candidate" "${tmp}/multi.log"

# The dispatcher checkout fetches tags; reproduce that for the new beta tag.
git -C "${work}" fetch --quiet --tags origin

# --- beta channel guard reads testing.json, not beta.json -------------------
channels_state="${tmp}/channels-state.json"
cat >"${channels_state}" <<'JSON'
{
  "next_id": 100,
  "releases": [
    {"id": 80, "tag_name": "v0.1.8", "draft": false, "prerelease": false, "immutable": true, "assets": []},
    {"id": 81, "tag_name": "v0.1.9-beta.1", "draft": false, "prerelease": true, "immutable": true, "assets": []}
  ],
  "channels": {
    "stable.json": {"version": "0.1.4", "target": "v0.1.4/zerodeck-v0.1.4-linux-x86_64.managed.tar.gz"},
    "testing.json": {"version": "0.1.4", "target": "v0.1.4/zerodeck-v0.1.4-linux-x86_64.managed.tar.gz"}
  },
  "dispatches": []
}
JSON
FAKE_GH_STATE="${channels_state}"
export FAKE_GH_STATE
blocked_stable="$("${release_py[@]}" plan --channel stable --sha "${source2}" || true)"
blocked_beta="$("${release_py[@]}" plan --channel beta --sha "${source2}" || true)"
python3 - "${blocked_stable}" "${blocked_beta}" <<'PY'
import json
import sys

stable = json.loads(sys.argv[1])
beta = json.loads(sys.argv[2])
assert "stable channel still selects v0.1.4" in stable["blocked_reason"], stable
assert "beta channel still selects v0.1.4" in beta["blocked_reason"], beta
PY

# --- verify maps beta to testing.json and stable to stable.json -------------
verify_state="${tmp}/verify-state.json"
cat >"${verify_state}" <<'JSON'
{
  "next_id": 100,
  "releases": [
    {"id": 80, "tag_name": "v0.1.8", "draft": false, "prerelease": false, "immutable": true, "assets": []},
    {"id": 81, "tag_name": "v0.1.9-beta.1", "draft": false, "prerelease": true, "immutable": true, "assets": []}
  ],
  "channels": {
    "stable.json": {"version": "0.1.8", "target": "v0.1.8/zerodeck-v0.1.8-linux-x86_64.managed.tar.gz"},
    "testing.json": {"version": "0.1.9-beta.1", "target": "v0.1.9-beta.1/zerodeck-v0.1.9-beta.1-linux-x86_64.managed.tar.gz"}
  },
  "dispatches": []
}
JSON
FAKE_GH_STATE="${verify_state}"
export FAKE_GH_STATE
"${release_py[@]}" verify --channel stable --operation publish --tag v0.1.8 --release-id 80 >/dev/null
"${release_py[@]}" verify --channel beta --operation publish --tag v0.1.9-beta.1 --release-id 81 >/dev/null

echo "release train test passed"
