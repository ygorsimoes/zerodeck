#!/usr/bin/env bash
# Contract tests for the public CLI behavior added by the DX bootstrap blocks.
#
# Usage: dev-cli-contracts.sh <dev-home>
# The dev home must already contain built bin/zerodeck and bin/zerodeckctl (for example from
# `./scripts/dev --build-only`). Runs without network access and without touching the checkout.
set -euo pipefail

DEV_HOME="${1:-${ZERODECK_DEV_HOME:-}}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/zd-dev-cli-contracts.XXXXXX")"
PIDS=()
RC=0
OUT=""

cleanup() {
  local pid
  for pid in "${PIDS[@]:-}"; do
    if [[ -n "${pid}" ]]; then kill -KILL "${pid}" 2>/dev/null || true; fi
  done
  rm -rf "${WORK}"
}
trap cleanup EXIT

fail() {
  printf 'dev-cli-contracts: FAIL: %s\n' "$1" >&2
  if [[ -n "${OUT}" ]]; then printf '%s\n' "${OUT}" | tail -n 30 >&2; fi
  exit 1
}

if [[ -z "${DEV_HOME}" || ! -x "${DEV_HOME}/bin/zerodeck" || ! -x "${DEV_HOME}/bin/zerodeckctl" ]]; then
  fail "usage: dev-cli-contracts.sh <dev-home-with-built-binaries>"
fi
ZERODECK_BIN="${DEV_HOME}/bin/zerodeck"
CONTROLLER_BIN="${DEV_HOME}/bin/zerodeckctl"

run_capture() {
  local outfile="$1"; shift
  set +e
  "$@" >"${outfile}" 2>&1
  RC=$?
  set -e
  OUT="$(cat "${outfile}")"
}

expect_rc() {
  local want="$1" what="$2"
  [[ "${RC}" -eq "${want}" ]] || fail "${what}: expected exit ${want}, got ${RC}"
}

expect_contains() {
  local needle="$1" what="$2"
  [[ "${OUT}" == *"${needle}"* ]] || fail "${what}: output missing '${needle}'"
}

expect_not_contains() {
  local needle="$1" what="$2"
  [[ "${OUT}" != *"${needle}"* ]] || fail "${what}: output unexpectedly contains '${needle}'"
}

find_free_port() {
  local port=$((23000 + ($$ % 12000))) attempt=0
  while (( attempt < 200 )); do
    if ! (exec 3<>"/dev/tcp/127.0.0.1/${port}") 2>/dev/null; then
      printf '%s' "${port}"
      return 0
    fi
    port=$((port + 1))
    attempt=$((attempt + 1))
  done
  return 1
}

write_exec() {
  local path="$1"
  printf '%s\n' "$2" > "${path}"
  chmod 0755 "${path}"
}

# --- A dev home suppresses sudo for mutating commands -----------------------------------------
home="${WORK}/devhome"
mkdir -p "${home}/bin" "${home}/logs" "${home}/data" "${home}/settings" "${home}/update-root" "${home}/plugins"
arg_log="${WORK}/controller-args.log"
sudo_log="${WORK}/sudo-calls.log"
fake_controller="${home}/bin/zerodeckctl"
write_exec "${fake_controller}" '#!/bin/sh
printf "%s\n" "$*" >> "${ARG_LOG}"
printf "ok\n"
exit 0'
cat > "${home}/dev.env" <<EOF
export ZERODECK_DEV_HOME=${home}
export ZERODECK_CONTROLLER=${fake_controller}
export ZERODECK_UPDATE_ROOT=${home}/update-root
export UNPRIVILEGED_PATH=${home}
export PRIVILEGED_PATH=${home}
export DECKY_USER_HOME=${home}
EOF
mkdir -p "${WORK}/fakebin"
write_exec "${WORK}/fakebin/sudo" '#!/bin/sh
printf "%s\n" "$*" >> "${SUDO_LOG}"
printf "sudo should not be invoked\n" >&2
exit 99'
base_path="${WORK}/fakebin:${PATH}"

# Case 1: the generated dev environment exports ZERODECK_DEV_HOME.
for spec in "update|update" "qam off|qam off" "rollback|rollback"; do
  label="${spec%%|*}"
  expected="${spec##*|}"
  read -r -a argv <<< "${label}"
  : > "${sudo_log}"
  : > "${arg_log}"
  run_capture "${WORK}/out-${label// /-}" env \
    HOME="${WORK}/scratch-home" \
    ZERODECK_DEV_HOME="${home}" \
    ZERODECK_CONTROLLER="${fake_controller}" \
    ZERODECK_UPDATE_ROOT="${home}/update-root" \
    ZERODECK_CONFIG_DIR="${WORK}/config" \
    PATH="${base_path}" SUDO_LOG="${sudo_log}" ARG_LOG="${arg_log}" \
    "${ZERODECK_BIN}" "${argv[@]}"
  expect_rc 0 "zd ${label} with ZERODECK_DEV_HOME"
  expect_contains "ok" "zd ${label} with ZERODECK_DEV_HOME"
  [[ ! -s "${sudo_log}" ]] || fail "zd ${label} invoked sudo: $(cat "${sudo_log}")"
  grep -q "^${expected}" "${arg_log}" || fail "zd ${label} did not delegate '${expected}': $(cat "${arg_log}")"
