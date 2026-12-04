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
trap 'fixture_stop_ready_server; if [[ -n "${server_pid:-}" ]]; then kill "${server_pid}" 2>/dev/null || true; fi; if [[ "${ZERODECK_KEEP_TMP:-0}" == "1" ]]; then echo "kept test dir: ${tmp}" >&2; else rm -rf "${tmp}"; fi' EXIT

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

write_installer() {
    local destination="$1" launcher_tag="$2" helper_sha="${3:-}"
    sed -e "s|__ZERODECK_TRUSTED_KEYS__|${pub_hex}|" \
        -e "s|__ZERODECK_TAG__|${launcher_tag}|g" \
        -e "s|__ZERODECK_INSTALLER_SHA256__|${helper_sha}|g" \
        "${repo_root}/deploy/update/install.sh" >"${destination}"
    chmod 0755 "${destination}"
}

# The launcher that shipped these bytes can be newer than the signed channel target.
write_installer "${tmp}/install.sh" "v0.2.0"
grep -q '^INSTALLER_TAG="v0.2.0"$' "${tmp}/install.sh" || {
    echo "error: the installer tag substitution did not run" >&2
    grep -n INSTALLER_TAG "${tmp}/install.sh" >&2
    exit 1
}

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
    ZERODECK_INSTALL_ROOT="${tmp}/check-root" ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
        "${tmp}/install.sh" \
        --allow-http --metadata-url "http://127.0.0.1:${port}" \
        --targets-url "http://127.0.0.1:${port}" --check "$@"
}

expect_failure() {
    local label="$1"
    shift
    if "$@" >"${tmp}/${label}.log" 2>&1; then
        echo "error: ${label} unexpectedly succeeded" >&2
        cat "${tmp}/${label}.log" >&2
        exit 1
    fi
}

write_manifest
start_server
if ! run_installer >"${tmp}/check.log" 2>&1; then
    echo "error: the installer check failed" >&2
    cat "${tmp}/check.log" >&2
    exit 1
fi
grep -q "installer v0.2.0" "${tmp}/check.log" || { cat "${tmp}/check.log" >&2; exit 1; }
grep -q "channel stable -> ZeroDeck ${version} (${tag})" "${tmp}/check.log" || { cat "${tmp}/check.log" >&2; exit 1; }
grep -q "Stable can lag" "${tmp}/check.log" || { cat "${tmp}/check.log" >&2; exit 1; }
grep -q "check passed" "${tmp}/check.log" || { cat "${tmp}/check.log" >&2; exit 1; }
grep -q "Verified ZeroDeck ${version}" "${tmp}/check.log" || { cat "${tmp}/check.log" >&2; exit 1; }

# ── A versioned Desktop launcher pins its own release (REL-04) ─────────────────────────────────
# A launcher published for v0.2.0 must not install a Stable payload that has not reached it yet.
server_lines_before="$(wc -l <"${tmp}/server.log")"
if ZERODECK_INSTALL_PINNED_TAG="v0.2.0" run_installer >"${tmp}/pinned-mismatch.log" 2>&1; then
    echo "error: a pinned launcher installed a different channel tag" >&2
    cat "${tmp}/pinned-mismatch.log" >&2
    exit 1
fi
grep -q "published for v0.2.0" "${tmp}/pinned-mismatch.log" || {
    cat "${tmp}/pinned-mismatch.log" >&2
    exit 1
}
if tail -n "+$((server_lines_before + 1))" "${tmp}/server.log" | grep -q '\.tar\.gz'; then
    echo "error: a pinned launcher downloaded archives before refusing the mismatch" >&2
    exit 1
fi
if ! ZERODECK_INSTALL_PINNED_TAG="v0.1.0" run_installer >"${tmp}/pinned-match.log" 2>&1; then
    echo "error: a launcher pinned to the selected tag was refused" >&2
    cat "${tmp}/pinned-match.log" >&2
    exit 1
