#!/usr/bin/env bash
# Smoke test for scripts/dev.sh:
#   - `dev.sh --build-only` produces all three binaries, frontend/dist, dev.env and bin/zd
#   - dev-cli-contracts.sh checks the delegated CLI contracts against the built binaries
#   - a short `dev.sh run` session serves /healthz, /readyz (python_host_ready + frontend_ready)
#     and /frontend/index.js; `zd status` and `zd doctor` run against the dev home
#
# Runtime selection: `ZERODECK_SMOKE_RUNTIME=auto|native|docker` or argv[1] = native|docker.
#
# Runnable from a checkout inside the pinned images:
#   # Host with Docker and zerodeck-blood-dev:0.0.28 + zerodeck-frontend-build:local images:
#   ZERODECK_SMOKE_RUNTIME=docker bash scripts/tests/dev-smoke.sh
#   # Inside the dev image (native Blood + Node/pnpm; writable checkout mount for frontend/dist):
#   docker run --rm --user "$(id -u):$(id -g)" -e HOME=/home/dev \
#     -v "$PWD:/workspace" -w /workspace zerodeck-dev:local bash scripts/tests/dev-smoke.sh native
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
RUNTIME="${1:-${ZERODECK_SMOKE_RUNTIME:-auto}}"
case "${RUNTIME}" in
  auto|native|docker) ;;
  *) printf 'dev-smoke: invalid runtime %s (expected auto, native or docker)\n' "${RUNTIME}" >&2; exit 2 ;;
esac

TMP_BASE="${TMPDIR:-/tmp}"
HOME_DIR="$(mktemp -d "${TMP_BASE}/zd-dev-smoke.XXXXXX")"
RUN_LOG="${HOME_DIR}/smoke-run.log"
DEV_PID=""
DEV_ARGS=()
if [[ "${RUNTIME}" == "native" ]]; then DEV_ARGS+=(--native); fi
if [[ "${RUNTIME}" == "docker" ]]; then DEV_ARGS+=(--docker); fi

fail() {
  printf 'dev-smoke: FAIL: %s\n' "$1" >&2
  if [[ -n "${DEV_PID}" && -f "${RUN_LOG}" ]]; then tail -n 40 "${RUN_LOG}" >&2 || true; fi
  if [[ -f "${HOME_DIR}/logs/daemon.log" ]]; then tail -n 40 "${HOME_DIR}/logs/daemon.log" >&2 || true; fi
  exit 1
}

cleanup() {
  if [[ -n "${DEV_PID}" ]] && kill -0 "${DEV_PID}" 2>/dev/null; then
    kill -TERM "${DEV_PID}" 2>/dev/null || true
    wait "${DEV_PID}" 2>/dev/null || true
  fi
  rm -rf "${HOME_DIR}"
}
trap cleanup EXIT

bash "${ROOT}/scripts/tests/dev-options.sh"
python3 "${ROOT}/scripts/tests/dev-terminal.py"
bash "${ROOT}/scripts/tests/dev-bootstrap.sh"

