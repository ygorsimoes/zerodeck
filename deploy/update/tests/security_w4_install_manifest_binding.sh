#!/usr/bin/env bash
# Wave 4 regression test for P1-12:
# `deploy/update/install.sh` local mode must bind explicit `--sha256` / `--generation-sha256`
# arguments to the digests inside a verified `--manifest` before invoking `zerodeck-install host`.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
helper_bin="${ZERODECK_INSTALL_BIN:-${repo_root}/.blood/bin/zerodeck-install}"
if [[ ! -x "${helper_bin}" ]]; then
    echo "error: zerodeck-install binary not found at ${helper_bin}; build apps/installer first" >&2
    exit 1
fi
signer_bin="${ZERODECK_SIGNER_BIN:-$(dirname "${helper_bin}")/zerodeck-signer}"
if [[ ! -x "${signer_bin}" ]]; then
    echo "error: zerodeck-signer binary not found at ${signer_bin}; build apps/signer or set ZERODECK_SIGNER_BIN" >&2
    exit 1
fi

# Compiled-binary presentation contracts: JSON purity, quiet summary semantics, --no-color on
# every subcommand and CI/--no-color disabling ANSI on a color TTY.
ZERODECK_INSTALL_BIN="${helper_bin}" ZERODECK_SIGNER_BIN="${signer_bin}" python3 "${repo_root}/apps/installer/tests/cli_e2e.py"

tmp="$(mktemp -d "${TMPDIR:-/var/tmp}/zerodeck-w4-p112.XXXXXX")"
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
cp "${REAL_HELPER}" "${out}"
CURL
chmod 0755 "${tmp}/bin/curl"

# Generate a real Ed25519 keypair and signed install manifest with digests A.
python3 - "${tmp}" <<'PY'
import hashlib, json, os, subprocess, sys, tarfile, io

tmp = sys.argv[1]

