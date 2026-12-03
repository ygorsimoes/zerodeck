#!/usr/bin/env bash
# Signed install manifest and installer checks. Runs on Linux x86_64 (the release target); the
# architecture and sudo preflight are skipped so the verification path can be exercised unprivileged.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
export FIXTURE_REPO_ROOT="${repo_root}"
# shellcheck source=fixtures.sh
source "${tests_dir}/fixtures.sh"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-install-test.XXXXXX")"
trap 'if [[ -n "${server_pid:-}" ]]; then kill "${server_pid}" 2>/dev/null || true; fi; rm -rf "${tmp}"' EXIT

version="0.1.0"
build_id="fixture-build-v0.1.0-deadbeef"
tag="v${version}"
assets="${tmp}/assets"
served="${tmp}/served"
mkdir -p "${assets}" "${served}/${tag}"
fixture_release_assets "${assets}" "${version}" "${build_id}" 1 >/dev/null
manual_name="zerodeck-${tag}-linux-x86_64.tar.gz"
managed_name="zerodeck-${tag}-linux-x86_64.managed.tar.gz"
cp "${assets}/${manual_name}" "${assets}/${managed_name}" "${served}/${tag}/"

key="${tmp}/key.pem"
openssl genpkey -algorithm ed25519 -out "${key}" 2>/dev/null
openssl pkey -in "${key}" -pubout -outform DER -out "${tmp}/pub.der" 2>/dev/null
pub_hex="$(python3 - "${tmp}/pub.der" <<'PY'
import sys
print(open(sys.argv[1], "rb").read()[-32:].hex())
PY
)"
sed "s|__ZERODECK_TRUSTED_KEYS__|${pub_hex}|" "${repo_root}/deploy/update/install.sh" \
    >"${tmp}/install.sh"
chmod 0755 "${tmp}/install.sh"

manual_sha="$(fixture_sha256 "${assets}/${manual_name}")"
manual_size="$(wc -c <"${assets}/${manual_name}" | tr -d ' ')"
managed_sha="$(fixture_sha256 "${assets}/${managed_name}")"
managed_size="$(wc -c <"${assets}/${managed_name}" | tr -d ' ')"
expires="$(python3 -c 'import time; print(int(time.time()) + 3600)')"

write_manifest() {
    python3 - "${served}/stable-install.json" "${version}" "${build_id}" "${tag}" \
        "${manual_name}" "${manual_sha}" "${manual_size}" \
        "${managed_name}" "${managed_sha}" "${managed_size}" "${expires}" <<'PY'
import json, sys
(path, version, build_id, tag, manual_name, manual_sha, manual_size,
 managed_name, managed_sha, managed_size, expires) = sys.argv[1:12]
document = {
    "schema": 1, "channel": "stable", "sequence": 1, "expires": int(expires),
    "version": version, "build_id": build_id, "tag": tag,
    "manual": {"name": manual_name, "digest": manual_sha, "size": int(manual_size)},
    "managed": {"name": managed_name, "digest": managed_sha, "size": int(managed_size)},
}
with open(path, "w", encoding="utf-8") as handle:
    json.dump(document, handle, indent=2)
    handle.write("\n")
PY
    openssl pkeyutl -sign -rawin -inkey "${key}" -in "${served}/stable-install.json" \
        -out "${tmp}/sig.bin" 2>/dev/null
    python3 - "${tmp}/sig.bin" "${served}/stable-install.json.sig" <<'PY'
import sys
open(sys.argv[2], "w").write(open(sys.argv[1], "rb").read().hex() + "\n")
PY
}

start_server() {
    port="$(python3 - <<'PY'
import socket
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    print(sock.getsockname()[1])
PY
)"
    python3 -m http.server "${port}" --bind 127.0.0.1 --directory "${served}" \
        >"${tmp}/server.log" 2>&1 &
    server_pid=$!
    for _ in {1..50}; do
        if python3 - "${port}" <<'PY' 2>/dev/null
import socket, sys
with socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=1):
    pass
PY
        then
            return 0
        fi
        sleep 0.1
    done
    cat "${tmp}/server.log" >&2
    echo "test HTTP server did not start" >&2
    exit 1
}

run_installer() {
    ZERODECK_INSTALL_SKIP_PREFLIGHT=1 "${tmp}/install.sh" \
        --allow-http --metadata-url "http://127.0.0.1:${port}" \
        --targets-url "http://127.0.0.1:${port}" --check "$@"
}

write_manifest
start_server
run_installer >"${tmp}/check.log"
grep -q "check passed" "${tmp}/check.log"
grep -q "Verified ZeroDeck ${version}" "${tmp}/check.log"

expect_failure() {
    local label="$1"
    shift
    if "$@" >"${tmp}/${label}.log" 2>&1; then
        echo "error: ${label} unexpectedly succeeded" >&2
        cat "${tmp}/${label}.log" >&2
        exit 1
    fi
}

# A modified archive is refused even when its length still matches the signed manifest.
cp "${served}/${tag}/${manual_name}" "${tmp}/manual.backup"
python3 - "${served}/${tag}/${manual_name}" <<'PY'
import sys
from pathlib import Path
path = Path(sys.argv[1])
data = bytearray(path.read_bytes())
data[len(data) // 2] ^= 0xFF
path.write_bytes(data)
PY
expect_failure tampered-archive run_installer
cp "${tmp}/manual.backup" "${served}/${tag}/${manual_name}"

# A modified manifest no longer matches the signature.
cp "${served}/stable-install.json" "${tmp}/manifest.backup"
python3 - "${served}/stable-install.json" <<'PY'
import json, sys
path = sys.argv[1]
document = json.load(open(path, encoding="utf-8"))
document["sequence"] = 2
json.dump(document, open(path, "w", encoding="utf-8"))
PY
expect_failure bad-signature run_installer
cp "${tmp}/manifest.backup" "${served}/stable-install.json"

# An expired manifest is refused before any download.
expires=1
write_manifest
expect_failure expired-manifest run_installer

# The launcher template downloads the installer and its checksum, then verifies it.
grep -q 'install.sh -o zerodeck-install.sh' "${repo_root}/deploy/update/ZeroDeck-Install.desktop.in"
grep -q 'install.sh.sha256' "${repo_root}/deploy/update/ZeroDeck-Install.desktop.in"
grep -q 'sha256sum -c' "${repo_root}/deploy/update/ZeroDeck-Install.desktop.in"

echo "install manifest and installer tests passed"
