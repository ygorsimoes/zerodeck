#!/usr/bin/env bash
# Fast argument and safety checks for scripts/dev.sh (no build required).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
DEV="${ROOT}/scripts/dev.sh"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/zd-dev-options.XXXXXX")"
PIDS=()

cleanup() {
  local pid
  for pid in "${PIDS[@]:-}"; do
    if [[ -n "${pid}" ]]; then kill -KILL "${pid}" 2>/dev/null || true; fi
  done
  rm -rf "${WORK}"
}
trap cleanup EXIT

fail() {
  printf 'dev-options: FAIL: %s\n' "$1" >&2
  exit 1
}

run_expect() {
  local want_rc="$1" needle="$2"
  shift 2
  local out rc
  set +e
  out="$("$@" 2>&1)"
  rc=$?
  set -e
  if [[ "${rc}" -ne "${want_rc}" ]]; then
    fail "expected exit ${want_rc}, got ${rc}: $* :: ${out}"
  fi
  if [[ -n "${needle}" && "${out}" != *"${needle}"* ]]; then
    fail "expected output to mention '${needle}': $* :: ${out}"
  fi
}

help_out="$("${DEV}" --help)"
[[ "${help_out}" == *"Global options"* && "${help_out}" == *"--native"* && "${help_out}" == *"--no-color"* ]] || fail "--help is missing options reference"

# Global flags are accepted before the subcommand.
empty_home="${WORK}/empty-home"
mkdir -p "${empty_home}"
run_expect 0 "dev: removed" "${DEV}" --home "${empty_home}" --root "${ROOT}" clean --yes

# --native before doctor must parse (doctor may exit 1 when no runtime is available).
set +e
doctor_out="$("${DEV}" --native --home "${WORK}/doctor-home" --root "${ROOT}" doctor 2>&1)"
doctor_rc=$?
set -e
[[ "${doctor_rc}" -eq 0 || "${doctor_rc}" -eq 1 ]] || fail "--native doctor exited ${doctor_rc}: ${doctor_out}"
[[ "${doctor_out}" != *"unknown option"* ]] || fail "--native doctor was rejected by argument parsing: ${doctor_out}"

# Flags that do not apply to the selected subcommand fail with exit 2.
run_expect 2 "--no-frontend is only valid for run or setup" "${DEV}" doctor --no-frontend
run_expect 2 "--no-demo-plugin is only valid for run or setup" "${DEV}" clean --no-demo-plugin --yes
run_expect 2 "--no-cef-check is only valid for run or setup" "${DEV}" logs --no-cef-check
run_expect 2 "--force-rebuild/--rebuild is only valid for run or setup" "${DEV}" doctor --force-rebuild
run_expect 2 "--port is only valid for run, setup or doctor" "${DEV}" logs --port 1338
run_expect 2 "--port is only valid for run, setup or doctor" "${DEV}" --port 1338 check
run_expect 2 "--build-only is only valid for run" "${DEV}" check --build-only
run_expect 2 "--yes is only valid for clean" "${DEV}" doctor --yes
run_expect 2 "-f/--follow is only valid for logs" "${DEV}" doctor -f
run_expect 2 "--docker/--native is only valid for run, setup, check or doctor" "${DEV}" logs --native --home "${WORK}/logs-home"
run_expect 2 "unknown subcommand: nope" "${DEV}" nope
run_expect 2 "unexpected argument" "${DEV}" --native doctor extra
run_expect 2 "the argument '--docker' cannot be used with '--native'" "${DEV}" --docker --native doctor
run_expect 2 "the argument '--docker' cannot be used with '--native'" "${DEV}" doctor --native --docker

# An empty HOME without the required XDG data directory fails early with an actionable error.
run_expect 1 "HOME is unset and XDG_DATA_HOME is empty" \
  env -u HOME -u XDG_DATA_HOME -u XDG_STATE_HOME -u XDG_CACHE_HOME \
  "${DEV}" --home "${WORK}/empty-home-env" doctor

# clean refuses unsafe dev-home paths before touching or deleting anything.
unsafe_paths=("/" "/tmp" "/home" "/root" "${ROOT}" "$(dirname "${ROOT}")")
if [[ -n "${HOME:-}" ]]; then unsafe_paths+=("${HOME}"); fi
for path in "${unsafe_paths[@]}"; do
  run_expect 1 "refusing to remove unsafe dev home path" "${DEV}" clean --yes --home "${path}"
done
[[ -d /tmp && -d "${ROOT}" ]] || fail "clean removed an unsafe path"

# A foreign process whose command line mentions zerodeckd must survive clean.
foreign_home="${WORK}/foreign-home"
mkdir -p "${foreign_home}/bin"
bash -c 'sleep 60' zerodeckd &
foreign_pid=$!
PIDS+=("${foreign_pid}")
sleep 0.1
printf '%s\n' "${foreign_pid}" > "${foreign_home}/daemon.pid"
run_expect 0 "not the dev daemon" "${DEV}" clean --yes --home "${foreign_home}"
if ! kill -0 "${foreign_pid}" 2>/dev/null; then
  fail "foreign process mentioning zerodeckd was killed by clean"
fi

# The real dev daemon executable recorded in daemon.pid is stopped and the home removed.
real_home="${WORK}/real-home"
mkdir -p "${real_home}/bin"
cat > "${WORK}/idle.c" <<'CSRC'
#include <unistd.h>
int main(void) {
    for (;;) pause();
    return 0;
}
CSRC
compiler=""
for candidate in "${CC:-}" cc clang gcc; do
  if [[ -n "${candidate}" ]] && command -v "${candidate}" >/dev/null 2>&1; then
    compiler="${candidate}"
    break
  fi
done
if [[ -n "${compiler}" ]]; then
  "${compiler}" -o "${real_home}/bin/zerodeckd" "${WORK}/idle.c"
else
  install -m 755 "$(command -v sleep)" "${real_home}/bin/zerodeckd"
fi
"${real_home}/bin/zerodeckd" &
real_pid=$!
PIDS+=("${real_pid}")
sleep 0.1
if ! kill -0 "${real_pid}" 2>/dev/null; then
  fail "test daemon executable did not stay running"
fi
printf '%s\n' "${real_pid}" > "${real_home}/daemon.pid"
run_expect 0 "stopping zerodeckd" "${DEV}" clean --yes --home "${real_home}"
if kill -0 "${real_pid}" 2>/dev/null; then
  fail "dev daemon recorded in daemon.pid was not stopped"
fi
[[ ! -e "${real_home}" ]] || fail "dev home was not removed"

printf 'dev-options: PASS\n'
