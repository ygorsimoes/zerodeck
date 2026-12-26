#!/usr/bin/env bash
# End-to-end contract for the install.sh entry point: render the template with test values, stub
# curl and the verified Blood helper, and assert both the online channel path and the local
# verified-archive path forward the documented arguments.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-install-e2e.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

mkdir -p "${tmp}/bin"
cat >"${tmp}/bin/curl" <<'CURL'
#!/usr/bin/env bash
set -euo pipefail
out=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o) out="$2"; shift 2 ;;
        *) shift ;;
    esac
done
[[ -n "${out}" ]] || exit 1
cp "${FAKE_HELPER_SRC}" "${out}"
CURL
chmod 0755 "${tmp}/bin/curl"

cat >"${tmp}/fake-helper" <<'HELPER'
#!/usr/bin/env sh
printf '%s\n' "$@" >> "${FAKE_HELPER_LOG}"
exit 0
HELPER
chmod 0755 "${tmp}/fake-helper"

helper_sha="$(sha256sum "${tmp}/fake-helper" | cut -d' ' -f1)"
keys="$(printf 'a%.0s' $(seq 1 64))"
sed \
    -e "s/__ZERODECK_TAG__/v0.1.7/" \
    -e "s/__ZERODECK_INSTALLER_SHA256__/${helper_sha}/" \
    -e "s/__ZERODECK_TRUSTED_KEYS__/${keys}/" \
    "${repo_root}/deploy/update/install.sh" >"${tmp}/install.sh"

printf 'manual\n' >"${tmp}/manual.tar"
printf 'managed\n' >"${tmp}/managed.tar"
manual_sha="$(sha256sum "${tmp}/manual.tar" | cut -d' ' -f1)"
managed_sha="$(sha256sum "${tmp}/managed.tar" | cut -d' ' -f1)"
printf '{}\n' >"${tmp}/install.json"
printf 'sig\n' >"${tmp}/install.json.sig"
log="${tmp}/helper.log"

# Online channel mode delegates to `zerodeck-install install` with the pinned keys and selectors.
: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --channel beta --version v0.1.7 \
        --metadata-url http://127.0.0.1:9/channels \
        --targets-url http://127.0.0.1:9/releases \
        --root "${tmp}/root" --config-dir "${tmp}/config" \
        --check --json --yes --no-sudo --allow-http \
        --quiet >/dev/null 2>"${tmp}/online.err"
# Online mode forwards every documented option (the stub does not validate conflicts).
grep -qx 'install' "${log}"
grep -qx -- '--keys' "${log}"
grep -qx -- '--channel' "${log}"
grep -qx 'beta' "${log}"
grep -qx -- '--version' "${log}"
grep -qx 'v0.1.7' "${log}"
grep -qx -- '--metadata-url' "${log}"
grep -qx 'http://127.0.0.1:9/channels' "${log}"
grep -qx -- '--targets-url' "${log}"
grep -qx 'http://127.0.0.1:9/releases' "${log}"
grep -qx -- '--root' "${log}"
grep -qx "${tmp}/root" "${log}"
grep -qx -- '--config-dir' "${log}"
grep -qx "${tmp}/config" "${log}"
grep -qx -- '--check' "${log}"
grep -qx -- '--json' "${log}"
grep -qx -- '--yes' "${log}"
grep -qx -- '--no-sudo' "${log}"
grep -qx -- '--allow-http' "${log}"
grep -qx -- '--quiet' "${log}"

# Preview selectors and repair flags are forwarded unchanged as well.
: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --pr 42 --full --metadata-url http://127.0.0.1:9/channels \
        --targets-url http://127.0.0.1:9/releases \
        --root "${tmp}/root" --yes --force-reinstall --allow-http >/dev/null 2>"${tmp}/preview.err"
grep -qx 'install' "${log}"
grep -qx -- '--pr' "${log}"
grep -qx '42' "${log}"
grep -qx -- '--full' "${log}"
grep -qx -- '--force-reinstall' "${log}"

# Local verified archive mode delegates the manifest/hash binding to `install`.
: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --package "${tmp}/manual.tar" --sha256 "${manual_sha}" \
        --generation "${tmp}/managed.tar" --generation-sha256 "${managed_sha}" \
        --manifest "${tmp}/install.json" --signature "${tmp}/install.json.sig" \
        --root "${tmp}/root" --config-dir "${tmp}/config" \
        --yes --allow-http --targets-url http://127.0.0.1:9/releases >/dev/null 2>"${tmp}/err"

grep -qx 'install' "${log}"
grep -qx -- '--keys' "${log}"
grep -qx -- '--package' "${log}"
grep -qx "${tmp}/manual.tar" "${log}"
grep -qx "${manual_sha}" "${log}"
grep -qx "${tmp}/managed.tar" "${log}"
grep -qx "${managed_sha}" "${log}"
grep -qx -- '--manifest' "${log}"
grep -qx "${tmp}/install.json" "${log}"
grep -qx -- '--signature' "${log}"
grep -qx "${tmp}/install.json.sig" "${log}"
grep -qx -- '--root' "${log}"
grep -qx "${tmp}/root" "${log}"
grep -qx -- '--config-dir' "${log}"
grep -qx "${tmp}/config" "${log}"
grep -qx -- '--yes' "${log}"

echo "install.sh local and online e2e passed"
