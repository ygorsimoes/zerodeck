#!/usr/bin/env bash
# Cut a Beta prerelease from a reviewed commit on main.
#
# The version is derived, not typed: the base is the version the open Release Please PR will ship,
# and N continues the existing `v<base>-beta.N` tags. Re-running the same source commit resumes the
# unfinished tag and draft instead of burning a number, and a published beta is never rebuilt.
#
# The workflow calls this script; `deploy/update/tests/cut-beta.sh` drives it against a local bare
# `origin` and a fake `gh`, which is why the cut logic lives here and not inline in the YAML.
set -euo pipefail

repo=""
root="."
version=""
sha=""
publish="true"
gh_bin="${GH_BIN:-gh}"
workflow="release-please.yml"
output="${GITHUB_OUTPUT:-}"
pr_branch="release-please--branches--main"
markers=(Cargo.toml Cargo.lock fuzz/Cargo.lock Dockerfile frontend/package.json hosts/python/pyproject.toml)
bot_name="github-actions[bot]"
bot_email="41898282+github-actions[bot]@users.noreply.github.com"

usage() {
    cat >&2 <<'EOF'
usage: cut-beta.sh --repo <owner/repo> [options]

  --repo <owner/repo>   repository the draft and the pipeline live in (required)
  --root <dir>          checkout to cut from (default: .)
  --version <version>    explicit X.Y.Z-beta.N; empty derives it from the release PR
  --sha <commit>        reviewed commit on main (default: origin/main)
  --publish <bool>      forward to the release pipeline (default: true)
  --workflow <file>     workflow to dispatch (default: release-please.yml)
  --gh <path>           gh executable (default: gh)
  --output <path>       append tag/version/beta_sha/release_id/resumed (default: $GITHUB_OUTPUT)
EOF
    exit 2
}

die() {
    echo "cut-beta: $*" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --repo) repo="${2:-}"; shift 2 ;;
        --root) root="${2:-}"; shift 2 ;;
        --version) version="${2:-}"; shift 2 ;;
        --sha) sha="${2:-}"; shift 2 ;;
        --publish) publish="${2:-}"; shift 2 ;;
        --workflow) workflow="${2:-}"; shift 2 ;;
        --gh) gh_bin="${2:-}"; shift 2 ;;
        --output) output="${2:-}"; shift 2 ;;
        --help|-h) usage ;;
        *) usage ;;
    esac
done

[[ -n "${repo}" && -d "${root}" ]] || usage
[[ "${publish}" == "true" || "${publish}" == "false" ]] || usage
[[ -n "${GH_TOKEN:-}" ]] || die "GH_TOKEN is required for the authenticated push"
gh_bin="$(command -v -- "${gh_bin}")" || die "gh executable not found"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

release_state() {
    python3 - "${releases_json}" "$1" <<'PY'
import json
import sys

raw, tag = sys.argv[1:3]
for release in json.loads(raw):
    if release.get("tag_name") == tag:
        print("published" if not release.get("draft") else "draft")
        break
else:
    print("none")
PY
}

release_id_for() {
    python3 - "${releases_json}" "$1" <<'PY'
import json
import sys

raw, tag = sys.argv[1:3]
for release in json.loads(raw):
    if release.get("tag_name") == tag:
        print(release.get("id", ""))
        break
PY
}

has_tag() {
    local needle="$1" line
    while IFS= read -r line; do
        [[ "${line}" == "${needle}" ]] && return 0
    done <<<"${tag_list}"
    return 1
}

declared_version() {
    git -C "${root}" show "$1:Cargo.toml" 2>/dev/null |
        sed -n 's/^version = "\([^"]*\)" # x-release-please-version$/\1/p' | head -n 1
}

