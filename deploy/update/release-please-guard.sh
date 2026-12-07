#!/usr/bin/env bash
# Decide whether Release Please may open or update a release PR on this run.
#
# Draft GitHub releases (`"draft": true`) have no git tag until publication. If Release Please runs
# `createPullRequests` while the current manifest version is still an unpublished draft (or in the
# same push that just merged a release PR), it fails to find the tag for the manifest version and
# walks history back past the unreleased draft. Fail closed on API errors and skip PR creation
# whenever a release PR was just merged or the manifest version already has an unpublished draft.
set -euo pipefail

repo=""
sha=""
event=""
gh_bin="${GH_BIN:-gh}"
output="${GITHUB_OUTPUT:-}"

usage() {
    cat >&2 <<'EOF'
usage: release-please-guard.sh --repo <owner/repo> --sha <sha> --event <event>
                               [--gh <path>] [--output <path>]
EOF
    exit 2
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --repo) repo="${2:-}"; shift 2 ;;
        --sha) sha="${2:-}"; shift 2 ;;
        --event) event="${2:-}"; shift 2 ;;
        --gh) gh_bin="${2:-}"; shift 2 ;;
        --output) output="${2:-}"; shift 2 ;;
        --help|-h) usage ;;
        *) usage ;;
    esac
done

[[ -n "${repo}" && -n "${sha}" && -n "${event}" ]] || usage
[[ "${sha}" =~ ^[0-9a-f]{40}$ ]] || {
    echo "release-please-guard: --sha must be a 40-char commit SHA: ${sha}" >&2
    exit 1
}
gh_bin="$(command -v -- "${gh_bin}")" || {
    echo "release-please-guard: gh executable not found" >&2
    exit 1
}

manifest_version_at() {
    local ref="$1" allow_missing="${2:-0}" response stderr_file
    stderr_file="$(mktemp "${TMPDIR:-/tmp}/zerodeck-guard-err.XXXXXX")"
    if ! response="$("${gh_bin}" api "repos/${repo}/contents/.release-please-manifest.json?ref=${ref}" 2>"${stderr_file}")"; then
        if [[ "${allow_missing}" == "1" ]] && grep -qE '(HTTP 404|Not Found)' "${stderr_file}"; then
            rm -f "${stderr_file}"
            return 0
        fi
        cat "${stderr_file}" >&2
        rm -f "${stderr_file}"
        return 1
    fi
    rm -f "${stderr_file}"
    python3 - "${response}" <<'PY'
import base64
import json
import sys

payload = json.loads(sys.argv[1])
content = payload.get("content")
if not isinstance(content, str) or not content:
    raise SystemExit("release-please-guard: manifest contents response has no content")
manifest = json.loads(base64.b64decode(content))
version = manifest.get(".", "")
if not isinstance(version, str) or not version:
    raise SystemExit("release-please-guard: .release-please-manifest.json has no root version")
print(version)
PY
}

manifest_version="$(manifest_version_at "${sha}")"
expected_tag="v${manifest_version}"

release_merge=0
if [[ "${event}" == "push" ]]; then
    commit_json="$("${gh_bin}" api "repos/${repo}/commits/${sha}")"
    parent_sha="$(python3 - "${commit_json}" <<'PY'
import json
import sys

parents = json.loads(sys.argv[1]).get("parents") or []
print(parents[0].get("sha", "") if parents else "")
PY
)"
    if [[ -n "${parent_sha}" ]]; then
        parent_version="$(manifest_version_at "${parent_sha}" 1)"
        if [[ "${parent_version}" != "${manifest_version}" ]]; then
            release_merge=1
        fi
    fi
fi

draft_lines="$("${gh_bin}" api --paginate "repos/${repo}/releases?per_page=100" \
    --jq '.[] | select(.draft == true) | "\(.id)\t\(.tag_name)"')"

draft_id="$(python3 - "${expected_tag}" "${draft_lines}" <<'PY'
import sys

expected, lines = sys.argv[1], sys.argv[2]
for line in lines.splitlines():
    if not line.strip():
        continue
    release_id, _, tag_name = line.partition("\t")
    if tag_name == expected:
        print(release_id)
        break
PY
)"

skip_pr="false"
if [[ "${release_merge}" -eq 1 ]]; then
    skip_pr="true"
    echo "release-please-guard: release bump to ${expected_tag} detected; skipping PR creation in this run"
elif [[ -n "${draft_id}" ]]; then
    skip_pr="true"
    echo "release-please-guard: unpublished draft ${expected_tag} (id ${draft_id}) is still open; skipping PR creation"
    echo "release-please-guard: retry or delete draft ${expected_tag} before opening the next release PR"
else
    echo "release-please-guard: no unresolved draft for ${expected_tag}; allowing release PR check"
fi

write_outputs() {
    cat <<EOF
skip_pr=${skip_pr}
manifest_version=${manifest_version}
expected_tag=${expected_tag}
draft_id=${draft_id}
EOF
}

if [[ -n "${output}" ]]; then
    write_outputs >>"${output}"
else
    write_outputs
fi