fi
grep -q "check passed" "${tmp}/pinned-match.log" || {
    cat "${tmp}/pinned-match.log" >&2
    exit 1
}

# ── A versioned launcher freezes a signed release descriptor (REL-04) ──────────────────────────
descriptor_dir="${served}/releases/${tag}"
mkdir -p "${descriptor_dir}"
write_descriptor() {
    local expires="$1" descriptor_tag="$2"
    python3 - "${descriptor_dir}/install-release.json" "${tag}" "${version}" "${build_id}" \
        "${manual_name}" "${manual_sha}" "${manual_size}" \
        "${managed_name}" "${managed_sha}" "${managed_size}" "${expires}" "${descriptor_tag}" <<'PY'
import json, sys
(path, tag, version, build_id, manual_name, manual_sha, manual_size,
 managed_name, managed_sha, managed_size, expires, descriptor_tag) = sys.argv[1:13]
document = {
    "schema": 1, "tag": descriptor_tag, "version": version, "build_id": build_id,
    "source_sha": "a" * 40, "expires": int(expires), "sequence": 1,
    "manual": {"name": manual_name, "digest": manual_sha, "size": int(manual_size)},
    "managed": {"name": managed_name, "digest": managed_sha, "size": int(managed_size)},
    "installer": {"name": "install.sh", "digest": "b" * 64, "size": 1},
    "launcher": {"name": "ZeroDeck-Install.desktop", "digest": "c" * 64, "size": 1},
    "helper": {"name": "zerodeck-install-linux-x86_64", "digest": "d" * 64, "size": 1},
}
with open(path, "w", encoding="utf-8") as handle:
    json.dump(document, handle, indent=2)
    handle.write("\n")
PY
    openssl pkeyutl -sign -rawin -inkey "${key}" -in "${descriptor_dir}/install-release.json" \
        -out "${tmp}/descriptor.sig.bin" 2>/dev/null
    python3 - "${tmp}/descriptor.sig.bin" "${descriptor_dir}/install-release.json.sig" <<'PY'
import sys
open(sys.argv[2], "w").write(open(sys.argv[1], "rb").read().hex() + "\n")
PY
}
descriptor_url="http://127.0.0.1:${port}/releases/${tag}/install-release.json"
write_descriptor "$(( $(date +%s) + 3600 ))" "${tag}"
if ! ZERODECK_INSTALL_PINNED_TAG="${tag}" ZERODECK_INSTALL_DESCRIPTOR_URL="${descriptor_url}" \
    run_installer >"${tmp}/descriptor.log" 2>&1; then
    echo "error: a valid release descriptor was refused" >&2
    cat "${tmp}/descriptor.log" >&2
    exit 1
fi
grep -q "Verifying the signed release install descriptor" "${tmp}/descriptor.log" || {
    cat "${tmp}/descriptor.log" >&2
    exit 1
}
grep -q "check passed" "${tmp}/descriptor.log" || {
    cat "${tmp}/descriptor.log" >&2
    exit 1
}

write_descriptor 1 "${tag}"
if ZERODECK_INSTALL_PINNED_TAG="${tag}" ZERODECK_INSTALL_DESCRIPTOR_URL="${descriptor_url}" \
    run_installer >"${tmp}/descriptor-expired.log" 2>&1; then
    echo "error: an expired release descriptor was accepted" >&2
    exit 1
fi
grep -q "invalid or expired" "${tmp}/descriptor-expired.log" || {
    cat "${tmp}/descriptor-expired.log" >&2
    exit 1
}

write_descriptor "$(( $(date +%s) + 3600 ))" "v9.9.9"
if ZERODECK_INSTALL_PINNED_TAG="${tag}" ZERODECK_INSTALL_DESCRIPTOR_URL="${descriptor_url}" \
    run_installer >"${tmp}/descriptor-tag.log" 2>&1; then
    echo "error: a release descriptor for another tag was accepted" >&2
    exit 1