tag_source() {
    local parents
    parents="$(git -C "${root}" rev-list --parents -n 1 "$1")"
    # A generated beta commit has exactly one parent: the reviewed source commit.
    set -- ${parents}
    [[ $# -eq 2 ]] || return 1
    echo "$2"
}

fetch_tag() {
    git -C "${root}" fetch --quiet --no-tags origin "+refs/tags/$1:refs/tags/$1" ||
        die "tag $1 exists but cannot be fetched"
    git -C "${root}" rev-parse "refs/tags/$1^{commit}"
}

write_outputs() {
    [[ -n "${output}" ]] || return 0
    {
        echo "tag=${tag}"
        echo "version=${version}"
        echo "beta_sha=${beta_sha}"
        echo "release_id=${release_id}"
        echo "resumed=${resumed}"
    } >>"${output}"
}

git -C "${root}" fetch --quiet --no-tags origin '+refs/heads/main:refs/remotes/origin/main' ||
    die "cannot fetch main"
main_sha="$(git -C "${root}" rev-parse refs/remotes/origin/main)"
sha="${sha:-${main_sha}}"
[[ "${sha}" =~ ^[0-9a-f]{40}$ ]] || die "sha must be a full 40-character commit"
git -C "${root}" cat-file -e "${sha}^{commit}" 2>/dev/null || die "commit ${sha} is not available"
git -C "${root}" merge-base --is-ancestor "${sha}" refs/remotes/origin/main ||
    die "commit ${sha} is not on main; never cut a beta from an unreviewed branch"

pr_json="$("${gh_bin}" pr list --repo "${repo}" --head "${pr_branch}" --state open --json number)" ||
    die "cannot query the release PR"
pr_count="$(printf '%s' "${pr_json}" |
    python3 -c 'import json,sys; print(len(json.load(sys.stdin)))')" ||
    die "unexpected gh pr list output"
[[ "${pr_count}" =~ ^[0-9]+$ ]] || die "unexpected release PR count: ${pr_count}"

next_version=""
if [[ "${pr_count}" -gt 0 ]]; then
    git -C "${root}" fetch --quiet --no-tags origin \
        "+refs/heads/${pr_branch}:refs/remotes/origin/${pr_branch}" ||
        die "the release PR branch cannot be fetched"
    next_version="$(git -C "${root}" show "refs/remotes/origin/${pr_branch}:Cargo.toml" 2>/dev/null |
        sed -n 's/^version = "\([^"]*\)" # x-release-please-version$/\1/p' | head -n 1)"
    [[ "${next_version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] ||
        die "cannot read the next Stable version from ${pr_branch}:Cargo.toml"
fi

releases_json="$("${gh_bin}" api "repos/${repo}/releases?per_page=100")" || die "cannot list releases"
latest_stable="$(python3 - "${releases_json}" <<'PY'
import json
import re
import sys

pattern = re.compile(r"v(\d+)\.(\d+)\.(\d+)$")
best = None
for release in json.loads(sys.argv[1]):
    if release.get("draft") or release.get("prerelease"):
        continue
    match = pattern.fullmatch(release.get("tag_name") or "")
    if match:
        core = tuple(int(part) for part in match.groups())
        if best is None or core > best:
            best = core
print(".".join(str(part) for part in best) if best else "")
PY
)"

if [[ -n "${version}" ]]; then
    [[ "${version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-beta\.[1-9][0-9]*$ ]] ||
        die "expected a version like 0.1.8-beta.1, got '${version}'"
    base="${version%%-*}"
    if [[ -n "${next_version}" && "${base}" != "${next_version}" ]]; then
        die "beta base ${base} does not match the next Stable ${next_version} from the open Release Please PR"
    fi
else
    [[ -n "${next_version}" ]] ||
        die "no open Release Please PR: the next Stable version is unknown; pass --version to override"
    base="${next_version}"
fi

if [[ -n "${latest_stable}" ]] &&
    ! python3 -c 'import sys; a=tuple(map(int,sys.argv[1].split("."))); b=tuple(map(int,sys.argv[2].split("."))); raise SystemExit(0 if a>b else 1)' \
        "${base}" "${latest_stable}"; then
    die "the beta base ${base} must be newer than the latest published Stable ${latest_stable}"
fi

tag_list="$(git -C "${root}" ls-remote --tags origin "refs/tags/v${base}-beta.*" 2>/dev/null |
    awk '{print $2}' | sed -e 's#^refs/tags/##' -e 's#\^{}$##')" || die "cannot list beta tags"
max_n="$(python3 - "${base}" "${tag_list}" <<'PY'
import re
import sys

base, block = sys.argv[1], sys.argv[2]
pattern = re.compile(r"^v" + re.escape(base) + r"-beta\.([1-9][0-9]*)$")
numbers = [int(match.group(1)) for line in block.splitlines() if (match := pattern.fullmatch(line.strip()))]
print(max(numbers) if numbers else 0)
PY
)"
[[ "${max_n}" =~ ^[0-9]+$ ]] || die "unexpected beta tag inventory: ${tag_list}"

resumed="false"
release_id=""
tag=""

if [[ -n "${version}" ]]; then
    tag="v${version}"
    if has_tag "${tag}"; then
        tag_sha="$(fetch_tag "${tag}")"
        declared="$(declared_version "${tag_sha}")"
        [[ "${declared}" == "${version}" ]] ||
            die "tag ${tag} carries version '${declared}', not '${version}'"
        state="$(release_state "${tag}")"
        [[ "${state}" != "published" ]] ||
            die "release ${tag} is already published; a published release is immutable"
        cut_from="$(tag_source "${tag_sha}")" || die "tag ${tag} is not a generated beta commit"
        [[ "${cut_from}" == "${sha}" ]] ||
            die "tag ${tag} was cut from ${cut_from}, not ${sha}; cut a new beta number instead of reusing it"
        release_id="$(release_id_for "${tag}")"
        beta_sha="${tag_sha}"
        resumed="true"
    else
        state="$(release_state "${tag}")"
        [[ "${state}" == "none" ]] ||
            die "release ${tag} exists without its tag; delete it before cutting again"
    fi
fi

if [[ -z "${tag}" && "${max_n}" -eq 0 ]]; then
    version="${base}-beta.1"
    tag="v${version}"
fi

if [[ -z "${tag}" ]]; then
    candidate="${base}-beta.${max_n}"
    tag_sha="$(fetch_tag "v${candidate}")"
    declared="$(declared_version "${tag_sha}")"
    [[ "${declared}" == "${candidate}" ]] ||
        die "tag v${candidate} carries version '${declared}', not '${candidate}'"
    state="$(release_state "v${candidate}")"
    cut_from="$(tag_source "${tag_sha}")" || die "tag v${candidate} is not a generated beta commit"
    if [[ "${state}" == "published" && "${cut_from}" == "${sha}" ]]; then
        version="${candidate}"
        tag="v${version}"
        beta_sha="${tag_sha}"
        release_id="$(release_id_for "${tag}")"
        resumed="true"
        echo "cut-beta: ${sha} is already published as ${tag}; nothing to do"
        write_outputs
        exit 0
    fi
    if [[ "${state}" != "published" && "${cut_from}" == "${sha}" ]]; then
        version="${candidate}"
        tag="v${version}"
        beta_sha="${tag_sha}"
        release_id="$(release_id_for "${tag}")"
        resumed="true"
    else
        version="${base}-beta.$((max_n + 1))"
        tag="v${version}"
    fi
fi

if [[ "${resumed}" != "true" ]]; then
    branch="beta/${tag}"
    git -C "${root}" switch --quiet --create "${branch}" "${sha}" ||
        die "cannot create ${branch} at ${sha}"
    bash "${here}/bump-release-version.sh" "${root}" "${version}" || die "the version bump failed"
    changed="$({
        git -C "${root}" diff --name-only
        git -C "${root}" ls-files --others --exclude-standard
    } | LC_ALL=C sort)"
    expected="$(printf '%s\n' "${markers[@]}" | LC_ALL=C sort)"
    if [[ "${changed}" != "${expected}" ]]; then
        {
            echo "cut-beta: the version bump changed unexpected files:"
            printf '%s\n' "${changed}"
        } >&2
        exit 1
    fi
    git -C "${root}" add -- "${markers[@]}"
    staged="$(git -C "${root}" diff --cached --name-only | LC_ALL=C sort)"
    [[ "${staged}" == "${expected}" ]] ||
        die "the staged files do not match the six release markers"
    if git -C "${root}" diff --cached --quiet; then
        die "the version bump produced no staged changes; refusing to cut an empty commit"
    fi
    git -C "${root}" -c user.name="${bot_name}" -c user.email="${bot_email}" \
        commit --quiet -m "chore(release): cut ${tag}" \
        -m "Generated by cut-beta.sh: prerelease version markers only." ||
        die "cannot commit the version bump"
    beta_sha="$(git -C "${root}" rev-parse HEAD)"
    auth="$(printf 'x-access-token:%s' "${GH_TOKEN}" | base64 | tr -d '\n')"
    git -C "${root}" -c http.extraheader="AUTHORIZATION: basic ${auth}" \
        push --quiet --atomic origin "HEAD:refs/heads/${branch}" "HEAD:refs/tags/${tag}" ||
        die "cannot push ${branch} and ${tag}"
