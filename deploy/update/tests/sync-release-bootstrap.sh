#!/usr/bin/env bash
# Exercise sync-release-bootstrap.sh across version selection, draft/prerelease filtering,
# formatting/UTF-8 preservation, idempotency, empty release lists, and API failures.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
tool="${repo_root}/deploy/update/sync-release-bootstrap.sh"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-sync-bootstrap.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

export FAKE_GH_STATE="${tmp}/state.json"
fake_gh="${tmp}/gh"
cat >"${fake_gh}" <<'PY'
#!/usr/bin/env python3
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

if url == "repos/fixture/repo/releases?per_page=100":
    assert jq_expr == ".[] | select(.draft == false and .prerelease == false) | .tag_name", jq_expr
    for release in state["releases"]:
        if release.get("draft") is False and release.get("prerelease") is False:
            print(release["tag_name"])
    raise SystemExit(0)

if url and url.startswith("repos/fixture/repo/commits/"):
    assert jq_expr == ".sha", jq_expr
    tag = url.rsplit("/", 1)[1]
    sha = state["commits"].get(tag)
    if not sha:
        print(f"HTTP 404: unknown tag {tag}", file=sys.stderr)
        raise SystemExit(1)
    print(sha)
    raise SystemExit(0)

raise SystemExit(f"unexpected url: {url}")
PY
chmod 0755 "${fake_gh}"

config="${tmp}/release-please-config.json"
cp "${repo_root}/release-please-config.json" "${config}"

sha_014="915e1b8b8c8d01b18b946b567048d7257d83b3c0"
sha_018="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

# 1. Picks highest published Stable release (ignores v0.1.9 draft and v0.2.0-rc.1 prerelease).
python3 - "${FAKE_GH_STATE}" "${sha_014}" "${sha_018}" <<'PY'
import json
import sys

json.dump({
    "releases": [
        {"tag_name": "v0.1.9", "draft": True, "prerelease": False},
        {"tag_name": "v0.2.0-rc.1", "draft": False, "prerelease": True},
        {"tag_name": "v0.1.8", "draft": False, "prerelease": False},
        {"tag_name": "v0.1.4", "draft": False, "prerelease": False},
    ],
    "commits": {
        "v0.1.4": sys.argv[2],
        "v0.1.8": sys.argv[3],
    },
}, open(sys.argv[1], "w", encoding="utf-8"))
PY

bash "${tool}" --repo fixture/repo --config "${config}" --gh "${fake_gh}" >/dev/null
python3 - "${config}" "${sha_018}" <<'PY'
import json
import sys
from pathlib import Path

raw = Path(sys.argv[1]).read_text(encoding="utf-8")
assert "✨ Features" in raw, "non-ASCII section label was escaped"
doc = json.loads(raw)
assert doc["bootstrap-sha"] == sys.argv[2], doc["bootstrap-sha"]
assert raw == json.dumps(doc, indent=2, ensure_ascii=False) + "\n"
PY

# 2. Idempotent on re-run.
before="$(cat "${config}")"
bash "${tool}" --repo fixture/repo --config "${config}" --gh "${fake_gh}" >/dev/null
[[ "$(cat "${config}")" == "${before}" ]] || {
    echo "FAIL: sync-release-bootstrap was not idempotent" >&2
    exit 1
}

# 3. No published Stable releases leaves config untouched.
python3 - "${FAKE_GH_STATE}" <<'PY'
import json
import sys
json.dump({"releases": [{"tag_name": "v0.1.0", "draft": True, "prerelease": False}], "commits": {}},
          open(sys.argv[1], "w", encoding="utf-8"))
PY
bash "${tool}" --repo fixture/repo --config "${config}" --gh "${fake_gh}" >/dev/null
[[ "$(cat "${config}")" == "${before}" ]] || {
    echo "FAIL: empty published list altered config" >&2
    exit 1
}

# 4. API failure fails closed.
if FAKE_GH_FAIL=1 bash "${tool}" --repo fixture/repo --config "${config}" --gh "${fake_gh}" >/dev/null 2>&1; then
    echo "FAIL: expected non-zero exit on gh failure" >&2
    exit 1
fi

echo "sync-release-bootstrap tests passed"
