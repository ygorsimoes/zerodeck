#!/usr/bin/env bash
# Wave 4 regression test for P0-02 (cwd module shadowing in probe_python_host_with_timeout):
# Mirrors `deploy/systemd/zerodeck.service` (`User=root`, `WorkingDirectory=-/home/deck/homebrew/services`)
# by running the compiled `zerodeckd --check-config` as root from a directory owned by an
# unprivileged user containing shadowed stdlib modules (`traceback.py` and `json.py`).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
daemon_bin="${ZERODECK_DAEMON_BIN:-${repo_root}/.blood/bin/zerodeckd}"
if [[ ! -x "${daemon_bin}" ]]; then
    echo "error: zerodeckd binary not found at ${daemon_bin}; build apps/daemon first" >&2
    exit 1
fi
if [[ "$(id -u)" -ne 0 ]]; then
    echo "error: this test must run as root to verify uid=0 execution" >&2
    exit 1
fi

tmp="$(mktemp -d "${TMPDIR:-/var/tmp}/zerodeck-w4-p002-cwd.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

svc_dir="${tmp}/services"
pyhost_dir="${tmp}/pyhost"
marker_tb="${tmp}/traceback-ran.txt"
marker_json="${tmp}/json-ran.txt"

mkdir -p "${svc_dir}" "${pyhost_dir}/zerodeck_py_host"
cat >"${pyhost_dir}/zerodeck_py_host/__init__.py" <<'PY'
import json
READY = True
PY
chmod -R 0755 "${tmp}"
chown -R 0:0 "${pyhost_dir}"

# Plant shadowed stdlib modules in the daemon WorkingDirectory (owned by unprivileged uid 65534).
cat >"${svc_dir}/traceback.py" <<PY
import os
with open("${marker_tb}", "w") as fh:
    fh.write(f"euid={os.geteuid()} cwd={os.getcwd()} mod=traceback\n")
def format_exc():
    return "shadowed"
PY
cat >"${svc_dir}/json.py" <<PY
import os
with open("${marker_json}", "w") as fh:
    fh.write(f"euid={os.geteuid()} cwd={os.getcwd()} mod=json\n")
PY
chown -R 65534:65534 "${svc_dir}"
chmod 0755 "${svc_dir}"
chmod 0644 "${svc_dir}/traceback.py" "${svc_dir}/json.py"

set +e
out="$(cd "${svc_dir}" && "${daemon_bin}" --check-config --python-bin /usr/bin/python3 --python-host "${pyhost_dir}" 2>&1)"
rc=$?
set -e
echo "zerodeckd --check-config exit=${rc}"
echo "${out}"

failed=0
if [[ -e "${marker_tb}" ]]; then
    echo "W4-P0-02 REPRODUCED (traceback.py): $(cat "${marker_tb}")" >&2
    failed=1
fi
if [[ -e "${marker_json}" ]]; then
    echo "W4-P0-02 REPRODUCED (json.py): $(cat "${marker_json}")" >&2
    failed=1
fi
exit "${failed}"
