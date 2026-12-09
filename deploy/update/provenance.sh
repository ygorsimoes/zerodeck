#!/usr/bin/env bash
# Central provenance policy for release archives and release-qualification/v2 evidence.
#
# Releases must be signed by the dispatch pipeline and built from the exact tag ref. Qualification
# evidence is produced by `.github/workflows/qualify-release.yml` from protected `main`; the
# candidate's own test code never runs in the qualifying job.
set -euo pipefail

new_build_signer="release-pipeline.yml"
qualification_signer="qualify-release.yml"

usage() {
    cat >&2 <<'EOF'
usage:
  provenance.sh verify-build --repo <owner/repo> --file <archive> --tag <tag> \
      --source-sha <sha> --source-ref <ref> [--gh <path>]
  provenance.sh verify-qualification --repo <owner/repo> --file <archive> --tag <tag> \
      --source-ref <ref> --profile pr|full [--gh <path>]
EOF
    exit 2
}

die() {
    echo "provenance: $*" >&2
    exit 1
}

verify_build() {
    local repo="$1" file="$2" tag="$3" source_sha="$4" source_ref="$5" gh_bin="$6"
    [[ -f "${file}" ]] || die "archive not found: ${file}"
    [[ "${tag}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || die "invalid tag ${tag}"
    [[ "${source_sha}" =~ ^[0-9a-f]{40}$ ]] || die "invalid source sha"
    [[ "${source_ref}" == "refs/tags/${tag}" ]] ||
        die "releases must be verified from refs/tags/${tag}"

    if "${gh_bin}" attestation verify "${file}" \
        --repo "${repo}" \
        --signer-workflow "${repo}/.github/workflows/${new_build_signer}" \
        --source-digest "${source_sha}" \
        --source-ref "${source_ref}" \
        --deny-self-hosted-runners >/dev/null; then
        return 0
    fi
    die "no accepted build provenance for ${tag}"
}

verify_qualification() {
    local repo="$1" file="$2" tag="$3" source_ref="$4" profile="$5" gh_bin="$6"
    [[ -f "${file}" ]] || die "archive not found: ${file}"
    [[ "${profile}" == pr || "${profile}" == full ]] || die "profile must be pr or full"
    [[ "${source_ref}" == "refs/tags/${tag}" ]] ||
        die "qualification evidence must be from refs/tags/${tag}"

    local json digest
    json="$(mktemp "${TMPDIR:-/tmp}/zerodeck-provenance.XXXXXX")"
    trap 'rm -f "${json}"' RETURN
    if ! "${gh_bin}" attestation verify "${file}" \
        --repo "${repo}" \
        --signer-workflow "${repo}/.github/workflows/${qualification_signer}" \
        --source-ref "${source_ref}" \
        --predicate-type "https://github.com/${repo}/attestations/release-qualification/v2" \
        --format json \
        --deny-self-hosted-runners >"${json}"; then
        die "no release-qualification/v2 attestation for ${tag}"
    fi
    digest="$(python3 - "${file}" <<'PY'
import hashlib
import sys
print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())
PY
)"
    python3 - "${json}" "${tag}" "${profile}" "${digest}" <<'PY'
import json
import sys

path, tag, profile, digest = sys.argv[1:5]


def find(value, key):
    if isinstance(value, dict):
        if key in value:
            return value[key]
        for item in value.values():
            found = find(item, key)
            if found is not None:
                return found
    elif isinstance(value, list):
        for item in value:
            found = find(item, key)
            if found is not None:
                return found
    return None


try:
    payload = json.load(open(path, encoding="utf-8"))
except json.JSONDecodeError as error:
    raise SystemExit(f"provenance: invalid attestation JSON: {error}")

actual_tag = find(payload, "tag")
actual_profile = find(payload, "profile")
actual_digest = find(payload, "managedSha256") or find(payload, "archiveSha256")
if actual_tag not in (None, tag):
    raise SystemExit(f"provenance: qualification attestation names {actual_tag}, expected {tag}")
if actual_digest not in (None, digest):
    raise SystemExit("provenance: qualification attestation is for a different managed digest")
if actual_profile is None:
    raise SystemExit("provenance: qualification evidence has no profile")
if actual_profile != profile:
    raise SystemExit(f"provenance: qualification profile is {actual_profile}, expected {profile}")
PY
}

command="${1:-}"
[[ $# -ge 1 ]] || usage
shift
repo="" file="" tag="" source_sha="" source_ref="" profile="" gh_bin="${GH_BIN:-gh}"
while [[ $# -gt 0 ]]; do
    case "$1" in
        --repo) repo="${2:-}"; shift 2 ;;
        --file) file="${2:-}"; shift 2 ;;
        --tag) tag="${2:-}"; shift 2 ;;
        --source-sha) source_sha="${2:-}"; shift 2 ;;
        --source-ref) source_ref="${2:-}"; shift 2 ;;
        --profile) profile="${2:-}"; shift 2 ;;
        --gh) gh_bin="${2:-}"; shift 2 ;;
        --help|-h) usage ;;
        *) usage ;;
    esac
done
[[ -n "${repo}" && -n "${file}" && -n "${tag}" ]] || usage
gh_bin="$(command -v -- "${gh_bin}")" || die "gh executable not found"

case "${command}" in
    verify-build)
        [[ -n "${source_sha}" && -n "${source_ref}" ]] || usage
        verify_build "${repo}" "${file}" "${tag}" "${source_sha}" "${source_ref}" "${gh_bin}"
        ;;
    verify-qualification)
        [[ -n "${source_ref}" && -n "${profile}" ]] || usage
        verify_qualification "${repo}" "${file}" "${tag}" "${source_ref}" "${profile}" "${gh_bin}"
        ;;
    *) usage ;;
esac
