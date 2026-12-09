#!/usr/bin/env bash
# Channel signing: provenance and identity checks run before anything is signed, and the written
# document verifies with the matching public key.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
export FIXTURE_REPO_ROOT="${repo_root}"
# shellcheck source=fixtures.sh
source "${tests_dir}/fixtures.sh"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-sign-test.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

version="0.1.0"
build_id="fixture-build-v0.1.0-deadbeef"
tag="v${version}"
source_sha="$(printf 'a%.0s' {1..40})"
assets="${tmp}/assets"
mkdir -p "${assets}"
fixture_release_assets "${assets}" "${version}" "${build_id}" 1 >/dev/null
managed="${assets}/zerodeck-${tag}-linux-x86_64.managed.tar.gz"
manual="${assets}/zerodeck-${tag}-linux-x86_64.tar.gz"
managed_sha="$(fixture_sha256 "${managed}")"
manual_sha="$(fixture_sha256 "${manual}")"

key="${tmp}/key.pem"
openssl genpkey -algorithm ed25519 -out "${key}" 2>/dev/null
openssl pkey -in "${key}" -pubout -out "${tmp}/pub.pem" 2>/dev/null

fake_gh="${tmp}/gh"
cat >"${fake_gh}" <<'SCRIPT'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"${FAKE_GH_LOG}"
[[ "${FAKE_GH_ATTEST_FAIL:-0}" == "1" ]] && exit 1
if [[ "${FAKE_GH_QUALIFICATION_ATTEST_FAIL:-0}" == 1 && "$*" == *"/qualify-release.yml"* ]]; then
    exit 1
fi
if [[ "$*" == *"--format json"* ]]; then
    printf '[{"verificationResult":{"statement":{"predicate":{"tag":"v0.1.0","profile":"full"}}}}]\n'
fi
exit 0
SCRIPT
chmod 0755 "${fake_gh}"
export FAKE_GH_LOG="${tmp}/gh.log"
: >"${FAKE_GH_LOG}"

expect_failure() {
    local label="$1"
    shift
    if "$@" >"${tmp}/${label}.log" 2>&1; then
        echo "error: ${label} unexpectedly succeeded" >&2
        cat "${tmp}/${label}.log" >&2
        exit 1
    fi
}

expect_exit() {
    local label="$1" expected="$2"
    shift 2
    set +e
    "$@" >"${tmp}/${label}.log" 2>&1
    local actual=$?
    set -e
    if [[ "${actual}" -ne "${expected}" ]]; then
        echo "error: ${label} exited ${actual}, expected ${expected}" >&2
        cat "${tmp}/${label}.log" >&2
        exit 1
    fi
}

export GH_BIN="${fake_gh}"

sign_ok() {
    bash "${repo_root}/deploy/update/sign-channel.sh" \
        --archive "${managed}" --manual "${manual}" --tag "${tag}" --channel "${1:-stable}" \
        --repository fixture/repo --source-sha "${source_sha}" --sequence 7 --key "${key}" \
        --out "${2:-${tmp}/out}"
}

sign_ok stable "${tmp}/out" >"${tmp}/ok.log"
document="${tmp}/out/stable.json"
python3 - "${document}" "${managed_sha}" "${build_id}" "${tag}" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
assert d["schema"] == 1 and d["channel"] == "stable" and d["sequence"] == 7, d
assert d["version"] == "0.1.0" and d["digest"] == sys.argv[2] and d["build_id"] == sys.argv[3], d
assert d["target"] == f"{sys.argv[4]}/zerodeck-{sys.argv[4]}-linux-x86_64.managed.tar.gz", d
assert d["expires"] > 0 and d["min_updater"] == "0.1.0", d
PY
python3 -c "import sys; open(sys.argv[2],'wb').write(bytes.fromhex(open(sys.argv[1]).read().strip()))" \
    "${document}.sig" "${tmp}/sig.bin"
openssl pkeyutl -verify -rawin -pubin -inkey "${tmp}/pub.pem" -in "${document}" -sigfile "${tmp}/sig.bin" >/dev/null
grep -q "attestation verify .*--repo fixture/repo .*--source-digest ${source_sha}" "${FAKE_GH_LOG}"
grep -q -- "--signer-workflow fixture/repo/.github/workflows/release-pipeline.yml" "${FAKE_GH_LOG}"

