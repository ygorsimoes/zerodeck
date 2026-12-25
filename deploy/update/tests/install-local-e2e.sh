#!/usr/bin/env bash
# End-to-end contract for the install.sh local-archive path: render the template with test values,
# stub curl/helper, and assert that install.sh delegates to `zerodeck-install host` and rejects the
# unsupported online channel mode clearly.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-install-local.XXXXXX")"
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

PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --package "${tmp}/manual.tar" --sha256 "${manual_sha}" \
        --generation "${tmp}/managed.tar" --generation-sha256 "${managed_sha}" \
        --manifest "${tmp}/install.json" --signature "${tmp}/install.json.sig" \
        --root "${tmp}/root" --config-dir "${tmp}/config" \
        --yes --allow-http --targets-url http://127.0.0.1:9/releases >/dev/null 2>"${tmp}/err"

grep -qx 'verify' "${log}"
grep -qx 'host' "${log}"
grep -qx -- '--package' "${log}"
grep -qx "${tmp}/manual.tar" "${log}"
grep -qx "${manual_sha}" "${log}"
grep -qx "${tmp}/managed.tar" "${log}"
grep -qx "${managed_sha}" "${log}"
grep -qx -- '--root' "${log}"
grep -qx "${tmp}/root" "${log}"
grep -qx -- '--config-dir' "${log}"
grep -qx "${tmp}/config" "${log}"
grep -qx -- '--start' "${log}"

if PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" --channel stable --yes >"${tmp}/out" 2>"${tmp}/online.err"; then
    echo "install.sh accepted the unsupported online mode" >&2
    exit 1
fi
grep -q 'online channel installation is not supported' "${tmp}/online.err"

echo "install.sh local-archive e2e passed"
