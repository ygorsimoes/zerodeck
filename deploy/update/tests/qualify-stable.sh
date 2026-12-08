#!/usr/bin/env bash
# Qualify the exact release archives before the managed archive can enter Stable.
set -euo pipefail

[[ $# -ge 3 && $# -le 7 ]] || {
    echo "usage: qualify-stable.sh <repo> <tag> <output-dir> [release-id source-sha manual-sha256 managed-sha256]" >&2
    exit 2
}
repo="$1"
tag="$2"
out="$3"
release_id="${4:-}"
source_sha_arg="${5:-}"
manual_sha_arg="${6:-}"
managed_sha_arg="${7:-}"
if [[ -n "${release_id}" ]]; then
    [[ "${release_id}" =~ ^[0-9]+$ ]] || { echo "qualify-stable: invalid release id" >&2; exit 2; }
    [[ "${source_sha_arg}" =~ ^[0-9a-f]{40}$ ]] || {
        echo "qualify-stable: a draft qualification needs the exact source SHA" >&2
        exit 2
    }
    [[ "${manual_sha_arg}" =~ ^[0-9a-f]{64}$ && "${managed_sha_arg}" =~ ^[0-9a-f]{64}$ ]] || {
        echo "qualify-stable: a draft qualification needs both expected archive digests" >&2
        exit 2
    }
fi
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
provenance="${here}/../provenance.sh"
gh_bin="$(command -v -- "${GH_BIN:-gh}")"
legacy_tags="v0.1.1 v0.1.2 v0.1.3 v0.1.4"
provenance_ref() {
    local needle="$1" candidate
    for candidate in ${legacy_tags}; do
        [[ "${candidate}" == "${needle}" ]] && { echo "refs/heads/main"; return; }
    done
    echo "refs/tags/${needle}"
}
tag_pattern='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$'
[[ "${tag}" =~ ${tag_pattern} ]] && [[ "${tag}" != v0.0.0 ]] || {
    echo "qualify-stable: expected a v<SemVer> tag with a possible predecessor" >&2
    exit 2
}
# The provenance record names the ref the build ran under: `refs/heads/main` for Stable and
# `refs/tags/<tag>` for a prerelease cut on an explicit tag.
source_ref="${ZERODECK_QUALIFY_SOURCE_REF:-refs/heads/main}"
[[ "${source_ref}" =~ ^refs/(heads|tags)/[A-Za-z0-9._/-]+$ ]] || {
    echo "qualify-stable: invalid source ref: ${source_ref}" >&2
    exit 2
}
if [[ "${source_ref}" == refs/heads/main && " ${legacy_tags} " != *" ${tag} "* ]]; then
    echo "qualify-stable: new releases must be qualified at refs/tags/${tag}; dispatch the workflow at the tag" >&2
    exit 2
fi

# Downloads one release asset by name. A draft is only addressable by release ID, never by tag.
download_asset() {
    local id="$1" name="$2" dest="$3" asset_id
    asset_id="$("${gh_bin}" api "repos/${repo}/releases/${id}/assets?per_page=100" \
        --jq ".[] | select(.name == \"${name}\") | .id")" || return
    [[ "${asset_id}" =~ ^[0-9]+$ ]] || {
        echo "qualify-stable: release ${id} has no asset ${name}" >&2
        return 1
    }
    # Release asset bytes live at /releases/assets/<id>, not under the release-scoped metadata path.
    "${gh_bin}" api "repos/${repo}/releases/assets/${asset_id}" \
        -H "Accept: application/octet-stream" >"${dest}" || return
    [[ -s "${dest}" ]]
}

download_verified() {
    local version_tag="$1" dest="$2"
    shift 2
    local release source_sha pattern asset
    release="$("${gh_bin}" api "repos/${repo}/releases/tags/${version_tag}")" || return
    python3 - "${version_tag}" "${release}" <<'PY' || return
import json
import sys

tag, raw = sys.argv[1:]
release = json.loads(raw)
if (
    release.get("tag_name") != tag
    or release.get("draft")
    or release.get("prerelease")
    or release.get("immutable") is not True
):
    raise SystemExit(f"qualify-stable: {tag} is not a published immutable stable release")
PY
    source_sha="$("${gh_bin}" api "repos/${repo}/commits/${version_tag}" --jq .sha)" || return
    [[ "${source_sha}" =~ ^[0-9a-f]{40}$ ]] || return 1
    mkdir -p "${dest}" || return
    for pattern in "$@"; do
        asset="zerodeck-${version_tag}-linux-x86_64${pattern}.tar.gz"
        "${gh_bin}" release download "${version_tag}" --repo "${repo}" \
            --pattern "${asset}" --dir "${dest}" >&2 || return
        bash "${provenance}" verify-build --repo "${repo}" --file "${dest}/${asset}" \
            --tag "${version_tag}" --source-sha "${source_sha}" \
            --source-ref "$(provenance_ref "${version_tag}")" --gh "${gh_bin}" || return
    done
    printf '%s\n' "${source_sha}"
}

# Downloads the candidate from an unpublished draft by release ID and verifies the same provenance
# record the release workflow attested before upload.
download_candidate() {
    local dest="$1"
    shift
    local release pattern asset
    release="$("${gh_bin}" api "repos/${repo}/releases/${release_id}")" || return
    python3 - "${tag}" "${release}" <<'PY' || return
import json
import sys

tag, raw = sys.argv[1:]
release = json.loads(raw)
if release.get("tag_name") != tag or not release.get("draft"):
    raise SystemExit(f"qualify-stable: release {tag} is not the expected unpublished draft")
PY
    mkdir -p "${dest}" || return
    for pattern in "$@"; do
        asset="zerodeck-${tag}-linux-x86_64${pattern}.tar.gz"
        download_asset "${release_id}" "${asset}" "${dest}/${asset}" || return
        bash "${provenance}" verify-build --repo "${repo}" --file "${dest}/${asset}" \
            --tag "${tag}" --source-sha "${source_sha_arg}" \
            --source-ref "${source_ref}" --gh "${gh_bin}" || return
    done
    printf '%s\n' "${source_sha_arg}"
}

# prepare_installer_bundle <destination>
# Fetches the real published installer asset and the signed Stable manifest with its selected
# archives into the bundle consumed by vm.sh --installer-bundle. Prints the selected Stable tag when a
# bundle is available; returns 1 when Stable or the installer asset does not exist yet.
prepare_installer_bundle() {
    local destination="$1" contents stable_tag
    rm -rf "${destination}"
    mkdir -p "${destination}/metadata" "${destination}/targets" || return 1
    if ! contents="$("${gh_bin}" api "repos/${repo}/contents/stable-install.json?ref=channels" 2>/dev/null)"; then
        return 1
    fi
    python3 - "${destination}/metadata/stable-install.json" "${contents}" <<'PY' || return 1
import base64
import json
import sys

document = json.loads(sys.argv[2])
content = document.get("content")
if not isinstance(content, str) or not content:
    raise SystemExit("channels response has no install manifest content")
open(sys.argv[1], "wb").write(base64.b64decode(content))
PY
    if ! contents="$("${gh_bin}" api "repos/${repo}/contents/stable-install.json.sig?ref=channels" 2>/dev/null)"; then
        echo "qualify-stable: stable-install.json exists without its signature" >&2
        exit 1
    fi
    python3 - "${destination}/metadata/stable-install.json.sig" "${contents}" <<'PY' || return 1
import base64
import json
import sys

document = json.loads(sys.argv[2])
content = document.get("content")
if not isinstance(content, str) or not content:
    raise SystemExit("channels response has no install signature content")
open(sys.argv[1], "wb").write(base64.b64decode(content))
PY
    stable_tag="$(python3 - "${destination}/metadata/stable-install.json" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1], encoding="utf-8"))
if document.get("schema") != 1 or document.get("channel") != "stable":
    raise SystemExit("stable install manifest has an unexpected schema or channel")
tag = document.get("tag")
if not isinstance(tag, str) or not tag:
    raise SystemExit("stable install manifest has no tag")
print(tag)
PY
)" || return 1
    local stable_dir="${destination}/targets/${stable_tag}"
    mkdir -p "${stable_dir}" || return 1
    download_verified "${stable_tag}" "${stable_dir}" "" .managed >/dev/null || return 1
    python3 - "${destination}/metadata/stable-install.json" "${stable_dir}" <<'PY' || return 1
import json
import os
import sys

manifest, targets = sys.argv[1:3]
document = json.load(open(manifest, encoding="utf-8"))
for key in ("manual", "managed"):
    asset = document.get(key)
    if not isinstance(asset, dict):
        raise SystemExit(f"stable install manifest has no {key} asset")
    path = os.path.join(targets, asset.get("name", ""))
    if not os.path.isfile(path):
        raise SystemExit(f"stable install manifest asset is missing: {path}")
    if os.path.getsize(path) != asset.get("size"):
        raise SystemExit(f"stable install manifest size mismatch for {path}")
PY
    local launcher_dir="${destination}/launcher"
    mkdir -p "${launcher_dir}" || return 1
    if [[ -n "${release_id}" ]]; then
        download_asset "${release_id}" install.sh "${launcher_dir}/install.sh" || return 1
        download_asset "${release_id}" install.sh.sha256 "${launcher_dir}/install.sh.sha256" || return 1
    elif ! "${gh_bin}" release download "${tag}" --repo "${repo}" \
        --pattern install.sh --pattern install.sh.sha256 --dir "${launcher_dir}" >&2; then
        echo "qualify-stable: ${tag} has no published installer; skipping the published-installer scenario" >&2
        return 1
    fi
    (cd "${launcher_dir}" && sha256sum --check --strict install.sh.sha256 >/dev/null) || {
        echo "qualify-stable: the published installer does not match install.sh.sha256" >&2
        exit 1
    }
    cp "${launcher_dir}/install.sh" "${destination}/install.sh"
    chmod 0755 "${destination}/install.sh"
    # New installers pin their helper digest. Serve the matching asset from the launcher tag; an
    # older installer has no digest and keeps the legacy shell path.
    if grep -q 'INSTALLER_SHA256="[0-9a-f]\{64\}"' "${destination}/install.sh"; then
        mkdir -p "${destination}/targets/${tag}" || return 1
        if [[ -n "${release_id}" ]]; then
            download_asset "${release_id}" zerodeck-install-linux-x86_64 \
                "${destination}/targets/${tag}/zerodeck-install-linux-x86_64" || return 1
        else
            "${gh_bin}" release download "${tag}" --repo "${repo}" \
                --pattern zerodeck-install-linux-x86_64 \
                --dir "${destination}/targets/${tag}" >&2 || return 1
        fi
    fi
    rm -rf "${launcher_dir}"
    printf '%s\n' "${stable_tag}"
}