find_free_port() {
  local port=$((18000 + ($$ % 10000))) attempt=0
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
PORT="$(find_free_port)" || fail "could not find a free high loopback port"

if command -v curl >/dev/null 2>&1; then
  HTTP_TOOL="curl"
elif command -v wget >/dev/null 2>&1; then
  HTTP_TOOL="wget"
else
  fail "curl or wget is required"
fi

http_status() {
  local url="$1" code=""
  if [[ "${HTTP_TOOL}" == "curl" ]]; then
    code="$(curl -sS --max-time 2 -o /dev/null -w '%{http_code}' "${url}" 2>/dev/null || true)"
  else
    code="$(wget -q -T 2 -S -O /dev/null "${url}" 2>&1 | awk 'toupper($1) ~ /^HTTP\// {c=$2} END {print c}' || true)"
  fi
  printf '%s' "${code}"
}

fetch_body() {
  local url="$1" header="${2:-}"
  if [[ "${HTTP_TOOL}" == "curl" ]]; then
    if [[ -n "${header}" ]]; then
      curl -fsS --max-time 2 -H "${header}" "${url}" 2>/dev/null
    else
      curl -fsS --max-time 2 "${url}" 2>/dev/null
    fi
  else
    if [[ -n "${header}" ]]; then
      wget -q -T 2 -O - --header="${header}" "${url}" 2>/dev/null
    else
      wget -q -T 2 -O - "${url}" 2>/dev/null
    fi
  fi
}

printf 'dev-smoke: runtime=%s port=%s home=%s\n' "${RUNTIME}" "${PORT}" "${HOME_DIR}"

"${ROOT}/scripts/dev.sh" --build-only --home "${HOME_DIR}" --port "${PORT}" "${DEV_ARGS[@]}"
printf 'dev-smoke: build-only completed\n'

for bin in zerodeckd zerodeck zerodeckctl; do
  [[ -x "${HOME_DIR}/bin/${bin}" ]] || fail "missing executable ${HOME_DIR}/bin/${bin}"
done
[[ -f "${HOME_DIR}/dev.env" ]] || fail "missing ${HOME_DIR}/dev.env"
[[ -x "${HOME_DIR}/bin/zd" ]] || fail "missing executable ${HOME_DIR}/bin/zd"
[[ -f "${HOME_DIR}/plugins/ci-echo/plugin.json" ]] || fail "demo plugin ci-echo was not installed"
for dir in bin plugins data settings logs update-root; do
  [[ -d "${HOME_DIR}/${dir}" ]] || fail "missing dev-home directory ${HOME_DIR}/${dir}"
done
[[ ! -e "${HOME_DIR}/homebrew" ]] || fail "unused homebrew directory should not be created"
FRONTEND_DIR="$(. "${HOME_DIR}/dev.env"; printf '%s' "${ZERODECK_FRONTEND_DIR:-}")"
[[ -n "${FRONTEND_DIR}" ]] || fail "dev.env does not export ZERODECK_FRONTEND_DIR"
[[ -f "${FRONTEND_DIR}/index.js" ]] || fail "missing built frontend bundle at ${FRONTEND_DIR}/index.js"
[[ "${FRONTEND_DIR}" == "${HOME_DIR}/frontend-dist" ]] || fail "--home frontend leaked outside the dev home: ${FRONTEND_DIR}"
grep -q '^export ZERODECK_READY_URL=' "${HOME_DIR}/dev.env" || fail "dev.env does not export ZERODECK_READY_URL"
grep -q "http://127.0.0.1:${PORT}" "${HOME_DIR}/dev.env" || fail "dev.env ZERODECK_READY_URL does not use port ${PORT}"
grep -q '^export ZERODECK_PYTHON_BIN=' "${HOME_DIR}/dev.env" || fail "dev.env does not export ZERODECK_PYTHON_BIN"
if grep -q 'ZERODECK_DEV_PORT' "${HOME_DIR}/dev.env"; then fail "dev.env still exports dead ZERODECK_DEV_PORT"; fi
[[ ! -e "${HOME_DIR}/frontend-src" ]] || fail "staged frontend-src was not removed after build"

bash "${ROOT}/scripts/tests/dev-cli-contracts.sh" "${HOME_DIR}"

"${ROOT}/scripts/dev.sh" run --home "${HOME_DIR}" --port "${PORT}" --no-cef-check "${DEV_ARGS[@]}" >"${RUN_LOG}" 2>&1 &
DEV_PID=$!

healthy=0
for ((i = 0; i < 150; i++)); do
  if ! kill -0 "${DEV_PID}" 2>/dev/null; then
    fail "dev.sh run exited before becoming healthy"
  fi
  if [[ "$(http_status "http://127.0.0.1:${PORT}/healthz")" == "200" ]]; then
    healthy=1
    break
  fi
  sleep 0.2
done
[[ "${healthy}" -eq 1 ]] || fail "/healthz did not return 200"

TOKEN="$(fetch_body "http://127.0.0.1:${PORT}/auth/token" || true)"
TOKEN="${TOKEN//$'\r'/}"
TOKEN="${TOKEN//$'\n'/}"
[[ -n "${TOKEN}" ]] || fail "/auth/token returned no token"
READY_BODY="$(fetch_body "http://127.0.0.1:${PORT}/readyz" "X-Decky-Auth: ${TOKEN}" || true)"
[[ "${READY_BODY}" == *'"python_host_ready":true'* ]] || fail "/readyz missing python_host_ready:true (${READY_BODY})"
[[ "${READY_BODY}" == *'"frontend_ready":true'* ]] || fail "/readyz missing frontend_ready:true (${READY_BODY})"
FRONTEND_CODE="$(http_status "http://127.0.0.1:${PORT}/frontend/index.js")"
[[ "${FRONTEND_CODE}" == "200" ]] || fail "/frontend/index.js returned ${FRONTEND_CODE}"
printf 'dev-smoke: healthz=200 readyz=ok frontend=200\n'

set +e
"${HOME_DIR}/bin/zd" status >"${HOME_DIR}/zd-status.out" 2>&1
STATUS_RC=$?
"${HOME_DIR}/bin/zd" doctor >"${HOME_DIR}/zd-doctor.out" 2>&1
DOCTOR_RC=$?
set -e
[[ "${STATUS_RC}" -eq 0 ]] || fail "zd status exited ${STATUS_RC}: $(head -n 3 "${HOME_DIR}/zd-status.out")"
# A dev update-root has no installed generation/systemd units, so zerodeckctl doctor may
# report failures (exit 1) while still printing a complete diagnostics report.
[[ "${DOCTOR_RC}" -eq 0 || "${DOCTOR_RC}" -eq 1 ]] || fail "zd doctor exited ${DOCTOR_RC}: $(head -n 3 "${HOME_DIR}/zd-doctor.out")"
grep -q 'update root' "${HOME_DIR}/zd-doctor.out" || fail "zd doctor output missing update root report"
printf 'dev-smoke: zd status rc=%s zd doctor rc=%s\n' "${STATUS_RC}" "${DOCTOR_RC}"

kill -TERM "${DEV_PID}"
set +e
wait "${DEV_PID}"
RUN_RC=$?
set -e
DEV_PID=""
[[ "${RUN_RC}" -eq 0 ]] || fail "dev.sh run exited ${RUN_RC} after SIGTERM (expected 0)"
printf 'dev-smoke: graceful shutdown rc=0\n'
printf 'dev-smoke: PASS\n'
