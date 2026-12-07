#!/usr/bin/env bash
# Keep `bootstrap-sha` in release-please-config.json aligned with the newest published Stable tag.
#
# Release Please drafts do not create git tags until publication. Updating `bootstrap-sha` on the
# release PR branch ensures that even if a future draft is deleted/abandoned without being
# published, Release Please falls back to the latest published Stable commit rather than walking the
# full repository history.
set -euo pipefail

repo=""
config=""
gh_bin="${GH_BIN:-gh}"

usage() {
    cat >&2 <<'EOF'
usage: sync-release-bootstrap.sh --repo <owner/repo> --config <path/to/release-please-config.json>
                                 [--gh <path>]
EOF
    exit 2
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --repo) repo="${2:-}"; shift 2 ;;
        --config) config="${2:-}"; shift 2 ;;
        --gh) gh_bin="${2:-}"; shift 2 ;;
        --help|-h) usage ;;
        *) usage ;;
    esac
done

[[ -n "${repo}" && -n "${config}" ]] || usage
[[ -f "${config}" ]] || {
    echo "sync-release-bootstrap: config not found: ${config}" >&2
    exit 1
}
gh_bin="$(command -v -- "${gh_bin}")" || {
    echo "sync-release-bootstrap: gh executable not found" >&2
    exit 1
}

published_tags="$("${gh_bin}" api --paginate "repos/${repo}/releases?per_page=100" \
    --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name')"

latest_tag="$(python3 - "${published_tags}" <<'PY'
import re
import sys

pattern = re.compile(r"^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
candidates = []
for raw in sys.argv[1].splitlines():
    tag = raw.strip()
    match = pattern.fullmatch(tag)
    if match:
        candidates.append((tuple(int(part) for part in match.groups()), tag))
if candidates:
    print(max(candidates)[1])
PY
)"

if [[ -z "${latest_tag}" ]]; then
    echo "sync-release-bootstrap: no published Stable release found; leaving ${config} unchanged"
    exit 0
fi

latest_sha="$("${gh_bin}" api "repos/${repo}/commits/${latest_tag}" --jq .sha)"
[[ "${latest_sha}" =~ ^[0-9a-f]{40}$ ]] || {
    echo "sync-release-bootstrap: resolved invalid commit SHA for ${latest_tag}: ${latest_sha}" >&2
    exit 1
}

python3 - "${config}" "${latest_tag}" "${latest_sha}" <<'PY'
import json
import sys
from pathlib import Path

config_path = Path(sys.argv[1])
latest_tag, latest_sha = sys.argv[2], sys.argv[3]
document = json.loads(config_path.read_text(encoding="utf-8"))
current_sha = document.get("bootstrap-sha")
if current_sha == latest_sha:
    print(f"sync-release-bootstrap: bootstrap-sha already at {latest_tag} ({latest_sha})")
    raise SystemExit(0)

# Insert bootstrap-sha right after bump-patch-for-minor-pre-major when absent, preserving layout.
updated = {}
inserted = False
for key, value in document.items():
    if key == "bootstrap-sha":
        updated[key] = latest_sha
        inserted = True
        continue
    updated[key] = value
    if key == "bump-patch-for-minor-pre-major" and "bootstrap-sha" not in document:
        updated["bootstrap-sha"] = latest_sha
        inserted = True
if not inserted:
    updated["bootstrap-sha"] = latest_sha

config_path.write_text(json.dumps(updated, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"sync-release-bootstrap: updated bootstrap-sha to {latest_tag} ({latest_sha})")
PY
