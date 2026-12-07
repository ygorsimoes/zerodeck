#!/usr/bin/env bash
# Exercise release-please-guard.sh against release merges, open drafts, older superseded drafts,
# workflow_dispatch refreshes, and API failures.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
guard="${repo_root}/deploy/update/release-please-guard.sh"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-rp-guard-test.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

export FAKE_GH_STATE="${tmp}/state.json"
fake_gh="${tmp}/gh"
cat >"${fake_gh}" <<'PY'
#!/usr/bin/env python3
import base64
import json
import os
import sys

args = sys.argv[1:]
if os.environ.get("FAKE_GH_FAIL") == "1":
    print("HTTP 500: simulated API failure", file=sys.stderr)
    raise SystemExit(1)

state = json.load(open(os.environ["FAKE_GH_STATE"], encoding="utf-8"))

url = None
jq_expr = None
index = 0
while index < len(args):
    item = args[index]
    if item == "--jq":
        jq_expr = args[index + 1]
        index += 2
    elif item == "--paginate":
        index += 1
    elif item == "api":
        index += 1
    elif item.startswith("-"):
        raise SystemExit(f"unsupported flag: {item}")
    else:
        url = item
        index += 1

if url is None:
    raise SystemExit("missing url")

if url.startswith("repos/fixture/repo/contents/.release-please-manifest.json?ref="):
    ref = url.split("ref=", 1)[1]
    version = state["manifests"].get(ref)
    if version is None:
        print("HTTP 404: Not Found", file=sys.stderr)
        raise SystemExit(1)
    encoded = base64.b64encode(json.dumps({".": version}).encode("utf-8")).decode("ascii")
    print(json.dumps({"content": encoded}))
    raise SystemExit(0)

if url.startswith("repos/fixture/repo/commits/"):
    sha = url.rsplit("/", 1)[1]
    parent = state["parents"].get(sha)
    print(json.dumps({"parents": [{"sha": parent}] if parent else []}))
    raise SystemExit(0)

if url == "repos/fixture/repo/releases?per_page=100":
    assert jq_expr == r'.[] | select(.draft == true) | "\(.id)\t\(.tag_name)"', jq_expr
    for release in state["releases"]:
        if release.get("draft") is True:
            print(f"{release['id']}\t{release['tag_name']}")
    raise SystemExit(0)

raise SystemExit(f"unexpected url: {url}")
PY
chmod 0755 "${fake_gh}"

sha_head="1111111111111111111111111111111111111111"
sha_parent="0000000000000000000000000000000000000000"

write_state() {
    python3 - "${FAKE_GH_STATE}" "$1" "$2" "$3" <<'PY'
import json
import sys

path, head_ver, parent_ver, releases_json = sys.argv[1:5]
manifests = {"1111111111111111111111111111111111111111": head_ver}
if parent_ver != "NONE":
    manifests["0000000000000000000000000000000000000000"] = parent_ver
json.dump({
    "manifests": manifests,
    "parents": {"1111111111111111111111111111111111111111": "0000000000000000000000000000000000000000"},
    "releases": json.loads(releases_json),
}, open(path, "w", encoding="utf-8"))
PY
}

run_case() {
    local name="$1" event="$2" expected_skip="$3" expected_draft="$4"
    local out="${tmp}/${name}.out"
    : >"${out}"
    bash "${guard}" --repo fixture/repo --sha "${sha_head}" --event "${event}" \
        --gh "${fake_gh}" --output "${out}" >/dev/null
    grep -qx "skip_pr=${expected_skip}" "${out}" || {
        echo "FAIL ${name}: expected skip_pr=${expected_skip}, got:" >&2
        cat "${out}" >&2
        exit 1
    }
    grep -qx "draft_id=${expected_draft}" "${out}" || {
        echo "FAIL ${name}: expected draft_id=${expected_draft}, got:" >&2
        cat "${out}" >&2
        exit 1
    }
}

# 1. Normal push after v0.1.7 was published: PR creation is allowed.
write_state "0.1.7" "0.1.7" '[{"id": 70, "tag_name": "v0.1.7", "draft": false}]'
run_case "published-normal-push" "push" "false" ""

# 2. Normal push while v0.1.7 is still an unpublished draft: PR creation is skipped.
write_state "0.1.7" "0.1.7" '[{"id": 71, "tag_name": "v0.1.7", "draft": true}]'
run_case "open-draft-blocks-pr" "push" "true" "71"

# 3. Older superseded draft v0.1.5 exists, but current v0.1.7 is published: PR creation is allowed.
write_state "0.1.7" "0.1.7" '[{"id": 50, "tag_name": "v0.1.5", "draft": true}, {"id": 70, "tag_name": "v0.1.7", "draft": false}]'
run_case "older-draft-ignored" "push" "false" ""

# 4. Push that just merged a release PR (0.1.7 -> 0.1.8) skips PR creation even before v0.1.8 draft exists.
write_state "0.1.8" "0.1.7" '[{"id": 70, "tag_name": "v0.1.7", "draft": false}]'
run_case "release-merge-skips-pr" "push" "true" ""

# 5. workflow_dispatch refresh allows PR creation once drafts are cleared.
write_state "0.1.7" "0.1.7" '[{"id": 70, "tag_name": "v0.1.7", "draft": false}]'
run_case "dispatch-refresh-allowed" "workflow_dispatch" "false" ""

# 6. workflow_dispatch still skips PR creation while current draft is open.
write_state "0.1.7" "0.1.7" '[{"id": 71, "tag_name": "v0.1.7", "draft": true}]'
run_case "dispatch-blocked-by-draft" "workflow_dispatch" "true" "71"

# 7. API failure must fail closed.
if FAKE_GH_FAIL=1 bash "${guard}" --repo fixture/repo --sha "${sha_head}" --event push \
    --gh "${fake_gh}" --output "${tmp}/fail.out" >/dev/null 2>&1; then
    echo "FAIL api-error: expected non-zero exit on gh failure" >&2
    exit 1
fi

echo "release-please guard tests passed"