done

# Case 2: only dev.env is present (ZERODECK_DEV_HOME is not exported).
for spec in "update|update" "qam off|qam off" "rollback|rollback"; do
  label="${spec%%|*}"
  expected="${spec##*|}"
  read -r -a argv <<< "${label}"
  : > "${sudo_log}"
  : > "${arg_log}"
  run_capture "${WORK}/out-marker-${label// /-}" env -u ZERODECK_DEV_HOME \
    HOME="${WORK}/scratch-home" \
    ZERODECK_CONTROLLER="${fake_controller}" \
    ZERODECK_UPDATE_ROOT="${home}/update-root" \
    ZERODECK_CONFIG_DIR="${WORK}/config" \
    PATH="${base_path}" SUDO_LOG="${sudo_log}" ARG_LOG="${arg_log}" \
    "${ZERODECK_BIN}" "${argv[@]}"
  expect_rc 0 "zd ${label} with dev.env marker"
  expect_contains "ok" "zd ${label} with dev.env marker"
  [[ ! -s "${sudo_log}" ]] || fail "zd ${label} with dev.env marker invoked sudo: $(cat "${sudo_log}")"
  grep -q "^${expected}" "${arg_log}" || fail "zd ${label} with dev.env marker did not delegate '${expected}'"
done

# --- ZERODECK_DEV_PORT is honoured by `zd url` -------------------------------------------------
port="$(find_free_port)" || fail "could not find a free loopback port"
run_capture "${WORK}/out-url" env -u ZERODECK_READY_URL -u ZERODECK_DEV_HOME \
  HOME="${WORK}/scratch-home" ZERODECK_DEV_PORT="${port}" PATH="${base_path}" \
  "${ZERODECK_BIN}" url
expect_rc 0 "zd url with ZERODECK_DEV_PORT"
expect_contains "url:        http://127.0.0.1:${port}" "zd url reports the DEV_PORT endpoint"
expect_contains "http://127.0.0.1:${port}/readyz" "zd url reports the ready endpoint"

run_capture "${WORK}/out-url-json" env -u ZERODECK_READY_URL -u ZERODECK_DEV_HOME \
  HOME="${WORK}/scratch-home" ZERODECK_DEV_PORT="${port}" PATH="${base_path}" \
  "${ZERODECK_BIN}" url --json
expect_rc 0 "zd url --json with ZERODECK_DEV_PORT"
expect_contains "\"url\":\"http://127.0.0.1:${port}\"" "zd url --json reports the DEV_PORT endpoint"

# --- ZERODECK_DEV_PORT is honoured by `zd reset-cef` -------------------------------------------
server_port="$(find_free_port)" || fail "could not find a free loopback port for reset-cef"
server_log="${WORK}/reset-server.log"
cat > "${WORK}/reset_server.py" <<'PY'
import http.server
import sys

port = int(sys.argv[1])
log = sys.argv[2]

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open(log, "a", encoding="utf-8") as handle:
            handle.write(f"GET {self.path}\n")
        if self.path == "/auth/token":
            body = b"contract-token\n"
            self.send_response(200)
        else:
            body = b"not found"
            self.send_response(404)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        with open(log, "a", encoding="utf-8") as handle:
            handle.write(f"POST {self.path}\n")
        if self.path == "/cef/reset":
            body = b'{"reset":true}'
            self.send_response(200)
        else:
            body = b"not found"
            self.send_response(404)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        return

http.server.HTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY
python3 "${WORK}/reset_server.py" "${server_port}" "${server_log}" &
server_pid=$!
PIDS+=("${server_pid}")
for _ in $(seq 1 50); do
  if (exec 3<>"/dev/tcp/127.0.0.1/${server_port}") 2>/dev/null; then break; fi
  sleep 0.05
done
run_capture "${WORK}/out-reset-cef" env -u ZERODECK_READY_URL \
  HOME="${WORK}/scratch-home" \
  ZERODECK_DEV_HOME="${home}" \
  ZERODECK_CONTROLLER="${CONTROLLER_BIN}" \
  ZERODECK_UPDATE_ROOT="${home}/update-root" \
  ZERODECK_CONFIG_DIR="${WORK}/config" \
  ZERODECK_DEV_PORT="${server_port}" \
  PATH="${base_path}" \
  "${ZERODECK_BIN}" reset-cef