# The install manifest binds both archives to the same signed identity and verifies with the key.
sign_manual() {
    bash "${repo_root}/deploy/update/sign-channel.sh" \
        --archive "${managed}" --manual "${manual}" --tag "${tag}" --channel stable \
        --repository fixture/repo --source-sha "${source_sha}" --sequence 7 \
        --key "${key}" --out "${tmp}/install"
}
sign_manual >"${tmp}/install.log"
install_document="${tmp}/install/stable-install.json"
python3 - "${install_document}" "${manual_sha}" "${managed_sha}" "${build_id}" "${tag}" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
assert d["schema"] == 1 and d["channel"] == "stable", d
assert d["manual"]["digest"] == sys.argv[2], d
assert d["managed"]["digest"] == sys.argv[3], d
assert d["build_id"] == sys.argv[4] and d["tag"] == sys.argv[5], d
assert d["manual"]["size"] > 0 and d["managed"]["size"] > 0, d
PY
python3 -c "import sys; open(sys.argv[2],'wb').write(bytes.fromhex(open(sys.argv[1]).read().strip()))" \
    "${install_document}.sig" "${tmp}/install-sig.bin"
openssl pkeyutl -verify -rawin -pubin -inkey "${tmp}/pub.pem" -in "${install_document}" -sigfile "${tmp}/install-sig.bin" >/dev/null

# A manual archive from a different build refuses before writing the install manifest.
python3 - "${manual}" "${tmp}/other-manual.tar.gz" <<'PY'
import io, json, sys, tarfile
source, destination = sys.argv[1:3]
with tarfile.open(source, "r:gz") as src, tarfile.open(destination, "w:gz") as dst:
    for member in src.getmembers():
        data = None
        if member.isfile():
            data = src.extractfile(member).read()
            if member.name.endswith("/release.json"):
                document = json.loads(data)
                document["build_id"] = "a-different-build"
                data = (json.dumps(document) + "\n").encode()
                member.size = len(data)
        dst.addfile(member, io.BytesIO(data) if data is not None else None)
PY
other="${tmp}/other-manual.tar.gz"
if bash "${repo_root}/deploy/update/sign-channel.sh" \
    --archive "${managed}" --manual "${other}" --tag "${tag}" --channel stable \
    --repository fixture/repo --source-sha "${source_sha}" --sequence 7 \
    --key "${key}" --out "${tmp}/other" >"${tmp}/other.log" 2>&1; then
    echo "error: a manual archive from another build was accepted" >&2
    exit 1
fi
[[ ! -e "${tmp}/other/stable-install.json" ]]

# A failed attestation signs nothing.
rm -rf "${tmp}/out2"
FAKE_GH_ATTEST_FAIL=1 expect_failure attest sign_ok stable "${tmp}/out2"
[[ ! -e "${tmp}/out2/stable.json" ]]

# Stable needs VM evidence attested for the very same archive; Testing can still advance.
unqualified() { FAKE_GH_QUALIFICATION_ATTEST_FAIL=1 sign_ok stable "$1"; }
expect_exit unqualified 33 unqualified "${tmp}/unqualified"
[[ ! -e "${tmp}/unqualified/stable.json" ]]
FAKE_GH_QUALIFICATION_ATTEST_FAIL=1 sign_ok testing "${tmp}/unqualified" >/dev/null
[[ -s "${tmp}/unqualified/testing.json.sig" ]]
grep -Fq -- "attestation verify ${managed} --repo fixture/repo --signer-workflow fixture/repo/.github/workflows/qualify-release.yml --source-ref refs/tags/v0.1.0 --predicate-type https://github.com/fixture/repo/attestations/release-qualification/v2" "${FAKE_GH_LOG}"

# A prerelease never enters Stable; a tampered or mismatched archive never enters any channel.
prerelease_tag="v0.1.0-rc.1"
expect_failure prerelease bash "${repo_root}/deploy/update/sign-channel.sh" \
    --archive "${managed}" --manual "${manual}" --tag "${prerelease_tag}" --channel stable \
    --repository fixture/repo --source-sha "${source_sha}" --sequence 1 --key "${key}" \
    --out "${tmp}/out3"
expect_failure wrong-version bash "${repo_root}/deploy/update/sign-channel.sh" \
    --archive "${managed}" --manual "${manual}" --tag "v9.9.9" --channel testing \
    --repository fixture/repo --source-sha "${source_sha}" --sequence 1 --key "${key}" \
    --out "${tmp}/out4"
[[ ! -e "${tmp}/out3/stable.json" && ! -e "${tmp}/out4/testing.json" ]]
expect_failure bad-sha bash "${repo_root}/deploy/update/sign-channel.sh" \
    --archive "${managed}" --manual "${manual}" --tag "${tag}" --channel stable \
    --repository fixture/repo --source-sha "short" --sequence 1 --key "${key}" \
    --out "${tmp}/out5"
echo "sign-channel tests passed"
