#!/usr/bin/env bash
# Stable qualification: baseline selection comes from immutable release history and attested VM
# evidence, never from the mutable channels branch. A fixture is only allowed for a first release.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export FIXTURE_REPO_ROOT="$(cd "${here}/../../.." && pwd)"
# shellcheck source=fixtures.sh
source "${here}/fixtures.sh"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-qualification.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
export FIXTURE_PACKAGES="${tmp}/packages"
export FIXTURE_RELEASES="${tmp}/releases.json"
mkdir -p "${FIXTURE_PACKAGES}" "${tmp}/scripts/tests"
cp "${here}/qualify-stable.sh" "${tmp}/scripts/tests/"
cp "${here}/../provenance.sh" "${tmp}/scripts/"
fixture_release_assets "${FIXTURE_PACKAGES}" 0.1.0 fixture-old 1 >/dev/null
fixture_release_assets "${FIXTURE_PACKAGES}" 0.1.1 fixture-middle 1 >/dev/null
fixture_release_assets "${FIXTURE_PACKAGES}" 0.1.2 fixture-new 1 >/dev/null
export FIXTURE_NEW_SHA
FIXTURE_NEW_SHA="$(fixture_sha256 "${FIXTURE_PACKAGES}/zerodeck-v0.1.2-linux-x86_64.managed.tar.gz")"
export FIXTURE_QUALIFIED_BASELINE="v0.1.0"
export FIXTURE_EXPECTED_BASELINE="v0.1.0"

# The published-installer scenario needs a signed Stable manifest and the candidate's installer
# asset. The signature bytes are not verified by this host-side test; vm.sh and install.sh own that.
python3 - "${FIXTURE_PACKAGES}" "${tmp}/stable-install.json" <<'PY'
import hashlib, json, os, sys
packages, out = sys.argv[1:3]
tag = "v0.1.0"
def asset(name):
    path = os.path.join(packages, name)
    return {
        "name": name,
        "digest": hashlib.sha256(open(path, "rb").read()).hexdigest(),
        "size": os.path.getsize(path),
    }
document = {
    "schema": 1, "channel": "stable", "sequence": 1, "expires": 4102444800,
    "version": "0.1.0", "build_id": "fixture-old", "tag": tag,
    "manual": asset(f"zerodeck-{tag}-linux-x86_64.tar.gz"),
    "managed": asset(f"zerodeck-{tag}-linux-x86_64.managed.tar.gz"),
}
with open(out, "w", encoding="utf-8") as handle:
    json.dump(document, handle)
PY
printf '%064d\n' 0 >"${tmp}/stable-install.json.sig"
export FIXTURE_STABLE_MANIFEST="${tmp}/stable-install.json"
export FIXTURE_STABLE_SIGNATURE="${tmp}/stable-install.json.sig"
printf '#!/usr/bin/env bash\nINSTALLER_TAG="v0.1.2"\n' >"${FIXTURE_PACKAGES}/install.sh"
chmod 0755 "${FIXTURE_PACKAGES}/install.sh"
fixture_sha256 "${FIXTURE_PACKAGES}/install.sh" >"${tmp}/installer-sha"
printf '%s  install.sh\n' "$(cat "${tmp}/installer-sha")" >"${FIXTURE_PACKAGES}/install.sh.sha256"