fi

[[ "${beta_sha}" =~ ^[0-9a-f]{40}$ ]] || die "no source commit was resolved"
state="$(release_state "${tag}")"
if [[ "${state}" == "published" ]]; then
    die "release ${tag} is already published; a published release is immutable"
fi

if [[ "${state}" == "draft" ]]; then
    release_id="$(release_id_for "${tag}")"
    [[ "${release_id}" =~ ^[0-9]+$ ]] || die "draft release ${tag} has no numeric id"
else
    body="$(printf '%s\n\n' \
        "Beta build of ${version} from \`${beta_sha}\`." \
        "Opt in on a device with \`install.sh --channel testing\`; this release never enters Stable or \`latest\` on its own." \
        "Validation: GitHub build provenance, the packaged-archive tests and the merge-gating VM scenario set." \
        "A failed run leaves this draft unpublished and can be retried from the same tag.")"
    created="$("${gh_bin}" api --method POST "repos/${repo}/releases" \
        -f tag_name="${tag}" -f target_commitish="${beta_sha}" -f name="${tag}" \
        -f body="${body}" -F draft=true -F prerelease=true)" ||
        die "cannot create the draft release"
    release_id="$(printf '%s' "${created}" |
        python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')" ||
        die "unexpected release response"
    [[ "${release_id}" =~ ^[0-9]+$ ]] || die "draft release id is not numeric: ${release_id}"
fi

"${gh_bin}" workflow run "${workflow}" --repo "${repo}" --ref "${tag}" \
    -f "tag=${tag}" -f "release_id=${release_id}" -F "publish=${publish}" ||
    die "cannot dispatch ${workflow} at ${tag}"

echo "cut-beta: ${tag} at ${beta_sha} (draft ${release_id}); https://github.com/${repo}/actions/workflows/${workflow}"
write_outputs
