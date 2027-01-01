#!/usr/bin/env bash
# Smoke test for the documented `just website` preview path in Docker:
#   - starts `just website-blood-serve` on a free loopback port
#   - fetches http://127.0.0.1:<port>/zerodeck/ and /zerodeck/docs/ from the host
#   - requires HTTP 200 and the rendered landing copy, then stops the server
#
# Usage: bash scripts/tests/website-smoke.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
cd "${ROOT}"

TMP_BASE="${TMPDIR:-/var/tmp}"
LOG_DIR="$(mktemp -d "${TMP_BASE}/zd-website-smoke.XXXXXX")"
SERVE_LOG="${LOG_DIR}/serve.log"
SERVE_PID=""
CONTAINER_ID=""
BEFORE_CONTAINERS="$(docker ps -q --filter 'label=com.docker.compose.service=dev' 2>/dev/null | sort || true)"

cleanup() {
  if [[ -n "${CONTAINER_ID}" ]]; then
    docker rm -f "${CONTAINER_ID}" >/dev/null 2>&1 || true
  fi
  if [[ -n "${SERVE_PID}" ]]; then
    kill -TERM -"${SERVE_PID}" 2>/dev/null || kill -TERM "${SERVE_PID}" 2>/dev/null || true
    wait "${SERVE_PID}" 2>/dev/null || true
  fi
  rm -rf "${LOG_DIR}"
}
trap cleanup EXIT

fail() {
  printf 'website-smoke: FAIL: %s\n' "$1" >&2
  if [[ -f "${SERVE_LOG}" ]]; then tail -n 40 "${SERVE_LOG}" >&2 || true; fi
  exit 1
}

find_free_port() {
  local port=$((19000 + ($$ % 10000))) attempt=0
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

fetch_status() {
  local url="$1" out="$2"
  curl --silent --show-error --output "${out}" --write-out '%{http_code}' "${url}" 2>>"${SERVE_LOG}" || true
}

PORT="$(find_free_port)" || fail "could not find a free loopback port"
printf 'website-smoke: starting just website-blood-serve on port %s\n' "${PORT}"

if ! [[ -f website/dist-blood/index.html ]]; then
  fail "missing website/dist-blood/index.html; run just website-blood-build first"
fi

setsid env ZERODECK_WEBSITE_BLOOD_PORT="${PORT}" just website-blood-serve >"${SERVE_LOG}" 2>&1 &
SERVE_PID=$!

BODY="${LOG_DIR}/landing.html"
STATUS="000"
for ((i = 0; i < 150; i++)); do
  if ! kill -0 "${SERVE_PID}" 2>/dev/null; then
    fail "website-blood-serve exited before answering on port ${PORT}"
  fi
  for id in $(docker ps -q --filter 'label=com.docker.compose.service=dev' 2>/dev/null || true); do
    if ! grep -qx "${id}" <<<"${BEFORE_CONTAINERS}"; then
      CONTAINER_ID="${id}"
    fi
  done
  STATUS="$(fetch_status "http://127.0.0.1:${PORT}/zerodeck/" "${BODY}")"
  if [[ "${STATUS}" == "200" ]]; then break; fi
  sleep 0.2
done
[[ "${STATUS}" == "200" ]] || fail "http://127.0.0.1:${PORT}/zerodeck/ returned ${STATUS:-no response}"
grep -q 'class="zd-hero-title">ZeroDeck<' "${BODY}" || fail "landing page body is missing the ZeroDeck hero title"

DOCS_STATUS="$(fetch_status "http://127.0.0.1:${PORT}/zerodeck/docs/" "${LOG_DIR}/docs.html")"
[[ "${DOCS_STATUS}" == "200" ]] || fail "http://127.0.0.1:${PORT}/zerodeck/docs/ returned ${DOCS_STATUS:-no response}"
printf 'website-smoke: landing=200 docs=200 PASS\n'