fi
grep -q "another release" "${tmp}/descriptor-tag.log" || {
    cat "${tmp}/descriptor-tag.log" >&2
    exit 1
}

# ── The pinned install helper is verified before its verdict is trusted ─────────────────────────
helper_dir="${served}/v0.2.0"
mkdir -p "${helper_dir}"
helper="${helper_dir}/zerodeck-install-linux-x86_64"
printf '#!/bin/sh\nexit 0\n' >"${helper}"
chmod 0755 "${helper}"
good_helper_sha="$(sha256sum "${helper}" | awk '{print $1}')"

# A helper whose bytes do not match the pinned digest is refused before it runs.
write_installer "${tmp}/install.sh" "v0.2.0" "$(printf '0%.0s' $(seq 1 64))"
expect_failure helper-digest run_installer
grep -q "does not match its pinned digest" "${tmp}/helper-digest.log" || {
    cat "${tmp}/helper-digest.log" >&2
    exit 1
}

# A pinned helper that rejects the manifest fails the install closed.
printf '#!/bin/sh\necho "helper rejected" >&2\nexit 1\n' >"${helper}"
chmod 0755 "${helper}"
reject_helper_sha="$(sha256sum "${helper}" | awk '{print $1}')"
write_installer "${tmp}/install.sh" "v0.2.0" "${reject_helper_sha}"
expect_failure helper-reject run_installer
grep -q "the install helper rejected the signed install manifest" "${tmp}/helper-reject.log" || {
    cat "${tmp}/helper-reject.log" >&2
    exit 1
}

# A helper that accepts the manifest lets the plan path complete.
printf '#!/bin/sh\nexit 0\n' >"${helper}"
chmod 0755 "${helper}"
good_helper_sha="$(sha256sum "${helper}" | awk '{print $1}')"
write_installer "${tmp}/install.sh" "v0.2.0" "${good_helper_sha}"
if ! run_installer >"${tmp}/helper-ok.log" 2>&1; then
    cat "${tmp}/helper-ok.log" >&2
    exit 1
fi
grep -q "check passed" "${tmp}/helper-ok.log" || {
    cat "${tmp}/helper-ok.log" >&2
    exit 1
}
# Later cases exercise the shell floor without a helper.
write_installer "${tmp}/install.sh" "v0.2.0"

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

# An expired manifest is refused before any archive download.
expires=1
write_manifest
expect_failure expired-manifest run_installer
expires="$(python3 -c 'import time; print(int(time.time()) + 3600)')"
write_manifest

# Refusing the confirmation must stop before the archive downloads, and the first-run account
# without a sudo password must see actionable guidance. The stub sudo reports that a password is
# required, exactly like a fresh deck account with no password configured.
mkdir -p "${tmp}/bin"
cat >"${tmp}/bin/sudo" <<'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"${ZERODECK_TEST_SUDO_LOG:-/dev/null}"
if [[ "${1:-}" == "-n" ]]; then
    exit 1
fi
[[ "${1:-}" == "bash" && "${2:-}" == "/dev/stdin" ]] || {
    echo "unexpected sudo invocation: $*" >&2
    exit 2
}
shift 2
[[ "${1:-}" == "--" ]] && shift
exec bash /dev/stdin "$@" \
    --root "${ZERODECK_TEST_BASE}/var/lib/zerodeck" \
    --controller-root "${ZERODECK_TEST_BASE}/usr/local/lib/zerodeck" \
    --systemd-dir "${ZERODECK_TEST_BASE}/etc/systemd/system" \
    --config-dir "${ZERODECK_TEST_BASE}/etc/zerodeck" \
    --data-dir "${ZERODECK_TEST_BASE}/home/deck/homebrew" \
    --keep-list-dir "${ZERODECK_TEST_BASE}/etc/atomic-update.conf.d" \
    --ready-url "http://127.0.0.1:${ZERODECK_TEST_READY_PORT}" \
    --systemctl "${ZERODECK_TEST_SYSTEMCTL}"