candidate_dir="${out}/candidate"
if [[ -n "${release_id}" ]]; then
    source_sha="$(download_candidate "${candidate_dir}" "" .managed)"
else
    source_sha="$(download_verified "${tag}" "${candidate_dir}" "" .managed)"
fi
candidate="${candidate_dir}/zerodeck-${tag}-linux-x86_64.managed.tar.gz"
candidate_manual="${candidate_dir}/zerodeck-${tag}-linux-x86_64.tar.gz"
digest="$(sha256sum "${candidate}" | cut -d' ' -f1)"
if [[ -n "${release_id}" ]] && ! printf '%s  %s\n' \
    "${manual_sha_arg}" "${candidate_manual}" "${managed_sha_arg}" "${candidate}" \
    | sha256sum --check --strict; then
    echo "qualify-stable: draft archive digest differs from the release build" >&2
    exit 1
fi

# Pick the baseline from immutable release history. Stable is only a baseline when its exact
# archive carries a qualification attestation; the mutable channels branch is never consulted.
releases_file="${out}/releases.json"
"${gh_bin}" api "repos/${repo}/releases?per_page=100" >"${releases_file}"
stable_candidates="$(python3 - "${tag}" "${tag_pattern}" "${releases_file}" <<'PY'
import json
import re
import sys

