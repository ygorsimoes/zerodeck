#!/usr/bin/env bash
# Keep the signed `stable` and `testing` channel documents in step with published releases.
#
#   update-channels.sh <repository> <channels-dir> <signing-key.pem>
#
# Stable follows the newest published, immutable, non-prerelease release that already has a VM
# qualification attestation for its exact managed archive. It never reads the mutable channels
# branch to choose a target, so a rewrite there cannot redirect signing or downgrade Stable.
# Testing follows the newest published immutable release of any kind, qualified or not.
set -euo pipefail

[[ $# -eq 3 ]] || {
    echo "usage: update-channels.sh <owner/repo> <channels-dir> <signing-key.pem>" >&2
    exit 2
}
repository="$1"
dir="$2"
key="$3"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
gh_bin="$(command -v -- "${GH_BIN:-gh}")"
work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-channels.XXXXXX")"
trap 'rm -rf "${work}"' EXIT
mkdir -p "${dir}"

releases_file="${work}/releases.json"
"${gh_bin}" api "repos/${repository}/releases?per_page=100" >"${releases_file}"

# Published immutable release tags. Stable excludes prereleases and sorts by SemVer; Testing keeps
# every published release and sorts by full SemVer (a stable release outranks its prereleases).
release_tags() {
    local channel="$1"
    python3 - "${channel}" "${releases_file}" <<'PY'
import json
import re
import sys

channel, path = sys.argv[1:3]
stable_pattern = re.compile(r"^v(\d+)\.(\d+)\.(\d+)(?:\+[0-9A-Za-z.-]+)?$")
any_pattern = re.compile(r"^v(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$")


def sort_key(match):
    core = tuple(int(part) for part in match.groups()[:3])
    pre = match.group(4) if match.re.groups >= 4 else None
    if pre is None:
        return (*core, 1, ())
    identifiers = []
    for part in pre.split("."):
        identifiers.append((0, int(part)) if part.isdigit() else (1, part))
    return (*core, 0, tuple(identifiers))


entries = []
for release in json.load(open(path, encoding="utf-8")):
    if release.get("draft") or release.get("immutable") is not True:
        continue
    tag = release.get("tag_name", "")
    prerelease = bool(release.get("prerelease")) or "-" in tag
    match = any_pattern.fullmatch(tag)
    if not match:
        continue
    if channel == "stable":
        if prerelease or not stable_pattern.fullmatch(tag):
            continue
        entries.append(((tuple(int(part) for part in match.groups()[:3])), tag))
    else:
        entries.append((sort_key(match), tag))
for _, tag in sorted(entries, key=lambda entry: entry[0], reverse=True):
    print(tag)
PY
}

# Writes the signed, release-specific install authorization next to the channel documents.
# It binds the immutable tag to the exact archives and installer assets, so a versioned launcher
# does not depend on the mutable channel pointer and keeps working after Stable advances.
write_install_descriptor() {
    local tag="$1" source_sha="$2" managed="$3" manual="$4" release_dir assets
    local version build_id expires size digest name
    release_dir="${dir}/releases/${tag}"
    assets="${work}/assets-${tag}"
    rm -rf "${assets}"
    mkdir -p "${release_dir}" "${assets}" || return
    for name in install.sh ZeroDeck-Install.desktop zerodeck-install-linux-x86_64; do
        "${gh_bin}" release download "${tag}" --repo "${repository}" \
            --pattern "${name}" --dir "${assets}" >&2 || return
    done
    version="${tag#v}"
    build_id="$(tar -xOzf "${managed}" release.json | python3 -c 'import json,sys; print(json.load(sys.stdin)["build_id"])')" || return
    expires="$(( $(date +%s) + 15552000 ))"
    python3 - "${release_dir}/install-release.json" "${tag}" "${version}" "${build_id}" \
        "${source_sha}" "${expires}" "${managed}" "${manual}" "${assets}" <<'PY'
import hashlib
import json
import os
import sys

path, tag, version, build_id, source_sha, expires, managed, manual, assets = sys.argv[1:10]


def asset(name):
    file_path = os.path.join(assets, name)
    digest = hashlib.sha256(open(file_path, "rb").read()).hexdigest()
    return {"name": name, "digest": digest, "size": os.path.getsize(file_path)}


def archive(file_path):
    digest = hashlib.sha256(open(file_path, "rb").read()).hexdigest()
    return {
        "name": os.path.basename(file_path),
        "digest": digest,
        "size": os.path.getsize(file_path),
    }


document = {
    "schema": 1,
    "tag": tag,
    "version": version,
    "build_id": build_id,
    "source_sha": source_sha,
    "expires": int(expires),
    "sequence": int(__import__("time").time()),
    "manual": archive(manual),
    "managed": archive(managed),
    "installer": asset("install.sh"),
    "launcher": asset("ZeroDeck-Install.desktop"),
    "helper": asset("zerodeck-install-linux-x86_64"),
}
with open(path, "w", encoding="utf-8") as handle:
    json.dump(document, handle, indent=2)
    handle.write("\n")
PY
    sign_descriptor "${release_dir}/install-release.json"
}

sign_descriptor() {
    local descriptor="$1"
    "${OPENSSL_BIN:-openssl}" pkeyutl -sign -rawin -inkey "${key}" \
        -in "${descriptor}" -out "${descriptor}.sig.bin" || return
    python3 - "${descriptor}.sig.bin" "${descriptor}.sig" <<'PY'
import sys

raw = open(sys.argv[1], "rb").read()
if len(raw) != 64:
    raise SystemExit("update-channels: expected a 64-byte install descriptor signature")
open(sys.argv[2], "w").write(raw.hex() + "\n")
PY
    rm -f "${descriptor}.sig.bin"
}

# Renews descriptors that are close to expiry for immutable releases that are still published. The
# descriptor fields (and therefore the digests it authorizes) do not change; only expiry/sequence do.
refresh_install_descriptors() {
    local descriptor tag now expires release
    now="$(date +%s)"
    for descriptor in "${dir}"/releases/*/install-release.json; do
        [[ -f "${descriptor}" ]] || continue
        tag="$(basename "$(dirname "${descriptor}")")"
        expires="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["expires"])' "${descriptor}")" || continue
        (( expires - now > 2592000 )) && continue
        release="$("${gh_bin}" api "repos/${repository}/releases/tags/${tag}" 2>/dev/null)" || continue
        python3 - "${tag}" "${release}" <<'PY' || continue
import json
import sys

tag, raw = sys.argv[1:]
release = json.loads(raw)
if release.get("tag_name") != tag or release.get("draft") or release.get("immutable") is not True:
    raise SystemExit(1)
PY
        python3 - "${descriptor}" "$(( now + 15552000 ))" "${now}" <<'PY'
import json
import sys

path, expires, sequence = sys.argv[1:4]
document = json.load(open(path, encoding="utf-8"))
document["expires"] = int(expires)
document["sequence"] = int(sequence)
with open(path, "w", encoding="utf-8") as handle:
    json.dump(document, handle, indent=2)
    handle.write("\n")
PY
        sign_descriptor "${descriptor}" || return
        echo "update-channels: renewed install descriptor for ${tag}" >&2
    done
}

refresh_install_descriptors

sign_release() {
    local channel="$1" tag="$2" sequence="$3" asset manual_asset source_sha
    asset="zerodeck-${tag}-linux-x86_64.managed.tar.gz"
    manual_asset="zerodeck-${tag}-linux-x86_64.tar.gz"
    "${gh_bin}" release download "${tag}" --repo "${repository}" --pattern "${asset}" \
        --dir "${work}" --clobber >&2 || return
    "${gh_bin}" release download "${tag}" --repo "${repository}" --pattern "${manual_asset}" \
        --dir "${work}" --clobber >&2 || return
    source_sha="$("${gh_bin}" api "repos/${repository}/commits/${tag}" --jq .sha)" || return
    bash "${here}/sign-channel.sh" \
        --archive "${work}/${asset}" --manual "${work}/${manual_asset}" --tag "${tag}" \
        --channel "${channel}" \
        --repository "${repository}" --source-sha "${source_sha}" \
        --sequence "${sequence}" --key "${key}" --out "${dir}" || return
    if ! write_install_descriptor "${tag}" "${source_sha}" "${work}/${asset}" \
        "${work}/${manual_asset}"; then
        # Historical releases without the installer assets keep their signed channel entry; their
        # launchers predate descriptor verification.
        echo "update-channels: ${tag} has no installer assets; channel signed without a descriptor" >&2
    fi
}

changed=0
sequence="$(date +%s)"
stable_tags="$(release_tags stable)"
testing_tags="$(release_tags testing)"
stable_signed=0
while IFS= read -r tag; do
    [[ -n "${tag}" ]] || continue
    if sign_release stable "${tag}" "${sequence}"; then
        stable_signed=1
        changed=1
        break
    else
        result=$?
        [[ "${result}" -eq 33 ]] || exit "${result}"
        echo "update-channels: ${tag} has no verified Stable VM evidence yet" >&2
    fi
done <<<"${stable_tags}"
if [[ "${stable_signed}" -eq 0 ]]; then
    echo "update-channels: no qualified Stable release is available; leaving Stable unchanged" >&2
fi

testing_tag="$(sed -n '1p' <<<"${testing_tags}")"
if [[ -z "${testing_tag}" ]]; then
    echo "update-channels: no published immutable release for Testing; leaving it alone" >&2
else
    sign_release testing "${testing_tag}" "${sequence}"
    changed=1
fi
refresh_install_descriptors
echo "update-channels: changed=${changed}"
