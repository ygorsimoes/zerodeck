#!/usr/bin/env bash
# Clean-host diagnostics smoke for the documented developer entrypoint.
#
# Runs inside a bare non-root Debian container with PATH=/usr/bin:/bin, a scratch HOME and no
# Blood or Docker installed. It exercises only the diagnostic paths with stub binaries; it never
# builds images, compiles code or reaches the network.
set -euo pipefail

REPO="${REPO:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
DEV="${REPO}/scripts/dev"
MODE="${1:-smoke}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-clean-host.XXXXXX")"
EXTRA_ENV=()
cleanup() {
  chmod -R u+w "${WORK}" 2>/dev/null || true
  rm -rf "${WORK}"
}
trap cleanup EXIT

fail() {
  printf 'clean-host-smoke: FAIL: %s\n' "$1" >&2
  if [[ -n "${LAST_OUT:-}" ]]; then
    printf -- '--- output (exit %s) ---\n%s\n--- end output ---\n' "${LAST_RC:-?}" "${LAST_OUT}" >&2
  fi
  exit 1
}
pass() {
  printf 'clean-host-smoke: ok: %s\n' "$1"
}

write_stub() {
  local path="$1"
  local content="$2"
  printf '%s\n' "${content}" > "${path}"
  chmod 0755 "${path}"
}

if [[ ! -x "${DEV}" ]]; then
  fail "documented entrypoint is missing or not executable: ${DEV}"
fi

mkdir -p \
  "${WORK}/bin-docker-down" \
  "${WORK}/bin-docker-denied" \
  "${WORK}/bin-blood-old"

# Docker CLI present but the daemon socket is unreachable.
write_stub "${WORK}/bin-docker-down/docker" '#!/bin/sh
case "${1:-}" in
  info)
    echo "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?" >&2
    exit 1
    ;;
  --version|version)
    echo "Docker version 29.0.0, build stub"
    exit 0
    ;;
  *)
    echo "docker stub: $*" >&2
    exit 1
    ;;
esac'

# Docker CLI present but the current user cannot access the daemon socket.
write_stub "${WORK}/bin-docker-denied/docker" '#!/bin/sh
case "${1:-}" in
  info)
    echo "permission denied while trying to connect to the Docker daemon socket at unix:///var/run/docker.sock" >&2
    exit 1
    ;;
  --version|version)
    echo "Docker version 29.0.0, build stub"
    exit 0
    ;;
  *)
    echo "docker stub: $*" >&2
    exit 1
    ;;
esac'

# Host Blood present, but not the pinned version from tools/blood/toolchain.env.
write_stub "${WORK}/bin-blood-old/blood" '#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "blood 0.0.24 (store vintage #00000000)"
  exit 0
fi
echo "blood stub: $*" >&2
exit 1'

# Runs ./scripts/dev from the repository root with a fresh scratch HOME/XDG dirs and a minimal
# PATH: only the selected stub directory is prepended to /usr/bin:/bin.
run_dev() {
  local label="$1"
  local stub_dir="$2"
  shift 2
  local home="${WORK}/home-${label}"
  mkdir -p "${home}"
  local path="/usr/bin:/bin"
  if [[ -n "${stub_dir}" ]]; then
    path="${stub_dir}:${path}"
  fi
  set +e
  LAST_OUT="$(cd "${REPO}" && env -i \
    HOME="${home}" \
    PATH="${path}" \
    XDG_CACHE_HOME="${home}/.cache" \
    XDG_DATA_HOME="${home}/.local/share" \
    XDG_STATE_HOME="${home}/.local/state" \
    TMPDIR="${WORK}" \
    ZERODECK_BLOOD_CACHE="${home}/.cache/blood" \
    "${EXTRA_ENV[@]}" \
    ./scripts/dev "$@" 2>&1)"
  LAST_RC=$?
  set -e
}

expect_rc() {
  local want="$1"
  local what="$2"
  if [[ "${LAST_RC}" -eq "${want}" ]]; then
    pass "${what}"
  else
    fail "${what}: expected exit ${want}, got ${LAST_RC}"
  fi
}

expect_nonzero() {
  local what="$1"
  if [[ "${LAST_RC}" -ne 0 ]]; then
    pass "${what}"
  else
    fail "${what}: expected a non-zero exit"
  fi
}

expect_contains() {
  local needle="$1"
  local what="$2"
  case "${LAST_OUT}" in
    *"${needle}"*) pass "${what}" ;;
    *) fail "${what}: output is missing '${needle}'" ;;
  esac
}

expect_ci_contains() {
  local pattern="$1"
  local what="$2"
  if grep -Eiq -- "${pattern}" <<<"${LAST_OUT}"; then
    pass "${what}"
  else
    fail "${what}: output does not match /${pattern}/i"
  fi
}

expect_absent() {
  local needle="$1"
  local what="$2"
  case "${LAST_OUT}" in
    *"${needle}"*) fail "${what}: output unexpectedly contains '${needle}'" ;;
    *) pass "${what}" ;;
  esac
}

if [[ "${MODE}" == "bootstrap" ]]; then
  # Fixture run with bind-mounted fake compiler headers/runtime libs and stub tools, used to
  # exercise the bootstrap downloader's fail-closed SHA-256 verification on a corrupted archive.
  mkdir -p "${WORK}/bin-stub"
  write_stub "${WORK}/bin-stub/clang" '#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "clang version 18.0.0"; exit 0; fi