SCRIPT
chmod 0755 "${tmp}/bin/sudo"

server_lines_before="$(wc -l <"${tmp}/server.log")"
if printf 'n\n' | PATH="${tmp}/bin:${PATH}" ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
    ZERODECK_INSTALL_ROOT="${tmp}/cancel-root" \
    "${tmp}/install.sh" \
    --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" >"${tmp}/cancel.log" 2>&1; then
    echo "error: a declined confirmation unexpectedly installed" >&2
    cat "${tmp}/cancel.log" >&2
    exit 1
fi
grep -q "administrator access" "${tmp}/cancel.log"
grep -q "passwd" "${tmp}/cancel.log"
grep -q "cancelled" "${tmp}/cancel.log"
if tail -n "+$((server_lines_before + 1))" "${tmp}/server.log" | grep -q '\.tar\.gz'; then
    echo "error: the installer downloaded archives before confirmation" >&2
    tail -n "+$((server_lines_before + 1))" "${tmp}/server.log" >&2
    exit 1
fi

# ── Full install through the exact `sudo bash /dev/stdin` handoff used on a device ───────────────
test_base="${tmp}/install-base"
mkdir -p "${test_base}" "${tmp}/install-tmp"

mkdir -p "${tmp}/systemctl-state"
export FAKE_SYSTEMCTL_LOG="${tmp}/systemctl.log"
export FAKE_SYSTEMCTL_STATE="${tmp}/systemctl-state"
export FAKE_ZERODECK_ACTIVE=1
export ZERODECK_TEST_BASE="${test_base}"
export ZERODECK_TEST_SYSTEMCTL="${tmp}/fake-systemctl"
export ZERODECK_TEST_SUDO_LOG="${tmp}/sudo.log"
fixture_fake_systemctl "${ZERODECK_TEST_SYSTEMCTL}"
# The installer probes `systemctl` for the same-build repair; keep that probe on the fixture too.
ln -sf "${ZERODECK_TEST_SYSTEMCTL}" "${tmp}/bin/systemctl"
ZERODECK_TEST_READY_PORT="$(fixture_ready_server "${version}" "${build_id}" \
    "${tmp}/ready-port" "${tmp}/ready-server.py")"
export ZERODECK_TEST_READY_PORT

PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${test_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${test_base}/applications" \
ZERODECK_INSTALL_USER_BIN_DIR="${test_base}/user-bin" \
ZERODECK_INSTALL_USER_HOME="${test_base}/user-home" \
ZERODECK_INSTALL_CONTROLLER="${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes >"${tmp}/install.log" 2>&1
grep -q "ZeroDeck ${version} is installed" "${tmp}/install.log"
grep -q -- "--trusted-root" "${ZERODECK_TEST_SUDO_LOG}"
grep -q -- "--sha256 ${manual_sha}" "${ZERODECK_TEST_SUDO_LOG}"
grep -q -- "--generation-sha256 ${managed_sha}" "${ZERODECK_TEST_SUDO_LOG}"
[[ -f "${test_base}/var/lib/zerodeck/current" ]] || {
    echo "the installer did not switch the active generation" >&2; exit 1;
}
[[ -x "${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" ]] || {
    echo "the installer did not install the controller" >&2; exit 1;
}
[[ -f "${test_base}/applications/zerodeck-update.desktop" ]] || {
    echo "the installer did not write the Desktop menu entries" >&2; exit 1;
}
# A modern controller advertises --apply, so the one-shot action is used.
grep -q "zerodeckctl update --apply" "${test_base}/applications/zerodeck-update.desktop" || {
    echo "the Update entry did not use the controller's --apply capability" >&2
    cat "${test_base}/applications/zerodeck-update.desktop" >&2
    exit 1
}
grep -q "zerodeckctl doctor" "${test_base}/applications/zerodeck-doctor.desktop" || {
    echo "the Diagnostics entry did not use the controller's doctor capability" >&2; exit 1;
}
grep -q "zerodeckctl uninstall" "${test_base}/applications/zerodeck-uninstall.desktop" || {
    echo "the Uninstall entry did not use the controller's uninstall capability" >&2; exit 1;
}
[[ -L "${test_base}/user-bin/zerodeck" ]] || {
    echo "the installer did not publish the public zerodeck command" >&2; exit 1;
}
[[ "$(readlink "${test_base}/user-bin/zerodeck")" == "${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" ]] || {
    echo "the public zerodeck command does not point at the managed controller" >&2; exit 1;
}
grep -q "Public command installed" "${tmp}/install.log" || {
    echo "the installer did not report the public command" >&2; exit 1;
}
if compgen -G "${tmp}/install-tmp/zerodeck-install.*" >/dev/null; then
    echo "the successful installer left a temporary directory behind" >&2
    exit 1
fi

# ── Reinstalling the same build repairs user items without a host transaction (CLI-01/07) ─────
mkdir -p "${tmp}/install-tmp-repair"
: >"${ZERODECK_TEST_SUDO_LOG}"
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-repair" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${test_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_SYSTEMD_DIR="${test_base}/etc/systemd/system" \
ZERODECK_INSTALL_CONFIG_DIR="${test_base}/etc/zerodeck" \
ZERODECK_INSTALL_READY_URL="http://127.0.0.1:${ZERODECK_TEST_READY_PORT}" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${test_base}/applications" \
ZERODECK_INSTALL_USER_BIN_DIR="${test_base}/user-bin" \
ZERODECK_INSTALL_USER_HOME="${test_base}/user-home" \
ZERODECK_INSTALL_CONTROLLER="${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes --add-path \
    >"${tmp}/repair.log" 2>&1
grep -q "is installed and healthy; repairing user-level items only" "${tmp}/repair.log" || {
    cat "${tmp}/repair.log" >&2
    exit 1
}
grep -q "No distribution archives were downloaded and the daemon was not restarted" "${tmp}/repair.log" || {
    cat "${tmp}/repair.log" >&2
    exit 1
}
grep -q "verified zerodeck in a fresh interactive and login Bash" "${tmp}/repair.log" || {
    cat "${tmp}/repair.log" >&2
    exit 1
}
[[ ! -s "${ZERODECK_TEST_SUDO_LOG}" ]] || {
    echo "error: a same-build repair ran the privileged bootstrap" >&2
    cat "${ZERODECK_TEST_SUDO_LOG}" >&2
    exit 1
}
for shell_file in .bashrc .profile; do
    file="${test_base}/user-home/${shell_file}"
    grep -qF '# >>> zerodeck PATH >>>' "${file}" || {
        echo "error: ${shell_file} has no installer PATH block" >&2
        cat "${file}" >&2
        exit 1
    }
    grep -qF "${test_base}/user-bin" "${file}" || {
        echo "error: ${shell_file} does not add the command directory" >&2
        exit 1
    }
done
python3 - "${test_base}/user-home/.local/state/zerodeck/install-integration.json" \
    "${test_base}/user-bin/zerodeck" \
    "${test_base}/user-home/.bashrc" "${test_base}/user-home/.profile" <<'PY'
import json
import os
import sys

record = json.load(open(sys.argv[1], encoding="utf-8"))
assert record["schema"] == 2, record
assert record["home"] == os.path.realpath(os.path.dirname(sys.argv[3])), record
link = next(entry for entry in record["links"] if entry["path"] == sys.argv[2])
assert link["created"] is True, link
paths = {entry["path"]: entry["sha256"] for entry in record["shell_files"]}
for path in sys.argv[3:]:
    assert path in paths, (path, paths)
    assert len(paths[path]) == 64, paths[path]
PY

# A second run must not duplicate the block or the record entries.
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-repair" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${test_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_SYSTEMD_DIR="${test_base}/etc/systemd/system" \
ZERODECK_INSTALL_CONFIG_DIR="${test_base}/etc/zerodeck" \
ZERODECK_INSTALL_READY_URL="http://127.0.0.1:${ZERODECK_TEST_READY_PORT}" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${test_base}/applications" \
ZERODECK_INSTALL_USER_BIN_DIR="${test_base}/user-bin" \
ZERODECK_INSTALL_USER_HOME="${test_base}/user-home" \
ZERODECK_INSTALL_CONTROLLER="${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes --add-path \
    >"${tmp}/repair-again.log" 2>&1
for shell_file in .bashrc .profile; do
    markers="$(grep -cF '# >>> zerodeck PATH >>>' "${test_base}/user-home/${shell_file}")"
    [[ "${markers}" == "1" ]] || {
        echo "error: ${shell_file} has ${markers} PATH blocks after a second repair" >&2
        exit 1
    }
done
python3 - "${test_base}/user-home/.local/state/zerodeck/install-integration.json" <<'PY'
import json
import sys

record = json.load(open(sys.argv[1], encoding="utf-8"))
paths = {entry["path"] for entry in record["shell_files"]}
assert len(paths) == 2, record
desktops = record["desktop_entries"]
assert len(desktops) == 3, record
assert all(entry["created"] for entry in desktops), desktops
PY

# A different active digest must never take the healthy repair path.
printf 'b%.0s' $(seq 1 64) >"${test_base}/var/lib/zerodeck/current"
: >"${ZERODECK_TEST_SUDO_LOG}"
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-repair" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${test_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_SYSTEMD_DIR="${test_base}/etc/systemd/system" \
ZERODECK_INSTALL_CONFIG_DIR="${test_base}/etc/zerodeck" \
ZERODECK_INSTALL_READY_URL="http://127.0.0.1:${ZERODECK_TEST_READY_PORT}" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${test_base}/applications" \
ZERODECK_INSTALL_USER_BIN_DIR="${test_base}/user-bin" \
ZERODECK_INSTALL_USER_HOME="${test_base}/user-home" \
ZERODECK_INSTALL_CONTROLLER="${test_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes --add-path \
    >"${tmp}/repair-untrusted.log" 2>&1
if grep -q "is installed and healthy; repairing" "${tmp}/repair-untrusted.log"; then
    echo "error: a different active digest took the healthy repair path" >&2
    cat "${tmp}/repair-untrusted.log" >&2
    exit 1
fi
[[ -s "${ZERODECK_TEST_SUDO_LOG}" ]] || {
    echo "error: an untrusted identity did not fall back to the host transaction" >&2
    exit 1
}

# ── Steam preflight is driven by its JSON contract, not by human text ───────────────────────────
steam_base="${tmp}/steam-json-base"
mkdir -p "${steam_base}" "${tmp}/install-tmp-steam"
export FAKE_CONTROLLER_LOG="${tmp}/steam-controller.log"
export FAKE_STEAM_PREREQUISITE=marker_absent
export ZERODECK_TEST_BASE="${steam_base}"
export ZERODECK_TEST_SUDO_LOG="${tmp}/sudo-steam.log"
: >"${FAKE_CONTROLLER_LOG}"
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-steam" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${steam_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${steam_base}/applications" \
ZERODECK_INSTALL_USER_HOME="${steam_base}/user-home" \
ZERODECK_INSTALL_USER_BIN_DIR="${steam_base}/user-bin" \
ZERODECK_INSTALL_CONTROLLER="${steam_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes --enable-steam-debugging \
    >"${tmp}/steam-json.log" 2>&1
grep -q "steam-preflight enable=0 json=1" "${FAKE_CONTROLLER_LOG}" || {
    echo "the installer did not request the Steam preflight JSON" >&2
    cat "${tmp}/steam-json.log" "${FAKE_CONTROLLER_LOG}" >&2
    exit 1
}
grep -q "steam-preflight enable=1" "${FAKE_CONTROLLER_LOG}" || {
    echo "the installer did not act on the Steam preflight JSON" >&2
    cat "${tmp}/steam-json.log" "${FAKE_CONTROLLER_LOG}" >&2
    exit 1
}
grep -q "Steam CEF debugging is enabled" "${tmp}/steam-json.log" || {
    echo "the installer did not confirm the opt-in marker creation" >&2
    cat "${tmp}/steam-json.log" >&2
    exit 1
}
unset FAKE_CONTROLLER_LOG FAKE_STEAM_PREREQUISITE

# ── An older controller gets only the actions it can actually run (#49) ────────────────────────
# 0.1.1 stages with `update --check`-style `update` and activates with `upgrade --start`; it has no
# doctor or uninstall. The new launcher must not write actions that fail with "unrecognized
# subcommand", which is exactly what happened on the physical Deck.
legacy_base="${tmp}/legacy-base"
mkdir -p "${legacy_base}" "${tmp}/install-tmp-legacy"
export FAKE_CONTROLLER_CAPABILITIES="update upgrade"
export ZERODECK_TEST_BASE="${legacy_base}"
export ZERODECK_TEST_SUDO_LOG="${tmp}/sudo-legacy.log"
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-legacy" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${legacy_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${legacy_base}/applications" \
ZERODECK_INSTALL_USER_HOME="${legacy_base}/user-home" \
ZERODECK_INSTALL_USER_BIN_DIR="${legacy_base}/user-bin" \
ZERODECK_INSTALL_CONTROLLER="${legacy_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes >"${tmp}/legacy-install.log" 2>&1
grep -q -- "update && .* upgrade --start" "${legacy_base}/applications/zerodeck-update.desktop" || {
    echo "a legacy controller did not get the update/upgrade action" >&2
    cat "${legacy_base}/applications/zerodeck-update.desktop" >&2
    exit 1
}
legacy_helper="$(sed -n 's/^Exec=bash "\(.*\)"$/\1/p' "${legacy_base}/applications/zerodeck-doctor.desktop")"
[[ -x "${legacy_helper}" ]] || {
    echo "a legacy controller did not get a read-only diagnostics helper" >&2
    cat "${legacy_base}/applications/zerodeck-doctor.desktop" >&2
    exit 1
}
if grep -q sudo "${legacy_helper}"; then
    echo "the user-run diagnostics helper must not elevate" >&2
    exit 1
fi
[[ ! -e "${legacy_base}/applications/zerodeck-uninstall.desktop" ]] || {
    echo "a legacy controller was given an unsupported uninstall action" >&2
    exit 1
}
grep -q "Unavailable with the installed controller: uninstall" "${tmp}/legacy-install.log" || {
    echo "the installer did not report the omitted uninstall action" >&2
    cat "${tmp}/legacy-install.log" >&2
    exit 1
}

# ── An unrecognised controller gets no privileged desktop actions at all ──────────────────────
unknown_base="${tmp}/unknown-base"
mkdir -p "${unknown_base}" "${tmp}/install-tmp-unknown"
# A user-owned command at the target name must never be replaced, even when capabilities are
# unknown; the installer reports it instead.
mkdir -p "${unknown_base}/user-bin"
printf '#!/bin/sh\necho mine\n' >"${unknown_base}/user-bin/zerodeck"
FAKE_CONTROLLER_CAPABILITIES=""
export FAKE_CONTROLLER_CAPABILITIES
export ZERODECK_TEST_BASE="${unknown_base}"
export ZERODECK_TEST_SUDO_LOG="${tmp}/sudo-unknown.log"
PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-unknown" \
ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
ZERODECK_INSTALL_ROOT="${unknown_base}/var/lib/zerodeck" \
ZERODECK_INSTALL_APPLICATIONS_DIR="${unknown_base}/applications" \
ZERODECK_INSTALL_USER_HOME="${unknown_base}/user-home" \
ZERODECK_INSTALL_USER_BIN_DIR="${unknown_base}/user-bin" \
ZERODECK_INSTALL_CONTROLLER="${unknown_base}/usr/local/lib/zerodeck/bin/zerodeckctl" \
    "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
    --targets-url "http://127.0.0.1:${port}" --yes >"${tmp}/unknown-install.log" 2>&1
[[ ! -e "${unknown_base}/applications/zerodeck-update.desktop" ]] || {
    echo "an unrecognised controller was given an update action" >&2
    exit 1
}
[[ ! -e "${unknown_base}/applications/zerodeck-uninstall.desktop" ]] || {
    echo "an unrecognised controller was given an uninstall action" >&2
    exit 1
}
grep -q "Unavailable with the installed controller: update uninstall" "${tmp}/unknown-install.log" || {
    echo "the installer did not report the omitted privileged actions" >&2
    cat "${tmp}/unknown-install.log" >&2
    exit 1
}
grep -q "not replacing an existing zerodeck command" "${tmp}/unknown-install.log" || {
    echo "the installer did not report the preserved user command" >&2
    cat "${tmp}/unknown-install.log" >&2
    exit 1
}
grep -q 'echo mine' "${unknown_base}/user-bin/zerodeck" || {
    echo "the installer replaced a user-owned zerodeck command" >&2; exit 1;
}
unset FAKE_CONTROLLER_CAPABILITIES

# ── A failed start must propagate the error and still remove the work directory ────────────────
failed_base="${tmp}/failed-base"
mkdir -p "${failed_base}" "${tmp}/install-tmp-fail"
export FAKE_START_FAIL=1
export ZERODECK_TEST_BASE="${failed_base}"
if PATH="${tmp}/bin:${PATH}" TMPDIR="${tmp}/install-tmp-fail" \
    ZERODECK_INSTALL_SKIP_PREFLIGHT=1 \
    ZERODECK_INSTALL_ROOT="${failed_base}/var/lib/zerodeck" \
    ZERODECK_INSTALL_APPLICATIONS_DIR="${failed_base}/applications" \
    ZERODECK_INSTALL_USER_HOME="${failed_base}/user-home" \
        "${tmp}/install.sh" --allow-http --metadata-url "http://127.0.0.1:${port}" \
        --targets-url "http://127.0.0.1:${port}" --yes >"${tmp}/failed-install.log" 2>&1; then
    echo "error: a failed start was reported as a successful install" >&2
    cat "${tmp}/failed-install.log" >&2
    exit 1
fi
grep -q "rolled back" "${tmp}/failed-install.log" || {
    echo "a failed start did not report the bootstrap rollback" >&2
    cat "${tmp}/failed-install.log" >&2
    exit 1
}
[[ ! -e "${failed_base}/applications/zerodeck-update.desktop" ]] || {
    echo "a failed install wrote Desktop menu entries" >&2; exit 1;
}
if compgen -G "${tmp}/install-tmp-fail/zerodeck-install.*" >/dev/null; then
    echo "the failed installer left a temporary directory behind" >&2
    exit 1
fi
unset FAKE_START_FAIL

# The launcher downloads into a private temporary directory, verifies the installer and keeps the
# terminal open on early failures. It must never execute from a predictable /tmp path.
launcher="${repo_root}/deploy/update/ZeroDeck-Install.desktop.in"
grep -q 'mktemp -d' "${launcher}"
grep -q 'install.sh.sha256' "${launcher}"
grep -q 'sha256sum -c install.sh.sha256' "${launcher}"
grep -q 'ZERODECK_INSTALL_PAUSE=1 ZERODECK_INSTALL_PINNED_TAG=__ZERODECK_TAG__' "${launcher}"
grep -q 'ZERODECK_INSTALL_DESCRIPTOR_URL=https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels/releases/__ZERODECK_TAG__/install-release.json' "${launcher}"
grep -q "Press Enter to close" "${launcher}"
if grep -q 'cd /tmp &&' "${launcher}"; then
    echo "error: the launcher still uses the predictable /tmp working directory" >&2
    exit 1
fi

echo "install manifest and installer tests passed"
