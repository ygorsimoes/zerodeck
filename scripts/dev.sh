#!/usr/bin/env bash
# ZeroDeck unified contributor entrypoint.
#
# From a fresh clone: `./scripts/dev` resolves a runtime (host Blood, Docker or a verified
# user-space Blood install via `bootstrap`), builds the daemon, CLI, controller and frontend,
# prepares a dev home and runs zerodeckd on 127.0.0.1:1337.
set -euo pipefail

TEMP_DIRS=()
cleanup_temp_dirs() {
  local dir
  if declare -F spinner_stop >/dev/null 2>&1; then
    spinner_stop
  fi
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for dir in "${TEMP_DIRS[@]}"; do
      if [[ -n "${dir}" && -d "${dir}" ]]; then
        rm -rf "${dir}" 2>/dev/null || true
      fi
    done
    TEMP_DIRS=()
  fi
}
track_temp_dir() {
  local dir="$1" existing
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for existing in "${TEMP_DIRS[@]}"; do
      [[ "${existing}" == "${dir}" ]] && return 0
    done
  fi
  TEMP_DIRS+=("${dir}")
}
untrack_temp_dir() {
  local target="$1" dir next=()
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for dir in "${TEMP_DIRS[@]}"; do
      [[ "${dir}" == "${target}" ]] || next+=("${dir}")
    done
  fi
  if [[ ${#next[@]} -gt 0 ]]; then
    TEMP_DIRS=("${next[@]}")
  else
    TEMP_DIRS=()
  fi
}
trap cleanup_temp_dirs EXIT
trap 'cleanup_temp_dirs; exit 130' INT
trap 'cleanup_temp_dirs; exit 143' TERM
trap 'cleanup_temp_dirs; exit 129' HUP

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
HOME_DIR=""
HOME_SET=0
PORT="${SERVER_PORT:-1337}"
SUBCMD="run"
MODE="${ZERODECK_DEV_RUNTIME:-auto}"
FRONTEND_IMAGE="${ZERODECK_FRONTEND_IMAGE:-zerodeck-frontend-build:local}"
PNPM_VERSION=""
NODE_VERSION=""
NODE_SHA256_AMD64=""
NODE_SHA256_ARM64=""
PNPM_SHA256=""
BUILD_FRONTEND=1
DEMO_PLUGIN=1
CEF_CHECK=1
BUILD_ONLY=0
FORCE_REBUILD=0
CHECK_ONLY=0
FOLLOW=0
YES=0
RUNTIME=""
RUNTIME_RESOLVED=0
RUNTIME_REASON=""
RUNTIME_NEXT=""
RUNTIME_WARNING=""
DOCKER_STATE=""
DOCKER_DETAIL=""
DOCKER_PROBED=0
BLOOD_PATH_STATE=""
BLOOD_PATH_BIN=""
BLOOD_PATH_VERSION=""
USER_BLOOD_BIN=""
USER_BLOOD_STORE=""
DATA_ROOT=""
CACHE_HOST=""
CACHE_PARENT=""
LOCK_PATH=""
LOCK_FD=""
CHECK_DETAIL=""
CHECK_PATH=""
PYTHON_BIN=""
FRONTEND_DIR=""
FRONTEND_EXPECTED=0
HTTP_TOOL=""
DAEMON_PID=""
LOG_FILE=""
SUBCMD_SET=0
PORT_SET=0
MODE_SET=0
DOCKER_SET=0
NATIVE_SET=0
BOOTSTRAP_NEEDS_INSTALL=0
DOCTOR_OK=0
DOCTOR_WARN=0
DOCTOR_FAIL=0
TOOLCHAIN_MISSING=""
DOC_HOME_DIR=""

# Locate this script via BASH_SOURCE so the CLI works from any working directory.
# Shell sources live in scripts/lib/.
# shellcheck source=lib/dev-terminal.sh
. "${SCRIPT_DIR}/lib/dev-terminal.sh"
# shellcheck source=lib/dev-runtime.sh
. "${SCRIPT_DIR}/lib/dev-runtime.sh"
# shellcheck source=lib/dev-bootstrap.sh
. "${SCRIPT_DIR}/lib/dev-bootstrap.sh"
# shellcheck source=lib/dev-build.sh
. "${SCRIPT_DIR}/lib/dev-build.sh"
# shellcheck source=lib/dev-doctor.sh
. "${SCRIPT_DIR}/lib/dev-doctor.sh"

usage() {
  cat <<'EOF'
Usage:
  ./scripts/dev [GLOBAL OPTIONS] [run|setup|bootstrap|doctor|logs|clean|check] [OPTIONS]
  ./scripts/dev [run] [options]      build, prepare and run ZeroDeck locally
  ./scripts/dev setup [options]      prepare toolchain, cache, binaries, frontend and dev home
  ./scripts/dev bootstrap [options]  resolve or install a runtime without root, then build and run
  ./scripts/dev doctor [options]     show a grouped environment diagnostics report
  ./scripts/dev logs [-f]            show (or follow) the dev daemon log
  ./scripts/dev clean [--yes]        stop the dev daemon and remove the dev home
  ./scripts/dev check                run blood check and available policy gates
  ./scripts/dev --help               show this help

Entry point:
  ./scripts/dev is the canonical command. ./scripts/dev.sh is an equivalent alias; both
  accept the same arguments.

Global options (accepted before or after the subcommand, by every subcommand):
  --root DIR          Repository root containing workspace.blood (default: script parent)
  --home DIR          Dev home directory (default: <repo>/.dev-home when writable,
                      otherwise ${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/workspaces/<id>/dev-home)
  --no-color          Disable developer terminal styling (also: NO_COLOR=1)
  --color             Force developer terminal styling even when stdout is not a terminal
  -h, --help          Show this help

Run/setup/bootstrap options:
  --port N            Loopback port for zerodeckd (default: 1337 or $SERVER_PORT)
  --no-frontend       Skip building frontend/dist (run, setup, bootstrap)
  --no-demo-plugin    Do not install the ci-echo fixture into <home>/plugins
  --no-cef-check      Skip the Steam/CEF preflight line before launch
  --force-rebuild     Rebuild binaries and frontend even when up to date
  --rebuild           Alias for --force-rebuild
  --docker            Use the pinned Blood Docker image even if host Blood exists
  --native            Use host Blood matching tools/blood/toolchain.env and never invoke Docker

Run/bootstrap options:
  --build-only        Prepare everything and exit without launching zerodeckd
  --yes, -y           Non-interactive (bootstrap downloads, clean removal)

Run options:
  --check             Run `check` instead of launching

Doctor options:
  --port N            Port to probe (default: 1337 or $SERVER_PORT)
  --docker/--native   Evaluate only the selected runtime mode

Logs options:
  -f, --follow        Follow the daemon log

Clean options:
  -y, --yes           Do not prompt before removing the dev home

Bootstrap downloads the pinned Blood tarball only after checking the compiler prerequisites
(Clang >= 16, lld, libssl-dev and libsodium-dev headers); it verifies the SHA-256 from
tools/blood/toolchain.env fail-closed and installs under
${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck (bin/, std-store/). With --native, a missing
frontend toolchain installs the pinned Node.js tarball and the pinned pnpm tarball from
tools/node-toolchain.env (both SHA-256 verified fail-closed) into the same user-space tree.
Docker frontend builds use the lightweight `frontend-build` image (~456 MB) with a
persistent pnpm store under ${XDG_CACHE_HOME:-$HOME/.cache}/pnpm.

Options are validated against the selected subcommand; incompatible flags exit 2.
EOF
}

die() {
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "dev: error: $1" "" "  " "${TERM_WIDTH}" >&2
    if [[ $# -ge 2 && -n "$2" ]]; then
      dev_print_wrapped "  next: $2" "  " "  " "${TERM_WIDTH}" >&2
    fi
    if [[ "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]]; then
      dev_print_wrapped "  hint: run ./scripts/dev doctor for a full diagnostics report" "  " "  " "${TERM_WIDTH}" >&2
    fi
  else
    printf 'dev: error: %s\n' "$1" >&2
    if [[ $# -ge 2 && -n "$2" ]]; then
      printf '  next: %s\n' "$2" >&2
    fi
    if [[ "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]]; then
      printf '  hint: run ./scripts/dev doctor for a full diagnostics report\n' >&2
    fi
  fi
  exit 1
}

bootstrap_die() {
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "bootstrap: error: $1" "" "  " "${TERM_WIDTH}" >&2
    if [[ $# -ge 2 && -n "$2" ]]; then
      dev_print_wrapped "  next: $2" "  " "  " "${TERM_WIDTH}" >&2
    fi
  else
    printf 'bootstrap: error: %s\n' "$1" >&2
    if [[ $# -ge 2 && -n "$2" ]]; then
      printf '  next: %s\n' "$2" >&2
    fi
  fi
  exit 1
}

die_usage() {
  printf 'dev: error: %s\n\n' "$1" >&2
  usage >&2
  exit 2
}

need_value() {
  [[ $# -ge 2 && -n "$2" ]] || die_usage "$1 requires a value"
}

canonical_path() {
  if command -v realpath >/dev/null 2>&1; then
    realpath -m -- "$1"
  elif command -v readlink >/dev/null 2>&1; then
    readlink -m -- "$1"
  else
    printf '%s\n' "$1"
  fi
}

workspace_state_id() {
  local path="$1" id=""
  if command -v python3 >/dev/null 2>&1; then
    id="$(python3 -c 'import hashlib, sys; print(hashlib.sha256(sys.argv[1].encode("utf-8")).hexdigest()[:12])' "${path}" 2>/dev/null || true)"
  fi
  if [[ -z "${id}" ]] && command -v cksum >/dev/null 2>&1; then
    id="$(printf '%s' "${path}" | cksum 2>/dev/null | awk '{print $1}' || true)"
  fi
  if [[ -z "${id}" ]]; then
    id="$(printf '%s' "${path}" | sed 's/[^A-Za-z0-9]/_/g' || true)"
    id="${id:0:16}"
  fi
  printf '%s' "${id:-unknown}"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    run|setup|bootstrap|doctor|logs|clean|check)
      if [[ "${SUBCMD_SET}" -eq 1 ]]; then die_usage "unexpected argument: $1"; fi
      SUBCMD="$1"
      SUBCMD_SET=1
      shift
      ;;
    --home) need_value "$@"; HOME_DIR="$2"; HOME_SET=1; shift 2 ;;
    --root) need_value "$@"; ROOT="$2"; shift 2 ;;
    --port) need_value "$@"; PORT="$2"; PORT_SET=1; shift 2 ;;
    --no-frontend) BUILD_FRONTEND=0; shift ;;
    --no-demo-plugin) DEMO_PLUGIN=0; shift ;;
    --no-cef-check) CEF_CHECK=0; shift ;;
    --build-only) BUILD_ONLY=1; shift ;;
    --force-rebuild|--rebuild) FORCE_REBUILD=1; shift ;;
    --check) CHECK_ONLY=1; shift ;;
    --docker) MODE="docker"; MODE_SET=1; DOCKER_SET=1; shift ;;
    --native) MODE="native"; MODE_SET=1; NATIVE_SET=1; shift ;;
    --no-color) NO_COLOR=1; export NO_COLOR; COLOR_FLAG="never"; shift ;;
    --color) COLOR_FLAG="force"; shift ;;
    -f|--follow) FOLLOW=1; shift ;;
    -y|--yes) YES=1; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; [[ $# -eq 0 ]] || die_usage "unexpected argument: $1" ;;
    -*) die_usage "unknown option: $1" ;;
    *) if [[ "${SUBCMD_SET}" -eq 1 ]]; then die_usage "unexpected argument: $1"; else die_usage "unknown subcommand: $1"; fi ;;
  esac
done
dev_terminal_init

if [[ "${DOCKER_SET}" -eq 1 && "${NATIVE_SET}" -eq 1 ]]; then
  die_usage "the argument '--docker' cannot be used with '--native'"
fi
[[ "${PORT}" =~ ^[1-9][0-9]*$ ]] && (( PORT >= 1 && PORT <= 65535 )) \
  || die_usage "invalid port: ${PORT} (expected 1-65535)"
[[ "${PORT_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" || "${SUBCMD}" == "doctor" ]] \
  || die_usage "--port is only valid for run, setup or doctor (and bootstrap)"
[[ "${BUILD_FRONTEND}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--no-frontend is only valid for run or setup (and bootstrap)"
[[ "${DEMO_PLUGIN}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--no-demo-plugin is only valid for run or setup (and bootstrap)"
[[ "${CEF_CHECK}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--no-cef-check is only valid for run or setup (and bootstrap)"
[[ "${FORCE_REBUILD}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--force-rebuild/--rebuild is only valid for run or setup (and bootstrap)"
[[ "${BUILD_ONLY}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--build-only is only valid for run (and bootstrap)"
[[ "${CHECK_ONLY}" -eq 0 || "${SUBCMD}" == "run" ]] || die_usage "--check is only valid for run"
[[ "${FOLLOW}" -eq 0 || "${SUBCMD}" == "logs" ]] || die_usage "-f/--follow is only valid for logs"
[[ "${YES}" -eq 0 || "${SUBCMD}" == "clean" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--yes is only valid for clean (and bootstrap)"
[[ "${MODE_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "check" || "${SUBCMD}" == "doctor" || "${SUBCMD}" == "bootstrap" ]] \
  || die_usage "--docker/--native is only valid for run, setup, check or doctor (and bootstrap)"

[[ -f "${ROOT}/workspace.blood" ]] || die "no workspace.blood under ${ROOT}" "pass --root DIR pointing at the ZeroDeck checkout"
ROOT="$(cd "${ROOT}" && pwd)"

PNPM_VERSION="$(sed -n 's/.*"packageManager"[[:space:]]*:[[:space:]]*"pnpm@\([^"]*\)".*/\1/p' "${ROOT}/package.json" 2>/dev/null | head -n 1)"
[[ -n "${PNPM_VERSION}" ]] || die "cannot resolve the pnpm version from ${ROOT}/package.json" "keep packageManager set to pnpm@<version> in package.json"

TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"
[[ -f "${TOOLCHAIN_ENV}" ]] || die "missing Blood toolchain pin at ${TOOLCHAIN_ENV}" "restore tools/blood/toolchain.env"
BLOOD_VERSION="$(sed -n 's/^BLOOD_VERSION=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
BLOOD_SHA256_AMD64="$(sed -n 's/^BLOOD_SHA256_AMD64=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
BLOOD_SHA256_ARM64="$(sed -n 's/^BLOOD_SHA256_ARM64=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
[[ -n "${BLOOD_VERSION}" ]] || die "BLOOD_VERSION is missing from ${TOOLCHAIN_ENV}" "set BLOOD_VERSION in tools/blood/toolchain.env"
BLOOD_IMAGE="${ZERODECK_BLOOD_IMAGE:-zerodeck-blood-dev:${BLOOD_VERSION}}"

NODE_TOOLCHAIN_ENV="${ROOT}/tools/node-toolchain.env"
if [[ -f "${NODE_TOOLCHAIN_ENV}" ]]; then
  NODE_VERSION="$(sed -n 's/^NODE_VERSION=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  NODE_SHA256_AMD64="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  NODE_SHA256_ARM64="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  PNPM_SHA256="$(sed -n 's/^PNPM_SHA256=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
fi

REPO_WRITABLE=0
if [[ -w "${ROOT}" ]]; then REPO_WRITABLE=1; fi
ROOT_CANONICAL="$(canonical_path "${ROOT}")"
if [[ "${HOME_SET}" -eq 0 ]]; then
  if [[ "${REPO_WRITABLE}" -eq 1 ]]; then
    HOME_DIR="${ROOT}/.dev-home"
  else
    if [[ -z "${XDG_STATE_HOME:-}" && -z "${HOME:-}" ]]; then
      die "cannot resolve the default dev home: HOME is unset and XDG_STATE_HOME is empty" "set HOME or XDG_STATE_HOME, or pass --home DIR"
    fi
    WORKSPACE_ID="$(workspace_state_id "${ROOT_CANONICAL}")"
    HOME_DIR="${XDG_STATE_HOME:-${HOME:-}/.local/state}/zerodeck/workspaces/${WORKSPACE_ID}/dev-home"
  fi
fi
case "${HOME_DIR}" in
  /*) ;;
  *) HOME_DIR="${PWD}/${HOME_DIR}" ;;
esac
HOME_DIR="$(canonical_path "${HOME_DIR}")"

if [[ -z "${XDG_DATA_HOME:-}" && -z "${HOME:-}" ]]; then
  die "cannot resolve the user-space data directory: HOME is unset and XDG_DATA_HOME is empty" "set HOME or XDG_DATA_HOME, or pass --home DIR"
fi
XDG_DATA_HOME_EFF="${XDG_DATA_HOME:-${HOME:-}/.local/share}"
DATA_ROOT="$(canonical_path "${XDG_DATA_HOME_EFF}/zerodeck")"
USER_BLOOD_BIN="${DATA_ROOT}/bin/blood"
USER_BLOOD_STORE="${DATA_ROOT}/std-store"
USER_NODE_DIR="${DATA_ROOT}/node/node-v${NODE_VERSION}"
USER_PNPM_PREFIX="${DATA_ROOT}/pnpm"

DOT=$'\xc2\xb7'

run_check() {
  step "Check"
  if [[ "${RUNTIME_RESOLVED}" -eq 0 ]]; then
    if ! choose_runtime; then
      die "${RUNTIME_REASON}" "${RUNTIME_NEXT}"
    fi
    RUNTIME_RESOLVED=1
  fi
  if [[ -n "${RUNTIME_WARNING}" ]]; then
    printf 'dev: warning: %s\n' "${RUNTIME_WARNING}" >&2
  fi
  preflight_python
  preflight_runtime_libs
  preflight_cache
  preflight_git
  preflight_home
  mkdir -p "${HOME_DIR}/bin" || die "cannot create ${HOME_DIR}/bin" "pass --home DIR pointing to a writable directory"
  init_cache
  ensure_blood_image
  printf 'dev: running blood check (%s)...\n' "${RUNTIME}"
  require_cache_writable
  run_blood pkg fetch || die "blood pkg fetch failed" "check network access or seed the Blood cache"
  run_blood check || die "blood check failed" "fix the reported diagnostics and rerun"
  local bin_prefix="${HOME_DIR}/bin"
  if [[ "${RUNTIME}" == "docker" ]]; then bin_prefix="/dev-home/bin"; fi
  run_blood build policy.main -o "${bin_prefix}/zerodeck-policy" || die "policy build failed" "inspect the output above"
  run_blood build release.main -o "${bin_prefix}/zerodeck-release" || die "release build failed" "inspect the output above"
  printf 'dev: running zerodeck-policy graph...\n'
  run_tool "${bin_prefix}/zerodeck-policy" graph || die "zerodeck-policy graph failed" "inspect the output above"
  printf 'dev: running zerodeck-policy license...\n'
  run_tool "${bin_prefix}/zerodeck-policy" license || die "zerodeck-policy license failed" "inspect the output above"
  printf 'dev: running zerodeck-release versions check...\n'
  run_tool "${bin_prefix}/zerodeck-release" versions check || die "zerodeck-release versions check failed" "inspect the output above"
  release_lock
  printf 'dev: check passed (%s).\n' "${RUNTIME}"
}

bootstrap() {
  local version os arch username
  version="$(cat "${ROOT}/VERSION" 2>/dev/null || printf 'unknown')"
  os="$(uname -s | tr '[:upper:]' '[:lower:]')"
  arch="$(uname -m)"
  username="$(id -un)"
  resolve_cache_paths || true
  heading "ZeroDeck bootstrap ${version} - ${os}/${arch} - user ${username} (uid $(id -u))"
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "$(dim "${ROOT}")" "Workspace: " "           " "${TERM_WIDTH}"
    dev_print_wrapped "$(dim "${DATA_ROOT}")" "Data:      " "           " "${TERM_WIDTH}"
    dev_print_wrapped "$(dim "${CACHE_HOST:-unknown}")" "Cache:     " "           " "${TERM_WIDTH}"
    dev_print_wrapped "$(dim "${HOME_DIR}")/logs" "Logs:      " "           " "${TERM_WIDTH}"
  else
    printf 'Workspace: %s\n' "$(dim "${ROOT}")"
    printf 'Data:      %s\n' "$(dim "${DATA_ROOT}")"
    printf 'Cache:     %s\n' "$(dim "${CACHE_HOST:-unknown}")"
    printf 'Logs:      %s/logs\n' "$(dim "${HOME_DIR}")"
  fi
  step "Runtime"
  bootstrap_resolve_runtime
  step "Preflight"
  preflight_all
  if [[ "${BOOTSTRAP_NEEDS_INSTALL}" -eq 1 ]]; then
    bootstrap_install_user_blood
  fi
  prepare_after_preflight
  if [[ "${BUILD_ONLY}" -eq 1 ]]; then
    printf 'bootstrap: prepared dev home at %s (build-only)\n' "${HOME_DIR}"
    exit 0
  fi
  launch_daemon
}

# ---------------------------------------------------------------------------
# Launch and readiness
# ---------------------------------------------------------------------------

pick_http_tool() {
  if command -v curl >/dev/null 2>&1; then
    HTTP_TOOL="curl"
  elif command -v wget >/dev/null 2>&1; then
    HTTP_TOOL="wget"
  elif [[ -n "${PYTHON_BIN}" ]] && command -v "${PYTHON_BIN}" >/dev/null 2>&1; then
    HTTP_TOOL="python3"
  elif command -v python3 >/dev/null 2>&1; then
    PYTHON_BIN="$(command -v python3)"
    HTTP_TOOL="python3"
  else
    die "no HTTP probe available (need curl, wget or python3)" "install curl/wget or put python3 on PATH and rerun"
  fi
}

fetch_body() {
  local url="$1" header="${2:-}"
  if [[ "${HTTP_TOOL}" == "curl" ]]; then
    if [[ -n "${header}" ]]; then
      curl -fsS --max-time 2 -H "${header}" "${url}" 2>/dev/null
    else
      curl -fsS --max-time 2 "${url}" 2>/dev/null
    fi
  elif [[ "${HTTP_TOOL}" == "wget" ]]; then
    if [[ -n "${header}" ]]; then
      wget -q -T 2 -O - --header="${header}" "${url}" 2>/dev/null
    else
      wget -q -T 2 -O - "${url}" 2>/dev/null
    fi
  else
    "${PYTHON_BIN}" - "${url}" "${header}" <<'PY' 2>/dev/null
import sys
import urllib.request
url = sys.argv[1]
header = sys.argv[2] if len(sys.argv) > 2 else ""
req = urllib.request.Request(url)
if header:
    name, _, value = header.partition(":")
    req.add_header(name.strip(), value.strip())
with urllib.request.urlopen(req, timeout=2) as response:
    sys.stdout.buffer.write(response.read())
PY
  fi
}

http_status() {
  local url="$1" code=""
  if [[ "${HTTP_TOOL}" == "curl" ]]; then
    code="$(curl -sS --max-time 2 -o /dev/null -w '%{http_code}' "${url}" 2>/dev/null || true)"
  elif [[ "${HTTP_TOOL}" == "wget" ]]; then
    code="$(wget -q -T 2 -S -O /dev/null "${url}" 2>&1 | awk 'toupper($1) ~ /^HTTP\// {c=$2} END {print c}' || true)"
  else
    code="$("${PYTHON_BIN}" - "${url}" <<'PY' 2>/dev/null
import sys
import urllib.error
import urllib.request
url = sys.argv[1]
try:
    with urllib.request.urlopen(url, timeout=2) as response:
        print(response.status)
except urllib.error.HTTPError as err:
    print(err.code)
except Exception:
    print("")
PY
)"
  fi
  printf '%s' "${code}"
}

cef_preflight() {
  local controller="${HOME_DIR}/bin/zerodeckctl" msg="" line=""
  if [[ -x "${controller}" ]]; then
    msg="$("${controller}" steam-preflight 2>&1 || true)"
    msg="${msg//$'\r'/}"
    msg="${msg//$'\n'/ }"
    line="dev: CEF/Steam preflight: ${msg:-unavailable}"
  else
    line="dev: CEF/Steam preflight: skipped (zerodeckctl not built)"
  fi
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "${line}" "" "  " "${TERM_WIDTH}"
  else
    printf '%s\n' "${line}"
  fi
  if ! tcp_open 127.0.0.1 8080; then
    line="dev: note: Steam remote debugging is not reachable on 127.0.0.1:8080; enable ~/.steam/steam/.cef-enable-remote-debugging (or run zerodeckctl steam-preflight --enable-marker) and restart Steam for QAM."
    if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
      dev_print_wrapped "${line}" "" "  " "${TERM_WIDTH}"
    else
      printf '%s\n' "${line}"
    fi
  fi
}

print_last_log() {
  if [[ -n "${LOG_FILE}" && -f "${LOG_FILE}" ]]; then
    printf '\n--- last lines of %s ---\n' "${LOG_FILE}" >&2
    tail -n 30 "${LOG_FILE}" >&2
  fi
}

stop_daemon() {
  if [[ -n "${DAEMON_PID}" ]] && kill -0 "${DAEMON_PID}" 2>/dev/null; then
    kill -TERM "${DAEMON_PID}" 2>/dev/null || true
    local i
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
      kill -0 "${DAEMON_PID}" 2>/dev/null || break
      sleep 0.2
    done
    wait "${DAEMON_PID}" 2>/dev/null || true
  fi
  DAEMON_PID=""
  rm -f "${HOME_DIR}/daemon.pid" 2>/dev/null || true
}

on_signal() {
  stop_daemon
  cleanup_temp_dirs
  printf '\ndev: stopped.\n' >&2
  exit 0
}

readiness_ok() {
  local token="$1" body
  body="$(fetch_body "http://127.0.0.1:${PORT}/readyz" "X-Decky-Auth: ${token}")" || return 1
  [[ "${body}" == *'"python_host_ready":true'* ]] || return 1
  if [[ "${FRONTEND_EXPECTED}" -eq 1 ]]; then
    [[ "${body}" == *'"frontend_ready":true'* ]] || return 1
    [[ "$(http_status "http://127.0.0.1:${PORT}/frontend/index.js")" == "200" ]] || return 1
  fi
  return 0
}

daemon_health_ok() {
  local bin="${HOME_DIR}/bin/zerodeckd"
  if [[ -x "${bin}" ]]; then
    if SERVER_HOST=127.0.0.1 SERVER_PORT="${PORT}" "${bin}" --healthcheck >/dev/null 2>&1; then
      return 0
    fi
  fi
  [[ "$(http_status "http://127.0.0.1:${PORT}/healthz")" == "200" ]]
}

print_ready_line() {
  local label="$1" value="$2" prefix
  prefix="$(printf '  %-13s' "${label}:")"
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "${value}" "${prefix}" "               " "${TERM_WIDTH}"
  else
    printf '%s%s\n' "${prefix}" "${value}"
  fi
}

launch_daemon() {
  if tcp_open 127.0.0.1 "${PORT}"; then
    if [[ "${PORT}" == "1337" ]]; then
      die "port 1337 on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)" "stop that process or pass --port 1338"
    fi
    die "port ${PORT} on 127.0.0.1 is already in use" "stop that process or pass --port <N>"
  fi
  pick_http_tool
  if [[ "${CEF_CHECK}" -eq 1 ]]; then cef_preflight; fi
  LOG_FILE="${HOME_DIR}/logs/daemon.log"
  : > "${LOG_FILE}" || die "cannot write daemon log ${LOG_FILE}" "check permissions on ${HOME_DIR}/logs"
  (
    cd "${ROOT}"
    # shellcheck source=/dev/null
    . "${HOME_DIR}/dev.env"
    if [[ -z "${FRONTEND_DIR}" ]]; then unset ZERODECK_FRONTEND_DIR || true; fi
    exec "${HOME_DIR}/bin/zerodeckd" --host 127.0.0.1 --port "${PORT}" > "${LOG_FILE}" 2>&1
  ) &
  DAEMON_PID=$!
  printf '%s\n' "${DAEMON_PID}" > "${HOME_DIR}/daemon.pid"
  trap on_signal INT TERM
  trap 'cleanup_temp_dirs; rm -f "${HOME_DIR}/daemon.pid" 2>/dev/null || true' EXIT

  local deadline=$((SECONDS + 20)) ready=0 token="" body=""
  while (( SECONDS < deadline )); do
    if ! kill -0 "${DAEMON_PID}" 2>/dev/null; then
      wait "${DAEMON_PID}" 2>/dev/null || true
      DAEMON_PID=""
      print_last_log
      die "zerodeckd exited before becoming ready" "read ${LOG_FILE} or run ./scripts/dev doctor"
    fi
    if daemon_health_ok; then
      if [[ -z "${token}" ]]; then
        token="$(fetch_body "http://127.0.0.1:${PORT}/auth/token" || true)"
        token="${token//$'\r'/}"
        token="${token//$'\n'/}"
      fi
      if [[ -n "${token}" ]] && readiness_ok "${token}"; then
        ready=1
        break
      fi
    fi
    sleep 0.2
  done
  if [[ "${ready}" -ne 1 ]]; then
    stop_daemon
    print_last_log
    die "zerodeckd did not become ready at http://127.0.0.1:${PORT} within 20 seconds" "inspect ${LOG_FILE} or try ./scripts/dev doctor"
  fi

  local worker_failures=""
  if [[ -f "${LOG_FILE}" ]]; then
    worker_failures="$(grep -n 'worker failed' "${LOG_FILE}" 2>/dev/null | head -n 5 || true)"
  fi
  if [[ -n "${worker_failures}" ]]; then
    printf '\ndev: warning: plugin worker failed during startup:\n' >&2
    printf '%s\n' "${worker_failures}" | sed 's/^/  /' >&2
  fi

  local demo_status="disabled (--no-demo-plugin)"
  if [[ -d "${HOME_DIR}/plugins/ci-echo" ]]; then
    demo_status="installed at ${HOME_DIR}/plugins/ci-echo (CI Echo)"
  fi
  local frontend_status="skipped (--no-frontend)"
  if [[ -n "${FRONTEND_DIR}" ]]; then frontend_status="${FRONTEND_DIR}"; fi
  printf '\n'
  dev_print_summary
  if [[ -n "${worker_failures}" ]]; then
    printf 'dev: ZeroDeck is reachable, but plugin workers failed (see %s).\n' "${LOG_FILE}"
  else
    printf 'dev: ZeroDeck is ready.\n'
  fi
  print_ready_line "URL" "http://127.0.0.1:${PORT} (health: /healthz, ready: /readyz with X-Decky-Auth)"
  print_ready_line "Dev home" "${HOME_DIR}"
  print_ready_line "Log" "${LOG_FILE}"
  print_ready_line "Frontend" "${frontend_status}"
  print_ready_line "Demo plugin" "${demo_status}"
  print_ready_line "CLI" "${HOME_DIR}/bin/zd status | doctor | logs | qam status | dashboard"
  print_ready_line "Environment" "source ${HOME_DIR}/dev.env"
  print_ready_line "Stop" "Ctrl-C"
  printf '\n'

  local status=0
  wait "${DAEMON_PID}" || status=$?
  DAEMON_PID=""
  rm -f "${HOME_DIR}/daemon.pid"
  exit "${status}"
}

# ---------------------------------------------------------------------------
# Logs and clean
# ---------------------------------------------------------------------------

show_logs() {
  local log="${HOME_DIR}/logs/daemon.log"
  [[ -f "${log}" ]] || die "no dev daemon log at ${log}" "run ./scripts/dev once, or check --home DIR"
  if [[ "${FOLLOW}" -eq 1 ]]; then
    tail -n 50 -f "${log}"
  else
    tail -n 100 "${log}"
  fi
}

clean_dev() {
  local pid_file="${HOME_DIR}/daemon.pid" pid="" exe="" expected_exe="" cmd=""
  local target root_canon home_canon=""
  target="$(canonical_path "${HOME_DIR}")"
  root_canon="$(canonical_path "${ROOT}")"
  if [[ -n "${HOME:-}" ]]; then home_canon="$(canonical_path "${HOME}")"; fi
  if [[ -z "${target}" || "${target}" == "/" || "${target}" == "/home" || "${target}" == "/root" \
    || "${target}" == "/tmp" || "${target}" == "${root_canon}" || "${root_canon}" == "${target}/"* \
    || ( -n "${home_canon}" && "${target}" == "${home_canon}" ) ]]; then
    die "refusing to remove unsafe dev home path: ${HOME_DIR}" "pass --home DIR pointing at the dev home"
  fi
  if [[ -f "${pid_file}" ]]; then
    pid="$(tr -dc '0-9' < "${pid_file}" || true)"
    if [[ -n "${pid}" ]] && kill -0 "${pid}" 2>/dev/null; then
      exe="$(readlink "/proc/${pid}/exe" 2>/dev/null || true)"
      expected_exe="${target}/bin/zerodeckd"
      if [[ "${exe}" == "${expected_exe}" || "${exe}" == "${expected_exe} (deleted)" \
        || "${exe}" == "${HOME_DIR}/bin/zerodeckd" || "${exe}" == "${HOME_DIR}/bin/zerodeckd (deleted)" ]]; then
        printf 'dev: stopping zerodeckd (pid %s)...\n' "${pid}"
        kill -TERM "${pid}" 2>/dev/null || true
        local i
        for i in 1 2 3 4 5 6 7 8 9 10; do
          kill -0 "${pid}" 2>/dev/null || break
          sleep 0.5
        done
        if kill -0 "${pid}" 2>/dev/null; then kill -KILL "${pid}" 2>/dev/null || true; fi
      else
        cmd="$(ps -p "${pid}" -o args= 2>/dev/null || true)"
        printf 'dev: warning: pid %s is not the dev daemon for %s (%s); not stopping it\n' "${pid}" "${HOME_DIR}" "${cmd:-${exe:-unknown executable}}" >&2
      fi
    fi
    rm -f "${pid_file}"
  fi
  if [[ ! -e "${HOME_DIR}" ]]; then
    printf 'dev: nothing to remove (%s does not exist)\n' "${HOME_DIR}"
    return 0
  fi
  if [[ "${YES}" -eq 0 ]]; then
    local ans=""
    printf 'Remove dev home %s? [y/N] ' "${HOME_DIR}"
    IFS= read -r ans || true
    case "${ans}" in
      y|Y|yes|YES) ;;
      *) printf 'dev: aborted.\n'; return 0 ;;
    esac
  fi
  rm -rf -- "${HOME_DIR}" || die "failed to remove ${HOME_DIR}" "check permissions"
  printf 'dev: removed %s\n' "${HOME_DIR}"
  if resolve_cache_paths && [[ -d "${CACHE_HOST}" ]]; then
    printf 'dev: note: shared Blood cache kept at %s\n' "${CACHE_HOST}"
  fi
}

case "${SUBCMD}" in
  run)
    if [[ "${CHECK_ONLY}" -eq 1 ]]; then
      run_check
      exit 0
    fi
    prepare_all
    if [[ "${BUILD_ONLY}" -eq 1 ]]; then
      printf 'dev: prepared dev home at %s (build-only)\n' "${HOME_DIR}"
      exit 0
    fi
    launch_daemon
    ;;
  setup)
    prepare_all
    printf 'dev: setup complete. Run ./scripts/dev to launch, or source %s/dev.env\n' "${HOME_DIR}"
    ;;
  bootstrap)
    bootstrap
    ;;
  check)
    run_check
    ;;
  doctor)
    doctor
    ;;
  logs)
    show_logs
    ;;
  clean)
    clean_dev
    ;;
  *)
    die_usage "unknown subcommand: ${SUBCMD}"
    ;;
esac