candidate, pattern, path = sys.argv[1:4]
def version(value):
    match = re.fullmatch(pattern, value)
    return tuple(map(int, match.groups()[:3])) if match else ()

current = version(candidate)
entries = []
for release in json.load(open(path, encoding="utf-8")):
    if release.get("draft") or release.get("prerelease") or release.get("immutable") is not True:
        continue
    tag = release.get("tag_name", "")
    previous = version(tag)
    if previous and previous < current:
        entries.append((previous, tag))
for _, tag in sorted(entries, reverse=True):
    print(tag)
PY
)"
baseline_dir="${out}/baseline"
baseline_tag=""
if [[ -n "${stable_candidates}" ]]; then
    while IFS= read -r previous; do
        [[ -n "${previous}" ]] || continue
        if ! download_verified "${previous}" "${baseline_dir}" "" .managed >/dev/null; then
            continue
        fi
        previous_archive="${baseline_dir}/zerodeck-${previous}-linux-x86_64.managed.tar.gz"
        if "${gh_bin}" attestation verify "${previous_archive}" \
            --repo "${repo}" \
            --signer-workflow "${repo}/.github/workflows/qualify-stable.yml" \
            --source-ref refs/heads/main \
            --predicate-type "https://github.com/${repo}/attestations/stable-vm/v1" \
            --deny-self-hosted-runners >/dev/null 2>&1; then
            baseline_tag="${previous}"
            break
        fi
    done <<<"${stable_candidates}"
    if [[ -z "${baseline_tag}" ]]; then
        echo "qualify-stable: no previous Stable release has VM qualification evidence" >&2
        echo "qualify-stable: qualify that release first; a fixture is only allowed for the first release" >&2
        exit 1
    fi
    baseline_kind="release"