cat >"${tmp}/gh" <<'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail
case "$1/$2" in
  api/repos/fixture/repo/releases/42)
    printf '{"tag_name":"%s","draft":true}\n' "${FIXTURE_DRAFT_TAG:-v0.1.2}"
    ;;
  api/repos/fixture/repo/releases/42/assets\?per_page=100)
    draft_tag="${FIXTURE_DRAFT_TAG:-v0.1.2}"
    case "$4" in
      *"\"zerodeck-${draft_tag}-linux-x86_64.tar.gz\""*) printf '100\n' ;;
      *"\"zerodeck-${draft_tag}-linux-x86_64.managed.tar.gz\""*) printf '101\n' ;;
      *'"install.sh"'*) printf '102\n' ;;
      *'"install.sh.sha256"'*) printf '103\n' ;;
      *) exit 1 ;;
    esac
    ;;
  api/repos/fixture/repo/releases/assets/100) cat "${FIXTURE_PACKAGES}/zerodeck-${FIXTURE_DRAFT_TAG:-v0.1.2}-linux-x86_64.tar.gz" ;;
  api/repos/fixture/repo/releases/assets/101) cat "${FIXTURE_PACKAGES}/zerodeck-${FIXTURE_DRAFT_TAG:-v0.1.2}-linux-x86_64.managed.tar.gz" ;;
  api/repos/fixture/repo/releases/assets/102) cat "${FIXTURE_PACKAGES}/install.sh" ;;
  api/repos/fixture/repo/releases/assets/103) cat "${FIXTURE_PACKAGES}/install.sh.sha256" ;;
  api/repos/fixture/repo/releases\?per_page=100)
    cat "${FIXTURE_RELEASES}"
    ;;
  api/repos/fixture/repo/releases/tags/*)
    tag="${2##*/}"
    printf '{"tag_name":"%s","draft":false,"prerelease":false,"immutable":true}\n' "${tag}"
    ;;
  api/repos/fixture/repo/commits/*)
    printf 'a%.0s' {1..40}
    ;;
  api/repos/fixture/repo/contents/stable-install.json\?ref=channels)
    [[ "${FIXTURE_HAS_STABLE:-1}" == 1 ]] || exit 1
    python3 - "${FIXTURE_STABLE_MANIFEST}" <<'PY'
import base64, json, sys
print(json.dumps({"content": base64.b64encode(open(sys.argv[1], "rb").read()).decode(), "encoding": "base64"}))
PY
    ;;
  api/repos/fixture/repo/contents/stable-install.json.sig\?ref=channels)
    [[ "${FIXTURE_HAS_STABLE:-1}" == 1 ]] || exit 1
    python3 - "${FIXTURE_STABLE_SIGNATURE}" <<'PY'
import base64, json, sys
print(json.dumps({"content": base64.b64encode(open(sys.argv[1], "rb").read()).decode(), "encoding": "base64"}))
PY
    ;;
  release/download)
    tag="$3"
    dir=""
    patterns=()
    for ((i = 4; i <= $#; i++)); do
      if [[ "${!i}" == "--dir" ]]; then
        j=$((i + 1))
        dir="${!j}"
      elif [[ "${!i}" == "--pattern" ]]; then
        j=$((i + 1))
        patterns+=("${!j}")
      fi
    done
    for pattern in "${patterns[@]}"; do
      [[ -f "${FIXTURE_PACKAGES}/${pattern}" ]] || {
        printf 'fixture has no asset %s for %s\n' "${pattern}" "${tag}" >&2
        exit 1
      }
      cp "${FIXTURE_PACKAGES}/${pattern}" "${dir}/"
    done
    ;;
  attestation/verify)
    archive="$3"
    shift 3
    workflow=""
    for ((i = 1; i <= $#; i++)); do
      if [[ "${!i}" == "--signer-workflow" ]]; then
        j=$((i + 1))
        workflow="${!j}"
      fi
    done
    [[ "${archive}" =~ /zerodeck-(v[0-9A-Za-z.+-]+)-linux-x86_64 ]] || exit 1
    tag="${BASH_REMATCH[1]}"
    if [[ "${workflow}" == *"/qualify-stable.yml" ]]; then
      [[ " ${FIXTURE_QUALIFIED_BASELINE:-} " == *" ${tag} "* ]] || exit 1
      if [[ "$*" == *"--format json"* ]]; then
        profile="${ZERODECK_VM_PROFILE:-full}"
        [[ " ${FIXTURE_QUALIFIED_BASELINE:-} " == *" ${tag} "* ]] && profile=full
        printf '[{"verificationResult":{"statement":{"predicate":{"tag":"%s","qualificationProfile":"%s"}}}}]\n' \
          "${tag}" "${profile}"
      fi
    else
      [[ "${FIXTURE_REJECT_PROVENANCE:-0}" == 0 ]]
    fi
    ;;
  *)
    printf 'unexpected gh call: %s\n' "$*" >&2
    exit 1
    ;;
esac
SCRIPT
chmod 0755 "${tmp}/gh"
export GH_BIN="${tmp}/gh"

cat >"${tmp}/scripts/tests/build-candidate.sh" <<'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail
version="$1"
out="$2"
mkdir -p "${out}"
touch "${out}/zerodeck-v${version}-linux-x86_64.tar.gz"
touch "${out}/zerodeck-v${version}-linux-x86_64.managed.tar.gz"
SCRIPT

cat >"${tmp}/scripts/tests/vm-ci.sh" <<'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail
baseline_dir="$1"
baseline_tag="$2"
candidate="$3"
candidate_sha="$4"
candidate_manual="${5:-}"
installer_bundle="${6:-}"
[[ "${ZERODECK_VM_PROFILE}" == "${FIXTURE_EXPECTED_PROFILE:-full}" ]]
[[ "${baseline_tag}" == "${FIXTURE_EXPECTED_BASELINE}" ]]
[[ "${candidate_sha}" == "${FIXTURE_EXPECTED_SHA:-${FIXTURE_NEW_SHA}}" ]]
[[ -f "${baseline_dir}/zerodeck-${baseline_tag}-linux-x86_64.managed.tar.gz" ]]
[[ -f "${baseline_dir}/zerodeck-${baseline_tag}-linux-x86_64.tar.gz" ]]
printf '%s  %s\n' "${FIXTURE_EXPECTED_SHA:-${FIXTURE_NEW_SHA}}" "${candidate}" | sha256sum --check --status
if [[ -n "${candidate_manual}" ]]; then
    [[ -f "${candidate_manual}" ]]
fi
if [[ -n "${installer_bundle}" ]]; then
    [[ -f "${installer_bundle}/install.sh" ]]
    [[ -f "${installer_bundle}/metadata/stable-install.json" ]]
    [[ -f "${installer_bundle}/metadata/stable-install.json.sig" ]]
    [[ -f "${installer_bundle}/targets/v0.1.0/zerodeck-v0.1.0-linux-x86_64.tar.gz" ]]
    [[ -f "${installer_bundle}/targets/v0.1.0/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz" ]]
fi
[[ "${FIXTURE_REJECT_VM:-0}" == 0 ]]
SCRIPT

releases() {
    cat >"${FIXTURE_RELEASES}" <<JSON
[
  {"tag_name": "v9.9.9", "draft": false, "prerelease": false, "immutable": false},
  {"tag_name": "v0.1.2", "draft": false, "prerelease": false, "immutable": true},
  {"tag_name": "v0.1.1", "draft": false, "prerelease": false, "immutable": true},
  {"tag_name": "v0.1.0", "draft": false, "prerelease": false, "immutable": true}
]
JSON
}

qualify() {
    ZERODECK_QUALIFY_SOURCE_REF="${ZERODECK_QUALIFY_SOURCE_REF:-refs/tags/$1}" \
        bash "${tmp}/scripts/tests/qualify-stable.sh" fixture/repo "$@"
}

releases
export FIXTURE_EXPECTED_PROFILE=pr
ZERODECK_VM_PROFILE=pr qualify v0.1.2 "${tmp}/ok"
unset FIXTURE_EXPECTED_PROFILE
python3 - "${tmp}/ok/stable-vm.json" <<'PY'
import json, os, pathlib, sys
result = json.loads(pathlib.Path(sys.argv[1]).read_text())
assert result["sourceCommit"] == "a" * 40, result
assert result["archiveSha256"] == os.environ["FIXTURE_NEW_SHA"], result
assert result["baselineTag"] == "v0.1.0", result
assert result["baselineKind"] == "release" and result["result"] == "passed", result
PY
[[ -f "${tmp}/ok/installer-bundle/install.sh" ]]
[[ -f "${tmp}/ok/installer-bundle/metadata/stable-install.json" ]]
[[ -f "${tmp}/ok/installer-bundle/metadata/stable-install.json.sig" ]]
[[ -f "${tmp}/ok/installer-bundle/targets/v0.1.0/zerodeck-v0.1.0-linux-x86_64.tar.gz" ]]

# A prerelease is qualified at its tag ref with the merge-gating VM profile.
beta_version="0.1.3-beta.1"
fixture_release_assets "${FIXTURE_PACKAGES}" "${beta_version}" fixture-beta 1 >/dev/null
beta_manual="$(fixture_sha256 "${FIXTURE_PACKAGES}/zerodeck-v${beta_version}-linux-x86_64.tar.gz")"
beta_managed="$(fixture_sha256 "${FIXTURE_PACKAGES}/zerodeck-v${beta_version}-linux-x86_64.managed.tar.gz")"
beta_sha="$(printf 'b%.0s' {1..40})"
export FIXTURE_DRAFT_TAG="v${beta_version}"
export FIXTURE_EXPECTED_PROFILE=pr
export FIXTURE_EXPECTED_SHA="${beta_managed}"
ZERODECK_QUALIFY_SOURCE_REF="refs/tags/v${beta_version}" \
    ZERODECK_VM_PROFILE=pr \
    qualify "v${beta_version}" "${tmp}/beta" 42 "${beta_sha}" "${beta_manual}" "${beta_managed}"
unset FIXTURE_EXPECTED_PROFILE FIXTURE_EXPECTED_SHA FIXTURE_DRAFT_TAG
python3 - "${tmp}/beta/stable-vm.json" <<'PY'
import json
import sys

result = json.load(open(sys.argv[1], encoding="utf-8"))
assert result["tag"] == "v0.1.3-beta.1", result
assert result["sourceCommit"] == "b" * 40, result
assert result["baselineTag"] == "v0.1.0" and result["baselineKind"] == "release", result
PY

# An attestation for the same commit does not identify which build produced the draft downloads.
source_sha="$(printf 'a%.0s' {1..40})"
wrong_sha="$(printf '0%.0s' {1..64})"
manual_sha="$(fixture_sha256 "${FIXTURE_PACKAGES}/zerodeck-v0.1.2-linux-x86_64.tar.gz")"
if qualify v0.1.2 "${tmp}/unbound" 42 "${source_sha}" >"${tmp}/unbound.log" 2>&1; then
    echo "draft without expected digests was accepted" >&2
    exit 1
fi
grep -q 'needs both expected archive digests' "${tmp}/unbound.log"
qualify v0.1.2 "${tmp}/draft" 42 "${source_sha}" "${manual_sha}" "${FIXTURE_NEW_SHA}"
test -f "${tmp}/draft/stable-vm.json"
for archive in manual managed; do
    digests=("${manual_sha}" "${FIXTURE_NEW_SHA}")
    if [[ "${archive}" == manual ]]; then digests[0]="${wrong_sha}"; else digests[1]="${wrong_sha}"; fi
    if qualify v0.1.2 "${tmp}/wrong-${archive}" 42 "${source_sha}" "${digests[@]}" \
        >"${tmp}/wrong-${archive}.log" 2>&1; then
        echo "different draft ${archive} archive was accepted" >&2
        exit 1
    fi
    grep -q 'draft archive digest differs from the release build' "${tmp}/wrong-${archive}.log"
    test ! -e "${tmp}/wrong-${archive}/stable-vm.json"
done

# A first release uses a lower-version fixture only when no immutable stable release exists.
cat >"${FIXTURE_RELEASES}" <<'JSON'
[
  {"tag_name": "v0.1.0", "draft": false, "prerelease": false, "immutable": true}
]
JSON
FIXTURE_EXPECTED_BASELINE="v0.0.0" \
FIXTURE_HAS_STABLE=0 \
    FIXTURE_NEW_SHA="$(fixture_sha256 "${FIXTURE_PACKAGES}/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz")" \
    qualify v0.1.0 "${tmp}/first"
python3 - "${tmp}/first/stable-vm.json" <<'PY'
import json, pathlib, sys
result = json.loads(pathlib.Path(sys.argv[1]).read_text())
assert result["baselineTag"] == "v0.0.0" and result["baselineKind"] == "fixture", result
PY

# No qualified previous Stable, provenance failure, or VM failure cannot mint evidence.
releases
if FIXTURE_QUALIFIED_BASELINE="" qualify v0.1.2 "${tmp}/none"; then exit 1; fi
if FIXTURE_REJECT_PROVENANCE=1 qualify v0.1.2 "${tmp}/no-provenance"; then exit 1; fi
if FIXTURE_REJECT_VM=1 qualify v0.1.2 "${tmp}/no-vm"; then exit 1; fi
for case in none no-provenance no-vm; do
    [[ ! -e "${tmp}/${case}/stable-vm.json" ]]
done
echo "Stable qualification tests passed"