# Generate Ed25519 key using openssl
priv_pem = os.path.join(tmp, "key.pem")
subprocess.check_call(["openssl", "genpkey", "-algorithm", "ED25519", "-out", priv_pem],
                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
pub_der = subprocess.check_output(["openssl", "pkey", "-in", priv_pem, "-pubout", "-outform", "DER"],
                                  stderr=subprocess.DEVNULL)
pub_hex = pub_der[-32:].hex()
with open(os.path.join(tmp, "keys.json"), "w", encoding="utf-8") as fh:
    json.dump({"keys": [pub_hex]}, fh)

def build_manual(path, marker):
    buf = io.BytesIO()
    prefix = "zerodeck-v0.1.7-linux-x86_64"
    with tarfile.open(fileobj=buf, mode="w") as tf:
        dir_ti = tarfile.TarInfo(prefix)
        dir_ti.type = tarfile.DIRTYPE
        dir_ti.mode = 0o755
        tf.addfile(dir_ti)
        for name, mode, data in [
            (f"{prefix}/bin/zerodeckctl", 0o755, f"#!/bin/sh\n# {marker}\n".encode()),
            (f"{prefix}/bin/zerodeck-install", 0o755, b"#!/bin/sh\nexit 0\n"),
            (f"{prefix}/bin/zerodeck-recover", 0o755, b"#!/bin/sh\nexit 0\n"),
            (f"{prefix}/bin/zerodeck", 0o755, b"#!/bin/sh\nexit 0\n"),
            (f"{prefix}/systemd/zerodeck.service", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/systemd/zerodeck-apply.service", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/systemd/zerodeck-admin.service", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/systemd/zerodeck-recovery.service", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/systemd/zerodeck-check.service", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/systemd/zerodeck-check.timer", 0o644, b"[Unit]\nDescription=test\n"),
            (f"{prefix}/trusted-root.json", 0o644, b'{"keys":[]}\n'),
            (f"{prefix}/release.json", 0o644, json.dumps({"version": "0.1.7", "build_id": "build-w4"}).encode()),
        ]:
            ti = tarfile.TarInfo(name)
            ti.size = len(data)
            ti.mode = mode
            tf.addfile(ti, io.BytesIO(data))
    raw = buf.getvalue()
    with open(path, "wb") as fh:
        fh.write(raw)
    return hashlib.sha256(raw).hexdigest(), len(raw)

def build_managed(path, marker):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as tf:
        for name, mode, data in [
            ("bin/zerodeckd", 0o755, f"#!/bin/sh\n# {marker}\n".encode()),
            ("python/zerodeck_py_host/__init__.py", 0o644, b"READY = True\n"),
            ("frontend/index.js", 0o644, b"console.log('ok')\n"),
            ("release.json", 0o644, json.dumps({"version": "0.1.7", "build_id": "build-w4"}).encode()),
        ]:
            ti = tarfile.TarInfo(name)
            ti.size = len(data)
            ti.mode = mode
            tf.addfile(ti, io.BytesIO(data))
    raw = buf.getvalue()
    with open(path, "wb") as fh:
        fh.write(raw)
    return hashlib.sha256(raw).hexdigest(), len(raw)

good_manual_sha, good_manual_size = build_manual(os.path.join(tmp, "manual-good.tar"), "GOOD")
good_managed_sha, good_managed_size = build_managed(os.path.join(tmp, "managed-good.tar"), "GOOD")
evil_manual_sha, _ = build_manual(os.path.join(tmp, "manual-evil.tar"), "EVIL")
evil_managed_sha, _ = build_managed(os.path.join(tmp, "managed-evil.tar"), "EVIL")

manifest = {
    "schema": 1,
    "channel": "stable",
    "sequence": 1,
    "expires": 4102444800,
    "version": "0.1.7",
    "build_id": "build-w4",
    "tag": "v0.1.7",
    "manual": {"name": "manual-good.tar", "digest": good_manual_sha, "size": good_manual_size},
    "managed": {"name": "managed-good.tar", "digest": good_managed_sha, "size": good_managed_size},
}
manifest_path = os.path.join(tmp, "install.json")
with open(manifest_path, "wb") as fh:
    fh.write((json.dumps(manifest) + "\n").encode())

sig_bin = os.path.join(tmp, "install.json.sig.bin")
subprocess.check_call(["openssl", "pkeyutl", "-sign", "-inkey", priv_pem,
                       "-rawin", "-in", manifest_path, "-out", sig_bin],
                      stderr=subprocess.DEVNULL)
with open(sig_bin, "rb") as fh:
    sig_hex = fh.read().hex()
with open(os.path.join(tmp, "install.json.sig"), "w", encoding="utf-8") as fh:
    fh.write(sig_hex + "\n")

with open(os.path.join(tmp, "digests.env"), "w", encoding="utf-8") as fh:
    fh.write(f"PUB_HEX={pub_hex}\n")
    fh.write(f"GOOD_MANUAL_SHA={good_manual_sha}\n")
    fh.write(f"GOOD_MANAGED_SHA={good_managed_sha}\n")
    fh.write(f"EVIL_MANUAL_SHA={evil_manual_sha}\n")
    fh.write(f"EVIL_MANAGED_SHA={evil_managed_sha}\n")
PY

# shellcheck disable=SC1090,SC1091 # Generated digest file is created by the Python snippet above.
source "${tmp}/digests.env"

helper_sha="$(sha256sum "${helper_bin}" | cut -d' ' -f1)"
sed \
    -e "s/__ZERODECK_TAG__/v0.1.7/" \
    -e "s/__ZERODECK_INSTALLER_SHA256__/${helper_sha}/" \
    -e "s/__ZERODECK_TRUSTED_KEYS__/${PUB_HEX}/" \
    "${repo_root}/deploy/update/install.sh" >"${tmp}/install.sh"

# Case 1: both --sha256 and --generation-sha256 differ from the signed manifest.
echo "=== Case 1: mismatched explicit --sha256 and --generation-sha256 with valid --manifest ==="
set +e
case1_out="$(PATH="${tmp}/bin:${PATH}" REAL_HELPER="${helper_bin}" \
    bash "${tmp}/install.sh" \
        --package "${tmp}/manual-evil.tar" --sha256 "${EVIL_MANUAL_SHA}" \
        --generation "${tmp}/managed-evil.tar" --generation-sha256 "${EVIL_MANAGED_SHA}" \
        --manifest "${tmp}/install.json" --signature "${tmp}/install.json.sig" \
        --trusted-root "${tmp}/keys.json" \
        --root "${tmp}/root1" --controller-root "${tmp}/ctrl1" \
        --systemd-dir "${tmp}/sys1" --config-dir "${tmp}/cfg1" \
        --keep-list-dir "${tmp}/keep1" --data-dir "${tmp}/data1" \
        --check --yes --allow-http --targets-url http://127.0.0.1:9/releases 2>&1)"
case1_rc=$?
set -e
echo "exit=${case1_rc}"
echo "${case1_out}"

# Case 2: only --sha256 differs from the signed manifest (--generation-sha256 omitted).
echo "=== Case 2: mismatched explicit --sha256 only (--generation-sha256 omitted) ==="
set +e
case2_out="$(PATH="${tmp}/bin:${PATH}" REAL_HELPER="${helper_bin}" \
    bash "${tmp}/install.sh" \
        --package "${tmp}/manual-evil.tar" --sha256 "${EVIL_MANUAL_SHA}" \
        --generation "${tmp}/managed-good.tar" \
        --manifest "${tmp}/install.json" --signature "${tmp}/install.json.sig" \
        --trusted-root "${tmp}/keys.json" \
        --root "${tmp}/root2" --controller-root "${tmp}/ctrl2" \
        --systemd-dir "${tmp}/sys2" --config-dir "${tmp}/cfg2" \
        --keep-list-dir "${tmp}/keep2" --data-dir "${tmp}/data2" \
        --check --yes --allow-http --targets-url http://127.0.0.1:9/releases 2>&1)"
case2_rc=$?
set -e
echo "exit=${case2_rc}"
echo "${case2_out}"

failed=0
if [[ "${case1_rc}" -eq 0 ]]; then
    echo "W4-P1-12 REPRODUCED (case 1): install.sh accepted mismatched explicit --sha256/--generation-sha256 against signed manifest" >&2
    failed=1
fi
if ! grep -qi "does not match" <<<"${case2_out}"; then
    echo "W4-P1-12 REPRODUCED (case 2): install.sh silently overwrote mismatched explicit --sha256 instead of rejecting (exit=${case2_rc})" >&2
    failed=1
fi
exit "${failed}"