else
    baseline_tag="v0.0.0"
    baseline_kind="fixture"
    bash "${here}/build-candidate.sh" "${baseline_tag#v}" "${baseline_dir}" all
fi

installer_bundle=""
if stable_bundle_tag="$(prepare_installer_bundle "${out}/installer-bundle")"; then
    installer_bundle="${out}/installer-bundle"
    echo "qualify-stable: published installer ${tag} -> signed Stable ${stable_bundle_tag}" >&2
else
    echo "qualify-stable: no signed Stable installer bundle; skipping the published-installer scenario" >&2
fi

vm_args=("${baseline_dir}" "${baseline_tag}" "${candidate}" "${digest}" "${candidate_manual}")
if [[ -n "${installer_bundle}" ]]; then
    vm_args+=("${installer_bundle}")
fi
ZERODECK_VM_PROFILE="${ZERODECK_VM_PROFILE:-full}" bash "${here}/vm-ci.sh" "${vm_args[@]}"
printf '%s  %s\n' "${digest}" "${candidate}" | sha256sum --check --status
python3 - "${out}/stable-vm.json" "${tag}" "${source_sha}" "${digest}" \
    "${baseline_tag}" "${baseline_kind}" "${ZERODECK_VM_PROFILE:-full}" <<'PY'
import json
import sys

path, tag, source, sha256, baseline, kind, profile = sys.argv[1:]
with open(path, "w", encoding="utf-8") as output:
    json.dump({
        "tag": tag,
        "sourceCommit": source,
        "archiveSha256": sha256,
        "baselineTag": baseline,
        "baselineKind": kind,
        "result": "passed",
        "qualificationProfile": profile,
    }, output)
PY