expect_rc 0 "zd reset-cef with ZERODECK_DEV_PORT"
expect_contains "CEF safe mode reset: true" "zd reset-cef succeeds against the DEV_PORT listener"
grep -q "^POST /cef/reset$" "${server_log}" || fail "zd reset-cef did not POST /cef/reset to the DEV_PORT listener"
kill -TERM "${server_pid}" 2>/dev/null || true
wait "${server_pid}" 2>/dev/null || true

# --- `zd logs` reads <home>/logs/daemon.log ----------------------------------------------------
printf 'contract-log-marker-line\n' > "${home}/logs/daemon.log"
run_capture "${WORK}/out-logs" env -u ZERODECK_READY_URL \
  HOME="${WORK}/scratch-home" \
  ZERODECK_DEV_HOME="${home}" \
  ZERODECK_CONTROLLER="${CONTROLLER_BIN}" \
  ZERODECK_UPDATE_ROOT="${home}/update-root" \
  ZERODECK_CONFIG_DIR="${WORK}/config" \
  PATH="${base_path}" \
  "${ZERODECK_BIN}" logs
expect_rc 0 "zd logs in a dev home"
expect_contains "contract-log-marker-line" "zd logs reads the dev daemon.log"

# Also detect the dev home from the --root parent dev.env marker without ZERODECK_DEV_HOME.
run_capture "${WORK}/out-logs-marker" env -u ZERODECK_READY_URL -u ZERODECK_DEV_HOME \
  HOME="${WORK}/scratch-home" \
  ZERODECK_CONTROLLER="${CONTROLLER_BIN}" \
  ZERODECK_UPDATE_ROOT="${home}/update-root" \
  ZERODECK_CONFIG_DIR="${WORK}/config" \
  PATH="${base_path}" \
  "${ZERODECK_BIN}" logs --json
expect_rc 0 "zd logs --json with dev.env marker"
expect_contains "\"contract-log-marker-line\"" "zd logs --json reads the dev daemon.log"

# --- `zd repair` reports the managed-only message in a dev home -------------------------------
run_capture "${WORK}/out-repair" env -u ZERODECK_READY_URL \
  HOME="${WORK}/scratch-home" \
  ZERODECK_DEV_HOME="${home}" \
  ZERODECK_CONTROLLER="${CONTROLLER_BIN}" \
  ZERODECK_UPDATE_ROOT="${home}/update-root" \
  ZERODECK_CONFIG_DIR="${WORK}/config" \
  PATH="${base_path}" \
  "${ZERODECK_BIN}" --check repair
expect_rc 1 "zd repair in a dev home"
expect_contains "repair is for managed installs" "zd repair explains it is managed-only"
expect_contains "./scripts/dev.sh setup" "zd repair points at dev.sh setup"
expect_contains "./scripts/dev.sh doctor" "zd repair points at dev.sh doctor"
expect_not_contains "install.sh --force-reinstall" "zd repair does not suggest the managed installer command"

# --- Missing libsodium produces the actionable loader hint ------------------------------------
# A direct `zerodeckctl --help` cannot print anything when libsodium.so.23 is absent: the kernel
# dynamic loader rejects the ELF before `main` runs and exits 127 with raw loader text. The
# actionable hint lives in the public `zerodeck` wrapper, which translates a delegated controller
# loader failure; this shim reproduces exactly that child stderr/exit without uninstalling a
# system library inside the test container.
shim="${WORK}/loader-shim-zerodeckctl"
write_exec "${shim}" '#!/bin/sh
printf "zerodeckctl: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory\n" >&2
exit 127'
run_capture "${WORK}/out-libsodium" env -u ZERODECK_READY_URL -u ZERODECK_DEV_HOME \
  HOME="${WORK}/scratch-home" \
  ZERODECK_CONFIG_DIR="${WORK}/config" \
  PATH="${base_path}" \
  "${ZERODECK_BIN}" --controller "${shim}" --root "${home}/update-root" status
expect_rc 127 "delegated controller loader failure"
expect_contains "libsodium.so.23" "loader hint names the missing library"
expect_contains "next:" "loader hint includes a next step"
expect_contains "./scripts/dev.sh doctor" "loader hint points at dev.sh doctor"
expect_contains "Docker" "loader hint mentions Docker"
expect_contains "docs/guides/quickstart.md#prerequisites" "loader hint links the prerequisites section"

printf 'dev-cli-contracts: PASS\n'
