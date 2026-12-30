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
for arg in "$@"; do
    if [ "$arg" = "--json" ]; then
        printf '{"plan":"ok"}\n'
    fi
done
exit "${FAKE_HELPER_RC:-0}"
HELPER
chmod 0755 "${tmp}/fake-helper"

helper_sha="$(sha256sum "${tmp}/fake-helper" | cut -d' ' -f1)"
keys="$(printf 'a%.0s' $(seq 1 64))"
sed \
    -e "s/__ZERODECK_TAG__/v0.1.7/" \
    -e "s/__ZERODECK_INSTALLER_SHA256__/${helper_sha}/" \
    -e "s/__ZERODECK_TRUSTED_KEYS__/${keys}/" \
    "${repo_root}/deploy/update/install.sh" >"${tmp}/install.sh"

if grep -Eq 'HOST_ARGS_Q|add_host_arg' "${repo_root}/deploy/update/install.sh" "${tmp}/install.sh"; then
    echo "install.sh still contains dead host-argument plumbing" >&2
    exit 1
fi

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

# --json stdout is a single JSON document on both paths; human output stays on stderr.
: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --channel beta --version v0.1.7 \
        --metadata-url http://127.0.0.1:9/channels \
        --targets-url http://127.0.0.1:9/releases \
        --root "${tmp}/root-json-online" --yes --no-sudo --allow-http --json \
        >"${tmp}/online-json.out" 2>"${tmp}/online-json.err"
[[ "$(cat "${tmp}/online-json.out")" == '{"plan":"ok"}' ]] || {
    echo "online --json stdout is not pure JSON: $(cat "${tmp}/online-json.out")" >&2
    exit 1
}
if grep -q 'ZeroDeck installed' "${tmp}/online-json.out" "${tmp}/online-json.err"; then
    echo "online --json printed the human success line" >&2
    exit 1
fi

: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --package "${tmp}/manual.tar" --sha256 "${manual_sha}" \
        --generation "${tmp}/managed.tar" --generation-sha256 "${managed_sha}" \
        --targets-url http://127.0.0.1:9/releases \
        --root "${tmp}/root-json-local" --yes --no-sudo --allow-http --json \
        >"${tmp}/local-json.out" 2>"${tmp}/local-json.err"
[[ "$(cat "${tmp}/local-json.out")" == '{"plan":"ok"}' ]] || {
    echo "local --json stdout is not pure JSON: $(cat "${tmp}/local-json.out")" >&2
    exit 1
}
if grep -q 'ZeroDeck installed' "${tmp}/local-json.out" "${tmp}/local-json.err"; then
    echo "local --json printed the human success line" >&2
    exit 1
fi

# Caller arguments with spaces and quotes are forwarded intact (pass-through and --trusted-root).
weird_dir="${tmp}/weird dir 'single' \"double\""
mkdir -p "${weird_dir}"
printf 'manual weird\n' > "${weird_dir}/manual pkg.tar"
printf 'managed weird\n' > "${weird_dir}/managed pkg.tar"
weird_manual_sha="$(sha256sum "${weird_dir}/manual pkg.tar" | cut -d' ' -f1)"
weird_managed_sha="$(sha256sum "${weird_dir}/managed pkg.tar" | cut -d' ' -f1)"
printf '{"keys":[]}\n' > "${weird_dir}/keys file.json"

: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --channel beta --version v0.1.7 \
        --metadata-url http://127.0.0.1:9/channels \
        --targets-url http://127.0.0.1:9/releases \
        --root "${weird_dir}/root dir" --yes --no-sudo --allow-http --quiet \
        >/dev/null 2>"${tmp}/weird-online.err"
grep -Fxq -- "${weird_dir}/root dir" "${log}" || {
    echo "online pass-through mangled a path with spaces and quotes: $(cat "${log}")" >&2
    exit 1
}

: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --package "${weird_dir}/manual pkg.tar" --sha256 "${weird_manual_sha}" \
        --generation "${weird_dir}/managed pkg.tar" --generation-sha256 "${weird_managed_sha}" \
        --targets-url http://127.0.0.1:9/releases \
        --root "${weird_dir}/root local" --yes --no-sudo --allow-http --quiet \
        >/dev/null 2>"${tmp}/weird-local.err"
grep -Fxq -- "${weird_dir}/manual pkg.tar" "${log}" || {
    echo "local pass-through mangled --package: $(cat "${log}")" >&2
    exit 1
}
grep -Fxq -- "${weird_dir}/root local" "${log}" || {
    echo "local pass-through mangled --root: $(cat "${log}")" >&2
    exit 1
}

: >"${log}"
PATH="${tmp}/bin:${PATH}" FAKE_HELPER_SRC="${tmp}/fake-helper" FAKE_HELPER_LOG="${log}" \
    bash "${tmp}/install.sh" \
        --package "${weird_dir}/manual pkg.tar" --sha256 "${weird_manual_sha}" \
        --generation "${weird_dir}/managed pkg.tar" --generation-sha256 "${weird_managed_sha}" \
        --trusted-root "${weird_dir}/keys file.json" \
        --targets-url http://127.0.0.1:9/releases \
        --root "${weird_dir}/root trusted" --yes --no-sudo --allow-http --quiet \
        >/dev/null 2>"${tmp}/weird-trusted.err"
grep -Fxq -- "${weird_dir}/keys file.json" "${log}" || {
    echo "local --trusted-root did not forward --keys with spaces/quotes: $(cat "${log}")" >&2
    exit 1
}
grep -Fxq -- "${weird_dir}/root trusted" "${log}" || {
    echo "local --trusted-root mangled --root: $(cat "${log}")" >&2
    exit 1
}
if grep -Fxq -- '--trusted-root' "${log}"; then
    echo "local --trusted-root leaked the bootstrap flag to the helper" >&2
    exit 1
fi

echo "install.sh local and online e2e passed"