exit 0'
  write_stub "${WORK}/bin-stub/ld.lld" '#!/bin/sh
echo "LLD 18.0.0"
exit 0'
  write_stub "${WORK}/bin-stub/python3" '#!/bin/sh
case "${1:-}" in
  --version) echo "Python 3.11.0" ;;
  -c) exit 0 ;;
  *) exit 1 ;;
esac'
  write_stub "${WORK}/bin-stub/git" '#!/bin/sh
exit 0'
  printf 'not the pinned Blood archive\n' > "${WORK}/corrupt-blood.tar.gz"
  EXTRA_ENV=("ZERODECK_BLOOD_TARBALL=${WORK}/corrupt-blood.tar.gz")
  run_dev bootstrap-fixture "${WORK}/bin-stub" \
    bootstrap --native --build-only --yes --no-frontend --no-demo-plugin \
    --home "${WORK}/home-bootstrap-fixture/dev-home" --port 19337
  expect_nonzero "corrupted Blood tarball fails closed"
  expect_contains "SHA-256 verification failed" "corrupted Blood tarball reports the digest mismatch"
  expect_contains "refusing to install unverified Blood" "corrupted Blood tarball refuses installation"
  expect_absent "bootstrap: installed Blood" "corrupted Blood tarball is not installed"
  if [[ -e "${WORK}/home-bootstrap-fixture/.local/share/zerodeck/bin/blood" ]]; then
    fail "corrupted Blood tarball still populated the user-space install"
  fi
  pass "corrupted Blood tarball left the user-space install empty"
  printf 'clean-host-smoke: corrupted tarball failed closed\n'
  exit 0
fi

if [[ "${MODE}" != "smoke" ]]; then
  fail "unknown clean-host-smoke mode: ${MODE}"
fi

# 1. Documented help works without any runtime or side effects.
run_dev help "" --help
expect_rc 0 "./scripts/dev --help exits 0"
expect_contains "Usage" "./scripts/dev --help prints usage"
expect_contains "bootstrap" "./scripts/dev --help lists bootstrap"

run_dev help-sh "" --help
expect_rc 0 "./scripts/dev.sh --help exits 0"

# 2. Missing runtime diagnostics (auto, --native, --docker) are specific and actionable.
run_dev auto "" --home "${WORK}/home-auto/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "auto mode fails without Blood or Docker"
expect_ci_contains 'blood' "auto mode names Blood"
expect_ci_contains 'docker' "auto mode names Docker"
expect_contains "next:" "auto mode prints a next step"
expect_absent "cannot create dev home" "preflight runs before dev-home creation"
expect_absent "Permission denied" "no raw permission error before the runtime check"

run_dev native "" --native --home "${WORK}/home-native/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "--native fails without host Blood"
expect_ci_contains 'blood( |/)0\.0\.25|blood .*0\.0\.25' "--native error names Blood 0.0.25"
expect_ci_contains 'not found' "--native error explains Blood is absent"
expect_contains "next:" "--native error prints a next step"

run_dev docker-missing "" --docker --home "${WORK}/home-docker/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "--docker fails without a docker CLI"
expect_ci_contains 'docker' "--docker error names Docker"
expect_ci_contains 'cli|not found|missing|unavailable|requires docker|command' "--docker error distinguishes a missing CLI"
expect_contains "next:" "--docker missing CLI prints a next step"

# 3. Host Blood wrong version is distinguished from no Blood.
run_dev wrong-blood "${WORK}/bin-blood-old" --native --home "${WORK}/home-wrong/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "wrong host Blood version fails"
expect_ci_contains '0\.0\.24|version' "wrong Blood diagnostic names the version"
expect_ci_contains '0\.0\.25' "wrong Blood diagnostic names the pinned version"
expect_contains "next:" "wrong Blood diagnostic prints a next step"

# 4. Docker CLI present but runtime states are distinguished.
run_dev docker-down "${WORK}/bin-docker-down" --docker --home "${WORK}/home-down/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "docker daemon down fails"
expect_ci_contains 'daemon' "docker daemon down names the daemon"
expect_ci_contains 'not running|not reachable|unreachable|stopped|cannot connect|connect' "docker daemon down explains the socket state"
expect_contains "next:" "docker daemon down prints a next step"

run_dev docker-denied "${WORK}/bin-docker-denied" --docker --home "${WORK}/home-denied/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "docker permission denied fails"
expect_ci_contains 'permission denied' "docker permission denied names permission denied"
expect_contains "next:" "docker permission denied prints a next step"

# 5. doctor reports grouped [fail] lines with fixes and a non-zero exit on a bare host.
run_dev doctor "" doctor --home "${WORK}/home-doctor/dev-home"
expect_nonzero "doctor exits non-zero on a bare host"
expect_contains "[fail]" "doctor reports failing checks with [fail]"
expect_contains "fix:" "doctor prints fix commands for failures"
expect_ci_contains 'doctor: [0-9]+ ok' "doctor prints the summary line"
expect_ci_contains 'warn' "doctor summary lists warn count"
expect_ci_contains 'fail' "doctor summary lists fail count"

# 6. The repo checkout was never modified (the CI mount is read-only anyway).
for side_effect in ".dev-home" "dev-home" "frontend-src"; do
  if [[ -e "${REPO}/${side_effect}" ]]; then
    fail "diagnostics created unexpected path in the checkout: ${side_effect}"
  fi
done
pass "diagnostics left the checkout untouched"

printf 'clean-host-smoke: all checks passed\n'
