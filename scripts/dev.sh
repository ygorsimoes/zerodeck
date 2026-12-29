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
                      otherwise ${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home)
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
  printf 'dev: error: %s\n' "$1" >&2
  if [[ $# -ge 2 && -n "$2" ]]; then
    printf '  next: %s\n' "$2" >&2
  fi
  if [[ "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]]; then
    printf '  hint: run ./scripts/dev doctor for a full diagnostics report\n' >&2
  fi
  exit 1
}

bootstrap_die() {
  printf 'bootstrap: error: %s\n' "$1" >&2
  if [[ $# -ge 2 && -n "$2" ]]; then
    printf '  next: %s\n' "$2" >&2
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
    -f|--follow) FOLLOW=1; shift ;;
    -y|--yes) YES=1; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; [[ $# -eq 0 ]] || die_usage "unexpected argument: $1" ;;
    -*) die_usage "unknown option: $1" ;;
    *) if [[ "${SUBCMD_SET}" -eq 1 ]]; then die_usage "unexpected argument: $1"; else die_usage "unknown subcommand: $1"; fi ;;
  esac
done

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
if [[ "${HOME_SET}" -eq 0 ]]; then
  if [[ "${REPO_WRITABLE}" -eq 1 ]]; then
    HOME_DIR="${ROOT}/.dev-home"
  else
    if [[ -z "${XDG_STATE_HOME:-}" && -z "${HOME:-}" ]]; then
      die "cannot resolve the default dev home: HOME is unset and XDG_STATE_HOME is empty" "set HOME or XDG_STATE_HOME, or pass --home DIR"
    fi
    HOME_DIR="${XDG_STATE_HOME:-${HOME:-}/.local/state}/zerodeck/dev-home"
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

# ---------------------------------------------------------------------------
# Runtime detection
# ---------------------------------------------------------------------------

version_token_from_line() {
  local line="$1"
  line="${line#"blood "}"
  printf '%s' "${line%% *}"
}

blood_version_token() {
  local bin="$1" line
  line="$("${bin}" --version 2>/dev/null | head -n 1 || true)"
  version_token_from_line "${line}"
}

detect_blood_on_path() {
  BLOOD_PATH_STATE="missing"
  BLOOD_PATH_BIN=""
  BLOOD_PATH_VERSION=""
  if command -v blood >/dev/null 2>&1; then
    BLOOD_PATH_BIN="$(command -v blood)"
    BLOOD_PATH_VERSION="$(blood_version_token "${BLOOD_PATH_BIN}")"
    if [[ "${BLOOD_PATH_VERSION}" == "${BLOOD_VERSION}" ]]; then
      BLOOD_PATH_STATE="ok"
    else
      BLOOD_PATH_STATE="mismatch"
    fi
  fi
}

user_blood_version_token() {
  local line
  line="$(BLOOD_STD_STORE="${USER_BLOOD_STORE}" "${USER_BLOOD_BIN}" --version 2>/dev/null | head -n 1 || true)"
  version_token_from_line "${line}"
}

user_blood_ok() {
  [[ -x "${USER_BLOOD_BIN}" && -d "${USER_BLOOD_STORE}" ]] || return 1
  [[ "$(user_blood_version_token)" == "${BLOOD_VERSION}" ]]
}

activate_user_blood() {
  export BLOOD_STD_STORE="${USER_BLOOD_STORE}"
  case ":${PATH}:" in
    *":${DATA_ROOT}/bin:"*) ;;
    *) export PATH="${DATA_ROOT}/bin:${PATH}" ;;
  esac
}

classify_docker() {
  if [[ "${DOCKER_PROBED}" -eq 1 ]]; then
    return 0
  fi
  DOCKER_PROBED=1
  DOCKER_STATE="error"
  DOCKER_DETAIL=""
  if ! command -v docker >/dev/null 2>&1; then
    DOCKER_STATE="missing"
    DOCKER_DETAIL="docker CLI not found on PATH"
    return 0
  fi
  local out="" rc=0 line=""
  set +e
  out="$(docker info 2>&1)"
  rc=$?
  set -e
  if [[ "${rc}" -eq 0 ]]; then
    DOCKER_STATE="ok"
    return 0
  fi
  line="$(printf '%s\n' "${out}" | grep -iE 'permission denied|denied|not running|cannot connect|failed to connect|dial unix|error during connect' | head -n 1 || true)"
  if [[ -z "${line}" ]]; then
    line="$(printf '%s\n' "${out}" | sed -n '1p' || true)"
  fi
  DOCKER_DETAIL="${line:-docker info exited ${rc}}"
  case "${out}" in
    *[Pp][Ee][Rr][Mm][Ii][Ss][Ss][Ii][Oo][Nn]*[Dd][Ee][Nn][Ii][Ee][Dd]*|*[Dd][Ee][Nn][Ii][Ee][Dd]*) DOCKER_STATE="permission_denied" ;;
    *) DOCKER_STATE="daemon_down" ;;
  esac
}

docker_failure_reason() {
  case "${DOCKER_STATE}" in
    missing)
      RUNTIME_REASON="docker CLI not found on PATH"
      RUNTIME_NEXT="install Docker or run ./scripts/dev bootstrap"
      ;;
    daemon_down)
      RUNTIME_REASON="docker CLI found but the daemon is not reachable (${DOCKER_DETAIL})"
      RUNTIME_NEXT="start the Docker daemon (or rootless Docker) and retry"
      ;;
    permission_denied)
      RUNTIME_REASON="docker socket permission denied for $(id -un) (${DOCKER_DETAIL})"
      RUNTIME_NEXT="add $(id -un) to the docker group and re-login, or use rootless Docker"
      ;;
    *)
      RUNTIME_REASON="docker info failed (${DOCKER_DETAIL})"
      RUNTIME_NEXT="check docker info output and retry"
      ;;
  esac
}

choose_runtime() {
  RUNTIME=""
  RUNTIME_REASON=""
  RUNTIME_NEXT=""
  RUNTIME_WARNING=""
  detect_blood_on_path
  case "${MODE}" in
    native)
      if [[ "${BLOOD_PATH_STATE}" == "ok" ]]; then
        RUNTIME="native"
        return 0
      fi
      if user_blood_ok; then
        activate_user_blood
        RUNTIME="native"
        return 0
      fi
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        RUNTIME_REASON="host Blood is ${BLOOD_PATH_VERSION:-unknown}, need ${BLOOD_VERSION}"
        RUNTIME_NEXT="run ./scripts/dev bootstrap (installs user-space Blood ${BLOOD_VERSION}) or put Blood ${BLOOD_VERSION} on PATH"
      else
        RUNTIME_REASON="Blood ${BLOOD_VERSION} not found on PATH"
        RUNTIME_NEXT="run ./scripts/dev bootstrap (installs user-space Blood ${BLOOD_VERSION}) or put Blood ${BLOOD_VERSION} on PATH"
      fi
      return 1
      ;;
    docker)
      classify_docker
      if [[ "${DOCKER_STATE}" == "ok" ]]; then
        RUNTIME="docker"
        return 0
      fi
      docker_failure_reason
      return 1
      ;;
    auto)
      if [[ "${BLOOD_PATH_STATE}" == "ok" ]]; then
        RUNTIME="native"
        return 0
      fi
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        RUNTIME_WARNING="host Blood is ${BLOOD_PATH_VERSION:-unknown}; need ${BLOOD_VERSION}"
      fi
      classify_docker
      if [[ "${DOCKER_STATE}" == "ok" ]]; then
        RUNTIME="docker"
        return 0
      fi
      if user_blood_ok; then
        activate_user_blood
        RUNTIME="native"
        return 0
      fi
      local reasons=()
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        reasons+=("host Blood is ${BLOOD_PATH_VERSION:-unknown}, need ${BLOOD_VERSION}")
      else
        reasons+=("no Blood ${BLOOD_VERSION} on PATH")
      fi
      case "${DOCKER_STATE}" in
        missing) reasons+=("no Docker CLI on PATH") ;;
        daemon_down) reasons+=("Docker daemon is not reachable: ${DOCKER_DETAIL}") ;;
        permission_denied) reasons+=("Docker socket permission denied: ${DOCKER_DETAIL}") ;;
        *) reasons+=("Docker check failed: ${DOCKER_DETAIL}") ;;
      esac
      local joined="" r
      for r in "${reasons[@]}"; do
        if [[ -n "${joined}" ]]; then joined+="; "; fi
        joined+="${r}"
      done
      RUNTIME_REASON="${joined}"
      case "${DOCKER_STATE}" in
        permission_denied)
          RUNTIME_NEXT="add $(id -un) to the docker group and re-login, use rootless Docker, or run ./scripts/dev bootstrap"
          ;;
        daemon_down)
          RUNTIME_NEXT="start the Docker daemon (or rootless Docker), or run ./scripts/dev bootstrap"
          ;;
        *)
          RUNTIME_NEXT="run ./scripts/dev bootstrap to install a runtime (or install Blood ${BLOOD_VERSION} / Docker)"
          ;;
      esac
      return 1
      ;;
    *)
      RUNTIME_REASON="invalid runtime mode: ${MODE}"
      RUNTIME_NEXT="pass --native, --docker or leave runtime selection to auto"
      return 1
      ;;
  esac
}

# ---------------------------------------------------------------------------
# Filesystem, cache and library helpers
# ---------------------------------------------------------------------------

logical_cache_root() {
  if [[ -n "${ZERODECK_BLOOD_CACHE:-}" ]]; then
    printf '%s' "${ZERODECK_BLOOD_CACHE}"
  elif [[ -n "${XDG_CACHE_HOME:-}" ]]; then
    printf '%s' "${XDG_CACHE_HOME}/blood"
  elif [[ -n "${HOME:-}" ]]; then
    printf '%s' "${HOME}/.cache/blood"
  else
    return 1
  fi
}

resolve_cache_paths() {
  local root
  root="$(logical_cache_root)" || return 1
  CACHE_HOST="${root}"
  CACHE_PARENT="$(dirname "${CACHE_HOST}")"
  LOCK_PATH="${CACHE_PARENT}/zerodeck-dev.lock"
  return 0
}

dir_writable_problem() {
  local path="$1" existing="$1" parent owner mode allow_sticky="${2:-0}"
  while [[ ! -e "${existing}" ]]; do
    parent="$(dirname "${existing}")"
    if [[ "${parent}" == "${existing}" ]]; then break; fi
    existing="${parent}"
  done
  if [[ ! -d "${existing}" ]]; then
    CHECK_PATH="${existing}"
    CHECK_DETAIL="${existing} exists but is not a directory (for ${path})"
    return 1
  fi
  if [[ "${existing}" == "${path}" ]]; then
    owner="$(stat -c '%u' "${path}" 2>/dev/null || printf '?')"
    if [[ "${owner}" != "$(id -u)" ]]; then
      mode="$(stat -c '%a' "${path}" 2>/dev/null || printf '0')"
      if ! { [[ "${allow_sticky}" -eq 1 ]] && (( (8#${mode:-0} & 8#1000) != 0 )) && (( (8#${mode:-0} & 8#0002) != 0 )); }; then
        CHECK_PATH="${path}"
        CHECK_DETAIL="${path} is owned by uid ${owner} (you are uid $(id -u))"
        return 1
      fi
    fi
  fi
  if [[ ! -w "${existing}" || ! -x "${existing}" ]]; then
    CHECK_PATH="${existing}"
    CHECK_DETAIL="${path} is not writable by $(id -un) (uid $(id -u))"
    return 1
  fi
  return 0
}

lock_file_problem() {
  if [[ ! -e "${LOCK_PATH}" ]]; then
    return 0
  fi
  local owner
  owner="$(stat -c '%u' "${LOCK_PATH}" 2>/dev/null || printf '?')"
  if [[ "${owner}" != "$(id -u)" ]]; then
    CHECK_PATH="${LOCK_PATH}"
    CHECK_DETAIL="lock file ${LOCK_PATH} is owned by uid ${owner} (you are uid $(id -u))"
    return 1
  fi
  if [[ ! -w "${LOCK_PATH}" ]]; then
    CHECK_PATH="${LOCK_PATH}"
    CHECK_DETAIL="lock file ${LOCK_PATH} is not writable by $(id -un)"
    return 1
  fi
  return 0
}

check_cache_writable() {
  CHECK_PATH=""
  resolve_cache_paths || { CHECK_DETAIL="cannot locate the Blood cache (set ZERODECK_BLOOD_CACHE, XDG_CACHE_HOME or HOME)"; return 1; }
  if ! dir_writable_problem "${CACHE_HOST}"; then
    return 1
  fi
  if [[ "${CACHE_PARENT}" != "${CACHE_HOST}" ]] && ! dir_writable_problem "${CACHE_PARENT}" 1; then
    return 1
  fi
  if ! lock_file_problem; then
    return 1
  fi
  return 0
}

cache_path_under_home() {
  local path="$1" home="${HOME:-}"
  [[ -n "${home}" && "${home}" != "/" && "${path}" != "/" ]] || return 1
  path="$(canonical_path "${path}")"
  home="$(canonical_path "${home}")"
  [[ "${path}" == "${home}" || "${path}" == "${home%/}/"* ]]
}

cache_fix_hint() {
  local path="${CHECK_PATH:-${CACHE_HOST:-${CACHE_PARENT:-}}}"
  if [[ -z "${path}" ]] || ! cache_path_under_home "${path}"; then
    printf 'set ZERODECK_BLOOD_CACHE=<writable-dir>'
  else
    printf 'chown -R "%s:%s" "%s" or set ZERODECK_BLOOD_CACHE=<writable-dir>' "$(id -u)" "$(id -g)" "${path}"
  fi
}

free_kb_for_path() {
  local path="$1" existing="$1" parent kb
  while [[ ! -e "${existing}" ]]; do
    parent="$(dirname "${existing}")"
    if [[ "${parent}" == "${existing}" ]]; then break; fi
    existing="${parent}"
  done
  kb="$(df -Pk "${existing}" 2>/dev/null | awk 'NR==2 {print $4}' || true)"
  if [[ "${kb}" =~ ^[0-9]+$ ]]; then
    printf '%s' "${kb}"
  fi
}

path_device() {
  local path="$1" existing="$1" parent
  while [[ ! -e "${existing}" ]]; do
    parent="$(dirname "${existing}")"
    if [[ "${parent}" == "${existing}" ]]; then break; fi
    existing="${parent}"
  done
  stat -c '%d' "${existing}" 2>/dev/null || true
}

tar_verbose_has_unsafe_links() {
  local verbose="$1"
  printf '%s\n' "${verbose}" | awk '
    function normalize(path, base, parts, n, i, p, depth, out, res) {
      n = split((base == "" ? path : base "/" path), parts, "/")
      depth = 0
      for (i = 1; i <= n; i++) {
        p = parts[i]
        if (p == "" || p == ".") continue
        if (p == "..") {
          if (depth == 0) return "ESCAPED"
          depth--
          out[depth] = ""
        } else {
          depth++
          out[depth] = p
        }
      }
      res = ""
      for (i = 1; i <= depth; i++) res = (res == "" ? out[i] : res "/" out[i])
      return res
    }
    {
      line = $0
      for (i = 0; i < 5; i++) sub(/^[^ ]+ +/, "", line)
      idx = index(line, " -> ")
      kind = "symlink"
      if (idx > 0) {
        name = substr(line, 1, idx - 1)
        target = substr(line, idx + 4)
      } else {
        idx = index(line, " link to ")
        if (idx <= 0) next
        kind = "hardlink"
        name = substr(line, 1, idx - 1)
        target = substr(line, idx + 9)
      }
      if (target == "") next
      if (target ~ /^\//) {
        found = 1
        next
      }
      base = ""
      if (kind == "symlink") {
        slash = 0
        for (i = length(name); i > 0; i--) {
          if (substr(name, i, 1) == "/") {
            slash = i
            break
          }
        }
        if (slash > 0) base = substr(name, 1, slash - 1)
      }
      resolved = normalize(target, base)
      if (resolved == "ESCAPED" || resolved ~ /^\.\.(\/|$)/) found = 1
    }
    END { exit(found ? 0 : 1) }
  '
}

rotate_directory() {
  local staged="$1" target="$2" backup="${2}.old"
  rm -rf "${backup}" || return 1
  local had_old=0
  if [[ -e "${target}" || -L "${target}" ]]; then
    if ! mv "${target}" "${backup}"; then
      return 1
    fi
    had_old=1
  fi
  if ! mv "${staged}" "${target}"; then
    if [[ "${had_old}" -eq 1 ]]; then
      mv "${backup}" "${target}" 2>/dev/null || true
    fi
    rm -rf "${staged}" 2>/dev/null || true
    return 1
  fi
  rm -rf "${backup}" 2>/dev/null || true
  return 0
}

ensure_free_space() {
  local path="$1" need_kb="$2" what="$3" have_kb=""
  have_kb="$(free_kb_for_path "${path}")"
  if [[ -n "${have_kb}" ]] && (( have_kb < need_kb )); then
    local have_mb=$((have_kb / 1024)) need_mb=$((need_kb / 1024))
    die "not enough free disk space for ${what}: need about ${need_mb} MB, have ${have_mb} MB at ${path}" "free disk space or point XDG_DATA_HOME/XDG_CACHE_HOME at a larger filesystem"
  fi
}

ldconfig_binary() {
  local candidate
  for candidate in /sbin/ldconfig /usr/sbin/ldconfig; do
    if [[ -x "${candidate}" ]]; then
      printf '%s' "${candidate}"
      return 0
    fi
  done
  command -v ldconfig 2>/dev/null || true
}

library_present() {
  local lib="$1" ld entries="" found=""
  ld="$(ldconfig_binary)"
  if [[ -n "${ld}" ]]; then
    entries="$("${ld}" -p 2>/dev/null || true)"
    if [[ "${entries}" == *"${lib} "* ]]; then
      return 0
    fi
  fi
  found="$(find /lib /usr/lib /lib64 /usr/lib64 /usr/local/lib -maxdepth 4 -name "${lib}" -print -quit 2>/dev/null || true)"
  [[ -n "${found}" ]]
}

# ---------------------------------------------------------------------------
# Pre-flight checks (run before any side effect)
# ---------------------------------------------------------------------------

preflight_port() {
  if tcp_open 127.0.0.1 "${PORT}"; then
    if [[ "${PORT}" == "1337" ]]; then
      die "port 1337 on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)" "stop that process or pass --port 1338"
    fi
    die "port ${PORT} on 127.0.0.1 is already in use" "stop that process or pass --port <N> (Decky Loader uses 1337; --port 1338 avoids it)"
  fi
}

preflight_python() {
  local py ver
  if ! py="$(command -v python3 2>/dev/null)" || [[ -z "${py}" ]]; then
    die "python3 not found on PATH (need >= 3.10 for the Python worker host)" "put Python >= 3.10 first on PATH"
  fi
  if ! "${py}" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
    ver="$("${py}" --version 2>&1 | head -n 1 || true)"
    die "python3 at ${py} is ${ver:-unknown} (need >= 3.10)" "put Python >= 3.10 first on PATH"
  fi
  PYTHON_BIN="${py}"
}

preflight_runtime_libs() {
  local missing=() lib
  for lib in libssl.so.3 libcrypto.so.3 libsodium.so.23; do
    if ! library_present "${lib}"; then
      missing+=("${lib}")
    fi
  done
  if [[ ${#missing[@]} -gt 0 ]]; then
    die "missing runtime shared libraries: ${missing[*]}" "provide OpenSSL 3 (stock SteamOS ships libssl3) and libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run in the container image / a Distrobox; run ./scripts/dev doctor for details"
  fi
}

preflight_cache() {
  if ! check_cache_writable; then
    die "cannot use Blood cache: ${CHECK_DETAIL}" "$(cache_fix_hint)"
  fi
}

preflight_git() {
  local out="" rc=0
  if ! command -v git >/dev/null 2>&1; then
    if [[ "${RUNTIME}" == "native" ]]; then
      die "git not found on PATH (Blood pkg fetch needs git)" "install git or use --docker"
    fi
    return 0
  fi
  set +e
  out="$(git -C "${ROOT}" rev-parse --is-inside-work-tree 2>&1)"
  rc=$?
  set -e
  if [[ "${rc}" -eq 0 ]]; then
    return 0
  fi
  if [[ "${rc}" -eq 128 && "${out}" == *"dubious ownership"* ]]; then
    die "git refuses ${ROOT}: dubious ownership (exit 128)" "git config --global --add safe.directory ${ROOT}"
  fi
  return 0
}

preflight_home() {
  if ! dir_writable_problem "${HOME_DIR}"; then
    die "cannot use dev home: ${CHECK_DETAIL}" "pass --home DIR pointing to a writable directory"
  fi
}

preflight_all() {
  if [[ "${RUNTIME_RESOLVED}" -eq 0 ]]; then
    if ! choose_runtime; then
      die "${RUNTIME_REASON}" "${RUNTIME_NEXT}"
    fi
    RUNTIME_RESOLVED=1
  fi
  if [[ -n "${RUNTIME_WARNING}" ]]; then
    printf 'dev: warning: %s\n' "${RUNTIME_WARNING}" >&2
  fi
  if [[ "${SUBCMD}" == "run" || ( "${SUBCMD}" == "bootstrap" && "${BUILD_ONLY}" -eq 0 ) ]]; then
    preflight_port
  fi
  preflight_python
  preflight_runtime_libs
  preflight_cache
  preflight_git
  preflight_home
}

# ---------------------------------------------------------------------------
# Build and dev-home preparation
# ---------------------------------------------------------------------------

tcp_open() {
  (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null
}

init_cache() {
  resolve_cache_paths || die "cannot locate the Blood cache" "set ZERODECK_BLOOD_CACHE, XDG_CACHE_HOME or HOME to a directory outside the checkout"
  if ! check_cache_writable; then
    die "cannot use Blood cache: ${CHECK_DETAIL}" "$(cache_fix_hint)"
  fi
  mkdir -p "${CACHE_HOST}" || die "cannot create Blood cache ${CACHE_HOST}" "set ZERODECK_BLOOD_CACHE to a writable directory"
  if command -v flock >/dev/null 2>&1 && [[ -z "${LOCK_FD}" ]]; then
    if ! exec {LOCK_FD}>"${LOCK_PATH}"; then
      die "cannot open build lock ${LOCK_PATH}" "check write permission on ${CACHE_PARENT} or set ZERODECK_BLOOD_CACHE=<writable-dir>"
    fi
    flock -w 900 "${LOCK_FD}" || die "timed out waiting for another dev build lock" "retry once the other ./scripts/dev finishes"
  elif ! command -v flock >/dev/null 2>&1; then
    printf 'dev: warning: flock is unavailable; concurrent builds may race on the Blood cache\n' >&2
  fi
}

require_cache_writable() {
  if ! check_cache_writable; then
    die "cannot use Blood cache: ${CHECK_DETAIL}" "$(cache_fix_hint)"
  fi
}

release_lock() {
  if [[ -n "${LOCK_FD}" ]]; then
    flock -u "${LOCK_FD}" 2>/dev/null || true
    exec {LOCK_FD}>&-
    LOCK_FD=""
  fi
}

ensure_blood_image() {
  [[ "${RUNTIME}" == "docker" ]] || return 0
  if ! docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
    printf 'dev: building pinned Blood image %s from tools/blood/Dockerfile (about 1.5 GB)...\n' "${BLOOD_IMAGE}" >&2
    ensure_free_space "${ROOT}" 2097152 "Docker image ${BLOOD_IMAGE}"
    docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
      -t "${BLOOD_IMAGE}" -f "${ROOT}/tools/blood/Dockerfile" "${ROOT}/tools/blood" \
      || die "failed to build Blood image ${BLOOD_IMAGE}" "check network access and tools/blood/Dockerfile, or install Blood ${BLOOD_VERSION} on PATH"
  fi
}

run_blood() {
  if [[ "${RUNTIME}" == "native" ]]; then
    (cd "${ROOT}" && blood "$@")
  else
    docker run --rm --user "$(id -u):$(id -g)" \
      -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
      -v "${ROOT}:/workspace" -v "${HOME_DIR}:/dev-home" \
      -v "${CACHE_HOST}:/home/dev/.cache/blood" \
      -w /workspace "${BLOOD_IMAGE}" blood "$@"
  fi
}

run_tool() {
  if [[ "${RUNTIME}" == "native" ]]; then
    (cd "${ROOT}" && "$@")
  else
    docker run --rm --user "$(id -u):$(id -g)" \
      -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
      -v "${ROOT}:/workspace" -v "${HOME_DIR}:/dev-home" \
      -v "${CACHE_HOST}:/home/dev/.cache/blood" \
      -w /workspace "${BLOOD_IMAGE}" "$@"
  fi
}

needs_blood_build() {
  local out="$1"
  if [[ ! -f "${out}" ]]; then return 0; fi
  if [[ "${FORCE_REBUILD}" -eq 1 ]]; then return 0; fi
  local newer
  newer="$(find "${ROOT}/apps" "${ROOT}/packages" \
    "${ROOT}/workspace.blood" "${ROOT}/package.lock" \
    ! -path '*/__pycache__/*' ! -name '*.pyc' \
    -type f -newer "${out}" -print -quit 2>/dev/null || true)"
  [[ -n "${newer}" ]]
}

prepare_home() {
  mkdir -p "${HOME_DIR}/bin" "${HOME_DIR}/plugins" \
    "${HOME_DIR}/data" "${HOME_DIR}/settings" "${HOME_DIR}/logs" "${HOME_DIR}/update-root" \
    || die "cannot create dev home ${HOME_DIR}" "pass --home DIR pointing to a writable directory"
}

prepare_binaries() {
  local need=0
  needs_blood_build "${HOME_DIR}/bin/zerodeckd" && need=1
  needs_blood_build "${HOME_DIR}/bin/zerodeck" && need=1
  needs_blood_build "${HOME_DIR}/bin/zerodeckctl" && need=1
  if [[ "${need}" -eq 0 ]]; then
    printf 'dev: binaries up to date in %s/bin\n' "${HOME_DIR}"
    return 0
  fi
  ensure_blood_image
  require_cache_writable
  printf 'dev: building zerodeckd, zerodeck and zerodeckctl (%s)...\n' "${RUNTIME}"
  (cd "${ROOT}" && run_blood pkg fetch) || die "blood pkg fetch failed" "check network access or seed the Blood cache"
  local target_prefix="${HOME_DIR}/bin"
  if [[ "${RUNTIME}" == "docker" ]]; then target_prefix="/dev-home/bin"; fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeckd"; then
    run_blood build daemon.main -o "${target_prefix}/zerodeckd" || die "failed to build daemon.main" "run ./scripts/dev check"
  fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeck"; then
    run_blood build zerodeck_cli.main -o "${target_prefix}/zerodeck" || die "failed to build zerodeck_cli.main" "run ./scripts/dev check"
  fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeckctl"; then
    run_blood build controller.main -o "${target_prefix}/zerodeckctl" || die "failed to build controller.main" "run ./scripts/dev check"
  fi
  printf 'dev: built binaries in %s/bin\n' "${HOME_DIR}"
}

host_pnpm_ok() {
  command -v node >/dev/null 2>&1 || return 1
  command -v pnpm >/dev/null 2>&1 || return 1
  local node_v major v
  node_v="$(node --version 2>/dev/null || true)"
  node_v="${node_v#v}"
  major="${node_v%%.*}"
  [[ "${major}" =~ ^[0-9]+$ ]] && (( major >= 26 )) || return 1
  v="$(pnpm --version 2>/dev/null || true)"
  [[ "${v}" == "${PNPM_VERSION}" ]]
}

user_node_ok() {
  [[ -n "${NODE_VERSION}" && -x "${USER_NODE_DIR}/bin/node" ]] || return 1
  local v
  v="$("${USER_NODE_DIR}/bin/node" --version 2>/dev/null || true)"
  [[ "${v}" == "v${NODE_VERSION}" ]]
}

user_pnpm_ok() {
  user_node_ok || return 1
  [[ -x "${USER_PNPM_PREFIX}/bin/pnpm" ]] || return 1
  local v
  v="$(PATH="${USER_NODE_DIR}/bin:${PATH}" "${USER_PNPM_PREFIX}/bin/pnpm" --version 2>/dev/null || true)"
  [[ "${v}" == "${PNPM_VERSION}" ]]
}

activate_user_frontend_toolchain() {
  case ":${PATH}:" in
    *":${USER_NODE_DIR}/bin:"*) ;;
    *) export PATH="${USER_NODE_DIR}/bin:${PATH}" ;;
  esac
  case ":${PATH}:" in
    *":${USER_PNPM_PREFIX}/bin:"*) ;;
    *) export PATH="${USER_PNPM_PREFIX}/bin:${PATH}" ;;
  esac
}

frontend_pnpm_store() {
  if [[ -n "${XDG_CACHE_HOME:-}" ]]; then
    printf '%s' "${XDG_CACHE_HOME}/pnpm"
  elif [[ -n "${HOME:-}" ]]; then
    printf '%s' "${HOME}/.cache/pnpm"
  else
    return 1
  fi
}

ensure_frontend_image() {
  [[ "${RUNTIME}" == "docker" ]] || return 0
  if docker image inspect "${FRONTEND_IMAGE}" >/dev/null 2>&1; then
    return 0
  fi
  printf 'dev: building lightweight frontend image %s (Node/pnpm toolchain, about 456 MB)...\n' "${FRONTEND_IMAGE}" >&2
  ensure_free_space "${ROOT}" 819200 "Docker image ${FRONTEND_IMAGE}"
  if [[ ! "${PNPM_SHA256:-}" =~ ^[0-9a-f]{64}$ ]]; then
    die "tools/node-toolchain.env is missing a valid pnpm SHA-256 pin" "restore PNPM_SHA256 (64 hex characters) in tools/node-toolchain.env"
  fi
  local build_args=(
    --build-arg "PNPM_VERSION=${PNPM_VERSION}"
    --build-arg "PNPM_SHA256=${PNPM_SHA256}"
    --build-arg "NODE_VERSION=${NODE_VERSION}"
    --build-arg "NODE_SHA256_AMD64=${NODE_SHA256_AMD64}"
    --build-arg "NODE_SHA256_ARM64=${NODE_SHA256_ARM64}"
  )
  docker build "${build_args[@]}" --target frontend-build \
    -t "${FRONTEND_IMAGE}" -f "${ROOT}/Dockerfile" "${ROOT}" \
    || die "failed to build frontend image ${FRONTEND_IMAGE}: check that the Docker daemon is reachable and inspect the build output above" "install Node.js >= 26 and pnpm@${PNPM_VERSION} on the host, use --native, or build ${FRONTEND_IMAGE} manually"
}

install_user_frontend_toolchain() {
  if [[ -z "${NODE_VERSION}" ]]; then
    die "frontend build requires Node.js >= 26 and pnpm ${PNPM_VERSION}; tools/node-toolchain.env is missing the Node pin (native mode never invokes Docker)" "restore tools/node-toolchain.env, install Node.js >= 26 and pnpm@${PNPM_VERSION}, pass --no-frontend, or use --docker / Distrobox; run ./scripts/dev doctor"
  fi
  if ! command -v xz >/dev/null 2>&1; then
    die "xz is required to extract the pinned Node.js ${NODE_VERSION} tarball, but xz was not found on PATH (native mode never invokes Docker)" "use Docker (--docker) or a Distrobox container (the pinned images include xz-utils), pass --no-frontend, or run ./scripts/dev doctor"
  fi
  if [[ ! "${PNPM_SHA256:-}" =~ ^[0-9a-f]{64}$ ]]; then
    die "tools/node-toolchain.env is missing a valid pnpm SHA-256 pin" "restore PNPM_SHA256 (64 hex characters) in tools/node-toolchain.env"
  fi
  local node_arch="" sha="" url="" tarball="" source_label="" bytes="" actual="" listing="" verbose="" tmp="" node_bin="" src_root="" installed_version=""
  local pnpm_tarball="" pnpm_url="" pnpm_source_label="" pnpm_bytes="" pnpm_actual=""
  case "$(uname -m)" in
    x86_64|amd64) node_arch="x64"; sha="${NODE_SHA256_AMD64}" ;;
    aarch64|arm64) node_arch="arm64"; sha="${NODE_SHA256_ARM64}" ;;
    *) die "unsupported architecture for the pinned Node.js ${NODE_VERSION}: $(uname -m)" "install Node.js >= 26 and pnpm@${PNPM_VERSION} on PATH, pass --no-frontend, or use --docker / Distrobox" ;;
  esac
  [[ -n "${sha}" ]] || die "tools/node-toolchain.env has no Node.js SHA-256 pin for ${node_arch}" "restore NODE_SHA256_AMD64/NODE_SHA256_ARM64"
  if [[ -n "${ZERODECK_NODE_TARBALL:-}" ]]; then
    tarball="${ZERODECK_NODE_TARBALL}"
    [[ -f "${tarball}" && -r "${tarball}" ]] || die "ZERODECK_NODE_TARBALL is not a readable file: ${tarball}" "point ZERODECK_NODE_TARBALL at the pinned Node.js archive"
    source_label="${tarball}"
    bytes="$(wc -c < "${tarball}" | tr -d ' ' || true)"
  else
    mkdir -p "${CACHE_HOST}/downloads" || die "cannot create download directory ${CACHE_HOST}/downloads" "set ZERODECK_BLOOD_CACHE, XDG_CACHE_HOME or HOME to a writable directory"
    tarball="${CACHE_HOST}/downloads/node-v${NODE_VERSION}-linux-${node_arch}.tar.xz"
    url="https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${node_arch}.tar.xz"
    source_label="${url}"
    if [[ ! -f "${tarball}" ]]; then
      if [[ "${YES}" -eq 0 ]]; then
        if [[ -t 0 && -t 1 ]]; then
          printf 'dev: download pinned Node.js %s (~30 MB archive, ~180 MB extracted) from %s? [y/N] ' "${NODE_VERSION}" "${url}"
          local ans=""
          IFS= read -r ans || true
          case "${ans}" in
            y|Y|yes|YES) ;;
            *) die "frontend build requires Node.js >= 26 and pnpm ${PNPM_VERSION}; the pinned download was declined (native mode never invokes Docker)" "run ./scripts/dev bootstrap --native --yes, install Node.js >= 26 and pnpm@${PNPM_VERSION}, pass --no-frontend, or use --docker / Distrobox; run ./scripts/dev doctor" ;;
          esac
        else
          die "frontend build requires Node.js >= 26 and pnpm ${PNPM_VERSION} on PATH; downloading the pinned toolchain needs --yes (native mode never invokes Docker)" "rerun ./scripts/dev bootstrap --native --yes, install Node.js >= 26 and pnpm@${PNPM_VERSION}, pass --no-frontend, or use --docker / Distrobox; run ./scripts/dev doctor"
        fi
      fi
      printf 'dev: downloading pinned Node.js %s tarball (~30 MB archive, ~180 MB extracted)\n' "${NODE_VERSION}"
      printf '  url: %s\n  sha256: %s\n' "${url}" "${sha}"
      ensure_free_space "${CACHE_HOST}" 327680 "pinned Node.js ${NODE_VERSION} download and extraction"
      if ! download_file "${url}" "${tarball}"; then
        die "failed to download pinned Node.js ${NODE_VERSION} from ${url}" "check network access, pass --no-frontend, install Node.js >= 26 and pnpm@${PNPM_VERSION}, or use --docker / Distrobox"
      fi
    else
      printf 'dev: using cached Node.js tarball %s\n' "${tarball}"
    fi
    bytes=""
  fi
  if [[ -n "${ZERODECK_NODE_TARBALL:-}" ]]; then
    printf 'dev: Node.js tarball: %s (%s bytes)\n  sha256: %s\n' "${source_label}" "${bytes:-unknown}" "${sha}"
  fi
  command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required to verify Node.js" "provide sha256sum (GNU coreutils) and retry"
  actual="$(sha256sum "${tarball}" | awk '{print $1}')"
  if [[ "${actual}" != "${sha}" ]]; then
    if [[ -z "${ZERODECK_NODE_TARBALL:-}" ]]; then rm -f "${tarball}" || true; fi
    die "SHA-256 verification failed for Node.js ${NODE_VERSION} (${source_label}): expected ${sha}, got ${actual}" "refusing to install unverified Node.js; remove ${tarball} and retry, or install Node.js >= 26 and pnpm@${PNPM_VERSION} on PATH"
  fi
  if ! listing="$(tar -tJf "${tarball}" 2>/dev/null)"; then
    die "cannot list Node.js tarball ${tarball}" "use --docker or a Distrobox container with xz, pass --no-frontend, or run ./scripts/dev doctor"
  fi
  if printf '%s\n' "${listing}" | grep -E '(^/|(^|/)\.\.(/|$))' >/dev/null; then
    die "refusing Node.js tarball with unsafe paths: ${tarball}" "use the official pinned archive"
  fi
  verbose="$(tar -tJvf "${tarball}" 2>/dev/null)" || die "cannot inspect Node.js tarball ${tarball}" "use the official pinned archive"
  if tar_verbose_has_unsafe_links "${verbose}"; then
    die "refusing Node.js tarball with unsafe link targets: ${tarball}" "use the official pinned archive"
  fi
  mkdir -p "${DATA_ROOT}/node" || die "cannot create ${DATA_ROOT}/node" "set XDG_DATA_HOME to a writable directory"
  ensure_free_space "${DATA_ROOT}" 262144 "Node.js ${NODE_VERSION} extraction into ${DATA_ROOT}"
  tmp="$(mktemp -d "${DATA_ROOT}/node/.node-extract.XXXXXX")" || die "cannot create temp directory under ${DATA_ROOT}/node" "check permissions on ${DATA_ROOT}/node"
  track_temp_dir "${tmp}"
  if ! tar -xJf "${tarball}" -C "${tmp}"; then
    rm -rf "${tmp}"
    die "cannot extract Node.js tarball ${tarball}" "remove the archive and retry"
  fi
  node_bin="$(find "${tmp}" -maxdepth 4 -type f -path '*/bin/node' -print -quit 2>/dev/null || true)"
  if [[ -z "${node_bin}" ]]; then
    rm -rf "${tmp}"
    die "Node.js tarball does not contain a node executable" "use the official pinned archive"
  fi
  src_root="$(dirname "$(dirname "${node_bin}")")"
  if [[ ! -x "${src_root}/bin/npm" ]]; then
    rm -rf "${tmp}"
    die "Node.js tarball does not contain npm" "use the official pinned archive"
  fi
  installed_version="$("${node_bin}" --version 2>/dev/null | head -n 1 || true)"
  if [[ "${installed_version}" != "v${NODE_VERSION}" ]]; then
    rm -rf "${tmp}"
    die "Node.js tarball reported '${installed_version:-no version}', expected v${NODE_VERSION}" "use the official pinned archive"
  fi
  rm -rf "${USER_NODE_DIR}.new"
  track_temp_dir "${USER_NODE_DIR}.new"
  cp -a "${src_root}" "${USER_NODE_DIR}.new" || { rm -rf "${tmp}" "${USER_NODE_DIR}.new"; die "cannot copy Node.js into ${USER_NODE_DIR}" "check permissions on ${DATA_ROOT}/node"; }
  if ! rotate_directory "${USER_NODE_DIR}.new" "${USER_NODE_DIR}"; then
    die "cannot replace ${USER_NODE_DIR} atomically" "check permissions on ${DATA_ROOT}/node; the previous Node.js install was restored"
  fi
  untrack_temp_dir "${USER_NODE_DIR}.new"
  rm -rf "${tmp}"
  untrack_temp_dir "${tmp}"
  printf 'dev: installed pinned Node.js %s at %s\n' "${NODE_VERSION}" "${USER_NODE_DIR}"
  if [[ -n "${ZERODECK_PNPM_TARBALL:-}" ]]; then
    pnpm_tarball="${ZERODECK_PNPM_TARBALL}"
    [[ -f "${pnpm_tarball}" && -r "${pnpm_tarball}" ]] || die "ZERODECK_PNPM_TARBALL is not a readable file: ${pnpm_tarball}" "point ZERODECK_PNPM_TARBALL at the pinned pnpm archive"
    pnpm_source_label="${pnpm_tarball}"
    pnpm_bytes="$(wc -c < "${pnpm_tarball}" | tr -d ' ' || true)"
  else
    mkdir -p "${CACHE_HOST}/downloads" || die "cannot create download directory ${CACHE_HOST}/downloads" "set ZERODECK_BLOOD_CACHE, XDG_CACHE_HOME or HOME to a writable directory"
    pnpm_tarball="${CACHE_HOST}/downloads/pnpm-${PNPM_VERSION}.tgz"
    pnpm_url="https://registry.npmjs.org/pnpm/-/pnpm-${PNPM_VERSION}.tgz"
    pnpm_source_label="${pnpm_url}"
    if [[ ! -f "${pnpm_tarball}" ]]; then
      if [[ "${YES}" -eq 0 ]]; then
        if [[ -t 0 && -t 1 ]]; then
          printf 'dev: download pinned pnpm %s from %s? [y/N] ' "${PNPM_VERSION}" "${pnpm_url}"
          local ans=""
          IFS= read -r ans || true
          case "${ans}" in
            y|Y|yes|YES) ;;
            *) die "frontend build requires pnpm ${PNPM_VERSION}; the pinned pnpm download was declined (native mode never invokes Docker)" "run ./scripts/dev bootstrap --native --yes, install pnpm@${PNPM_VERSION} on PATH, pass --no-frontend, or use --docker / Distrobox; run ./scripts/dev doctor" ;;
          esac
        else
          die "frontend build requires pnpm ${PNPM_VERSION}; downloading the pinned pnpm tarball needs --yes (native mode never invokes Docker)" "rerun ./scripts/dev bootstrap --native --yes, install pnpm@${PNPM_VERSION} on PATH, pass --no-frontend, or use --docker / Distrobox; run ./scripts/dev doctor"
        fi
      fi
      printf 'dev: downloading pinned pnpm %s tarball\n' "${PNPM_VERSION}"
      printf '  url: %s\n  sha256: %s\n' "${pnpm_url}" "${PNPM_SHA256}"
      ensure_free_space "${CACHE_HOST}" 16384 "pinned pnpm ${PNPM_VERSION} download"
      if ! download_file "${pnpm_url}" "${pnpm_tarball}"; then
        die "failed to download pinned pnpm ${PNPM_VERSION} from ${pnpm_url}" "check network access, pass --no-frontend, install pnpm@${PNPM_VERSION} on PATH, or use --docker / Distrobox"
      fi
    else
      printf 'dev: using cached pnpm tarball %s\n' "${pnpm_tarball}"
    fi
    pnpm_bytes=""
  fi
  if [[ -n "${ZERODECK_PNPM_TARBALL:-}" ]]; then
    printf 'dev: pnpm tarball: %s (%s bytes)\n  sha256: %s\n' "${pnpm_source_label}" "${pnpm_bytes:-unknown}" "${PNPM_SHA256}"
  fi
  command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required to verify pnpm" "provide sha256sum (GNU coreutils) and retry"
  pnpm_actual="$(sha256sum "${pnpm_tarball}" | awk '{print $1}')"
  if [[ "${pnpm_actual}" != "${PNPM_SHA256}" ]]; then
    if [[ -z "${ZERODECK_PNPM_TARBALL:-}" ]]; then rm -f "${pnpm_tarball}" || true; fi
    die "SHA-256 verification failed for pnpm ${PNPM_VERSION} (${pnpm_source_label}): expected ${PNPM_SHA256}, got ${pnpm_actual}" "refusing to install unverified pnpm; remove ${pnpm_tarball} and retry, or install pnpm@${PNPM_VERSION} on PATH"
  fi
  mkdir -p "${USER_PNPM_PREFIX}" || die "cannot create ${USER_PNPM_PREFIX}" "check permissions on ${DATA_ROOT}"
  if ! PATH="${USER_NODE_DIR}/bin:${PATH}" "${USER_NODE_DIR}/bin/npm" install --global --no-fund --no-audit \
    --prefix "${USER_PNPM_PREFIX}" "${pnpm_tarball}"; then
    die "failed to install pinned pnpm ${PNPM_VERSION} from ${pnpm_tarball} with the pinned Node.js ${NODE_VERSION}" "check permissions on ${USER_PNPM_PREFIX}, install pnpm@${PNPM_VERSION} on PATH, pass --no-frontend, or use --docker / Distrobox"
  fi
  installed_version="$(PATH="${USER_NODE_DIR}/bin:${PATH}" "${USER_PNPM_PREFIX}/bin/pnpm" --version 2>/dev/null || true)"
  if [[ "${installed_version}" != "${PNPM_VERSION}" ]]; then
    die "installed pnpm reported '${installed_version:-no version}', expected ${PNPM_VERSION}" "remove ${USER_PNPM_PREFIX} and retry, or use --docker / Distrobox"
  fi
  activate_user_frontend_toolchain
  printf 'dev: installed pnpm %s at %s/bin/pnpm\n' "${PNPM_VERSION}" "${USER_PNPM_PREFIX}"
}

frontend_stale() {
  local out="$1"
  if [[ ! -f "${out}/index.js" ]]; then return 0; fi
  if [[ "${FORCE_REBUILD}" -eq 1 ]]; then return 0; fi
  local newer
  newer="$(find "${ROOT}/frontend/src" "${ROOT}/frontend/scripts" \
    "${ROOT}/frontend/package.json" "${ROOT}/frontend/vite.config.ts" \
    "${ROOT}/frontend/tsconfig.json" "${ROOT}/pnpm-lock.yaml" \
    -type f -newer "${out}/index.js" -print -quit 2>/dev/null || true)"
  [[ -n "${newer}" ]]
}

stage_frontend_sources() {
  local stage="$1"
  rm -rf "${stage}"
  mkdir -p "${stage}"
  cp "${ROOT}/package.json" "${ROOT}/pnpm-workspace.yaml" "${ROOT}/pnpm-lock.yaml" \
    "${ROOT}/tsconfig.base.json" "${stage}/"
  cp -R "${ROOT}/frontend" "${stage}/frontend"
  rm -rf "${stage}/frontend/node_modules" "${stage}/frontend/dist"
}

build_frontend_with_host_pnpm() {
  local out_dir="$1" use_repo_out="$2" stage="$3"
  if [[ "${use_repo_out}" -eq 1 ]]; then
    if [[ ! -d "${ROOT}/frontend/node_modules" ]]; then
      (cd "${ROOT}" && pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false) \
        || die "frontend dependency install failed" "check network access and pnpm ${PNPM_VERSION}"
    fi
    (cd "${ROOT}" && pnpm --dir frontend build) || die "frontend build failed" "run pnpm --dir frontend build manually"
    FRONTEND_DIR="${ROOT}/frontend/dist"
  else
    stage_frontend_sources "${stage}"
    if ! (cd "${stage}" && pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false && pnpm --dir frontend build); then
      rm -rf "${stage}"
      die "frontend build failed" "check network access and pnpm ${PNPM_VERSION}"
    fi
    rm -rf "${out_dir}"
    mkdir -p "${out_dir}"
    cp -R "${stage}/frontend/dist/." "${out_dir}/" || { rm -rf "${stage}"; die "failed to copy built frontend" "check permissions on ${out_dir}"; }
    rm -rf "${stage}"
    FRONTEND_DIR="${out_dir}"
  fi
}

prepare_frontend() {
  if [[ "${BUILD_FRONTEND}" -eq 0 ]]; then
    FRONTEND_DIR=""
    FRONTEND_EXPECTED=0
    printf 'dev: frontend build skipped (--no-frontend)\n'
    return 0
  fi
  local out_dir use_repo_out=0
  if [[ "${HOME_SET}" -eq 1 || "${REPO_WRITABLE}" -eq 0 ]]; then
    out_dir="${HOME_DIR}/frontend-dist"
  else
    out_dir="${ROOT}/frontend/dist"
    use_repo_out=1
  fi
  if ! frontend_stale "${out_dir}"; then
    FRONTEND_DIR="${out_dir}"
    FRONTEND_EXPECTED=1
    printf 'dev: frontend up to date at %s\n' "${FRONTEND_DIR}"
    return 0
  fi
  printf 'dev: building frontend (frontend/dist)...\n'
  local stage="${HOME_DIR}/frontend-src"
  if host_pnpm_ok; then
    build_frontend_with_host_pnpm "${out_dir}" "${use_repo_out}" "${stage}"
  elif user_pnpm_ok; then
    activate_user_frontend_toolchain
    printf 'dev: using user-space Node.js %s and pnpm %s from %s\n' "${NODE_VERSION}" "${PNPM_VERSION}" "${DATA_ROOT}"
    build_frontend_with_host_pnpm "${out_dir}" "${use_repo_out}" "${stage}"
  elif [[ "${RUNTIME}" == "native" ]]; then
    install_user_frontend_toolchain
    build_frontend_with_host_pnpm "${out_dir}" "${use_repo_out}" "${stage}"
  else
    ensure_frontend_image
    local store
    store="$(frontend_pnpm_store)" || die "cannot locate the pnpm store (set XDG_CACHE_HOME or HOME)" "set XDG_CACHE_HOME to a writable directory"
    mkdir -p "${store}" || die "cannot create pnpm store ${store}" "check permissions on ${store}"
    stage_frontend_sources "${stage}"
    if ! docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp \
      -v "${stage}:/app" -v "${store}:/pnpm-store" \
      "${FRONTEND_IMAGE}" /usr/local/bin/frontend-build; then
      rm -rf "${stage}"
      die "frontend build in Docker failed" "check that the Docker daemon is reachable, network access and the ${FRONTEND_IMAGE} image, or use --native with Node.js >= 26 and pnpm@${PNPM_VERSION}"
    fi
    rm -rf "${out_dir}"
    mkdir -p "${out_dir}"
    cp -R "${stage}/frontend/dist/." "${out_dir}/" || { rm -rf "${stage}"; die "failed to copy built frontend" "check permissions on ${out_dir}"; }
    rm -rf "${stage}"
    FRONTEND_DIR="${out_dir}"
  fi
  FRONTEND_EXPECTED=1
  printf 'dev: built frontend at %s\n' "${FRONTEND_DIR}"
}

prepare_demo_plugin() {
  if [[ "${DEMO_PLUGIN}" -eq 0 ]]; then
    printf 'dev: demo plugin skipped (--no-demo-plugin)\n'
    return 0
  fi
  local src="${ROOT}/deploy/update/tests/fixtures/ci-echo"
  if [[ ! -d "${src}" ]]; then
    printf 'dev: warning: demo plugin fixture not found at %s\n' "${src}" >&2
    return 0
  fi
  rm -rf "${HOME_DIR}/plugins/ci-echo"
  cp -R "${src}" "${HOME_DIR}/plugins/ci-echo" \
    || die "failed to install demo plugin" "check permissions on ${HOME_DIR}/plugins"
  printf 'dev: installed demo plugin ci-echo at %s/plugins/ci-echo\n' "${HOME_DIR}"
}

write_dev_env() {
  local env_file="${HOME_DIR}/dev.env"
  if [[ -z "${PYTHON_BIN}" ]]; then
    PYTHON_BIN="$(command -v python3 2>/dev/null || true)"
  fi
  {
    printf '# Generated by scripts/dev.sh\n'
    printf 'export ZERODECK_DEV_HOME=%q\n' "${HOME_DIR}"
    printf 'export UNPRIVILEGED_PATH=%q\n' "${HOME_DIR}"
    printf 'export PRIVILEGED_PATH=%q\n' "${HOME_DIR}"
    printf 'export DECKY_USER_HOME=%q\n' "${HOME_DIR}"
    printf 'export ZERODECK_PYTHON_HOST=%q\n' "${ROOT}/hosts/python"
    printf 'export PYTHONPATH=%q\n' "${ROOT}/hosts/python"
    printf 'export ZERODECK_PYTHON_BIN=%q\n' "${PYTHON_BIN}"
    printf 'export ZERODECK_CONTROLLER=%q\n' "${HOME_DIR}/bin/zerodeckctl"
    printf 'export ZERODECK_UPDATE_ROOT=%q\n' "${HOME_DIR}/update-root"
    printf 'export ZERODECK_READY_URL=%q\n' "http://127.0.0.1:${PORT}"
    printf 'export PYTHONDONTWRITEBYTECODE=1\n'
    if [[ -n "${FRONTEND_DIR}" ]]; then
      printf 'export ZERODECK_FRONTEND_DIR=%q\n' "${FRONTEND_DIR}"
    fi
  } > "${env_file}" || die "cannot write ${env_file}" "check permissions on ${HOME_DIR}"
}

write_zd_wrapper() {
  local zd="${HOME_DIR}/bin/zd"
  cat > "${zd}" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=/dev/null
. "${SELF_DIR}/../dev.env"
exec "${SELF_DIR}/zerodeck" "$@"
EOF
  chmod 0755 "${zd}" || die "cannot make ${zd} executable" "check permissions on ${HOME_DIR}/bin"
}

prepare_after_preflight() {
  printf 'dev: dev home: %s\n' "${HOME_DIR}"
  prepare_home
  init_cache
  prepare_binaries
  prepare_frontend
  prepare_demo_plugin
  write_dev_env
  write_zd_wrapper
  release_lock
}

prepare_all() {
  preflight_all
  prepare_after_preflight
}

run_check() {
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

# ---------------------------------------------------------------------------
# Bootstrap (user-space Blood install)
# ---------------------------------------------------------------------------

header_search_dirs() {
  local dir pkg inc
  printf '%s\n' /usr/include /usr/local/include
  for dir in /usr/include/*-linux-gnu; do
    if [[ -d "${dir}" ]]; then
      printf '%s\n' "${dir}"
    fi
  done
  if command -v pkg-config >/dev/null 2>&1; then
    for pkg in openssl libsodium; do
      inc="$(pkg-config --variable=includedir "${pkg}" 2>/dev/null || true)"
      if [[ -n "${inc}" && -d "${inc}" ]]; then
        printf '%s\n' "${inc}"
      fi
    done
  fi
}

header_present() {
  local rel="$1" dir
  while IFS= read -r dir; do
    if [[ -n "${dir}" && -f "${dir}/${rel}" ]]; then
      return 0
    fi
  done < <(header_search_dirs)
  return 1
}

check_bootstrap_toolchain() {
  TOOLCHAIN_MISSING=""
  local missing=() clang_bin="" clang_ver="" lld_bin="" tmp=""
  if command -v clang >/dev/null 2>&1; then
    clang_bin="$(command -v clang)"
    clang_ver="$("${clang_bin}" --version 2>/dev/null | sed -n '1s/[^0-9]*\([0-9][0-9]*\).*/\1/p' || true)"
    if [[ ! "${clang_ver}" =~ ^[0-9]+$ ]] || (( clang_ver < 16 )); then
      missing+=("clang >= 16 (found ${clang_ver:-unknown})")
    fi
  else
    missing+=("clang >= 16")
  fi
  lld_bin="$(command -v ld.lld 2>/dev/null || command -v lld 2>/dev/null || true)"
  if [[ -z "${lld_bin}" ]]; then
    missing+=("lld")
  fi
  if ! header_present "openssl/ssl.h"; then
    missing+=("libssl-dev headers (openssl/ssl.h)")
  fi
  if ! header_present "sodium.h"; then
    missing+=("libsodium-dev headers (sodium.h)")
  fi
  if [[ ${#missing[@]} -gt 0 ]]; then
    local joined="" m
    for m in "${missing[@]}"; do
      if [[ -n "${joined}" ]]; then joined+=", "; fi
      joined+="${m}"
    done
    TOOLCHAIN_MISSING="${joined}"
    return 1
  fi
  return 0
}

bootstrap_missing_toolchain_error() {
  printf 'bootstrap: error: cannot bootstrap natively on this host: missing build prerequisites: %s\n' "${TOOLCHAIN_MISSING}" >&2
  printf '  note: the pinned Blood tarball alone cannot compile ZeroDeck; it needs Clang >= 16, lld,\n' >&2
  printf '        libssl-dev and libsodium-dev headers.\n' >&2
  printf '  options:\n' >&2
  if [[ "${MODE}" == "native" ]]; then
    printf '    - Docker: available as an alternative if a Docker daemon is usable (rerun with --docker)\n' >&2
  elif [[ "${DOCKER_STATE}" == "ok" ]]; then
    printf '    - Docker: daemon reachable (rerun with --docker)\n' >&2
  elif [[ -n "${DOCKER_DETAIL}" ]]; then
    printf '    - Docker: not usable (%s)\n' "${DOCKER_DETAIL}" >&2
  else
    printf '    - Docker: not usable on this host\n' >&2
  fi
  printf '    - Distrobox: run inside a Distrobox container that provides Clang >= 16, lld and the dev headers\n' >&2
  printf '    - prebuilt bundle: a prebuilt Blood-era release archive would be the clean path (no compiler on host)\n' >&2
  printf '  next: run ./scripts/dev bootstrap --docker (or use a Distrobox container)\n' >&2
  exit 1
}

bootstrap_resolve_runtime() {
  BOOTSTRAP_NEEDS_INSTALL=0
  detect_blood_on_path
  case "${MODE}" in
    docker)
      classify_docker
      if [[ "${DOCKER_STATE}" == "ok" ]]; then
        RUNTIME="docker"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using Docker runtime (%s)\n' "${BLOOD_IMAGE}"
        return 0
      fi
      docker_failure_reason
      bootstrap_die "${RUNTIME_REASON}" "${RUNTIME_NEXT}"
      ;;
    native)
      if [[ "${BLOOD_PATH_STATE}" == "ok" ]]; then
        RUNTIME="native"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using host Blood %s at %s\n' "${BLOOD_VERSION}" "${BLOOD_PATH_BIN}"
        return 0
      fi
      if user_blood_ok; then
        activate_user_blood
        RUNTIME="native"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using user-space Blood %s at %s\n' "${BLOOD_VERSION}" "${USER_BLOOD_BIN}"
        return 0
      fi
      if ! check_bootstrap_toolchain; then
        bootstrap_missing_toolchain_error
      fi
      RUNTIME="native"
      RUNTIME_RESOLVED=1
      BOOTSTRAP_NEEDS_INSTALL=1
      printf 'bootstrap: Blood %s is not installed; will install the pinned tarball into %s\n' "${BLOOD_VERSION}" "${DATA_ROOT}"
      ;;
    auto)
      if [[ "${BLOOD_PATH_STATE}" == "ok" ]]; then
        RUNTIME="native"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using host Blood %s at %s\n' "${BLOOD_VERSION}" "${BLOOD_PATH_BIN}"
        return 0
      fi
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        printf 'bootstrap: note: host Blood is %s, need %s\n' "${BLOOD_PATH_VERSION:-unknown}" "${BLOOD_VERSION}" >&2
      fi
      classify_docker
      if [[ "${DOCKER_STATE}" == "ok" ]]; then
        RUNTIME="docker"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using Docker runtime (%s)\n' "${BLOOD_IMAGE}"
        return 0
      fi
      if user_blood_ok; then
        activate_user_blood
        RUNTIME="native"
        RUNTIME_RESOLVED=1
        printf 'bootstrap: using user-space Blood %s at %s\n' "${BLOOD_VERSION}" "${USER_BLOOD_BIN}"
        return 0
      fi
      if ! check_bootstrap_toolchain; then
        bootstrap_missing_toolchain_error
      fi
      RUNTIME="native"
      RUNTIME_RESOLVED=1
      BOOTSTRAP_NEEDS_INSTALL=1
      printf 'bootstrap: Docker is not usable (%s); will install pinned Blood %s into %s\n' \
        "${DOCKER_DETAIL:-missing}" "${BLOOD_VERSION}" "${DATA_ROOT}"
      ;;
  esac
}

download_file() {
  local url="$1" out="$2"
  local tmp="${out}.part"
  rm -f "${tmp}"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 2 -o "${tmp}" "${url}" || { rm -f "${tmp}"; return 1; }
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "${tmp}" "${url}" || { rm -f "${tmp}"; return 1; }
  elif [[ -n "${PYTHON_BIN}" ]] && command -v "${PYTHON_BIN}" >/dev/null 2>&1; then
    "${PYTHON_BIN}" - "${url}" "${tmp}" <<'PY' || { rm -f "${tmp}"; return 1; }
import sys
import urllib.request
url, dest = sys.argv[1], sys.argv[2]
with urllib.request.urlopen(url, timeout=60) as response, open(dest, "wb") as out:
    while True:
        chunk = response.read(65536)
        if not chunk:
            break
        out.write(chunk)
PY
  else
    return 2
  fi
  mv "${tmp}" "${out}"
}

bootstrap_install_user_blood() {
  local arch sha url tarball source_label actual bytes tmp blood_bin src_root version_line version_token verbose=""
  case "$(uname -m)" in
    x86_64|amd64) arch="x86_64"; sha="${BLOOD_SHA256_AMD64}" ;;
    aarch64|arm64) arch="aarch64"; sha="${BLOOD_SHA256_ARM64}" ;;
    *) bootstrap_die "unsupported architecture for Blood ${BLOOD_VERSION}: $(uname -m)" "use Docker or a Distrobox container for this architecture" ;;
  esac
  [[ -n "${sha}" ]] || bootstrap_die "tools/blood/toolchain.env has no SHA-256 pin for ${arch}" "restore BLOOD_SHA256_AMD64/BLOOD_SHA256_ARM64"
  if [[ -n "${ZERODECK_BLOOD_TARBALL:-}" ]]; then
    tarball="${ZERODECK_BLOOD_TARBALL}"
    [[ -f "${tarball}" && -r "${tarball}" ]] || bootstrap_die "ZERODECK_BLOOD_TARBALL is not a readable file: ${tarball}" "point ZERODECK_BLOOD_TARBALL at the pinned Blood archive"
    source_label="${tarball}"
    bytes="$(wc -c < "${tarball}" | tr -d ' ' || true)"
  else
    mkdir -p "${CACHE_HOST}/downloads" || bootstrap_die "cannot create download directory ${CACHE_HOST}/downloads" "set XDG_CACHE_HOME or ZERODECK_BLOOD_CACHE to a writable directory"
    tarball="${CACHE_HOST}/downloads/blood-${BLOOD_VERSION}-linux-${arch}.tar.gz"
    url="https://github.com/anomalyco/blood/releases/download/v${BLOOD_VERSION}/blood-${BLOOD_VERSION}-linux-${arch}.tar.gz"
    source_label="${url}"
    if [[ ! -f "${tarball}" ]]; then
      if [[ "${YES}" -eq 0 ]]; then
        if [[ -t 0 && -t 1 ]]; then
          printf 'bootstrap: download pinned Blood %s (~137.5 MiB archive, ~253.4 MiB extracted) from %s? [y/N] ' "${BLOOD_VERSION}" "${url}"
          local ans=""
          IFS= read -r ans || true
          case "${ans}" in
            y|Y|yes|YES) ;;
            *) bootstrap_die "bootstrap cancelled before download" "rerun with --yes to install without prompting" ;;
          esac
        else
          bootstrap_die "bootstrap needs --yes to download Blood ${BLOOD_VERSION} without a terminal" "rerun with --yes"
        fi
      fi
      printf 'bootstrap: downloading Blood %s tarball (~137.5 MiB archive, ~253.4 MiB extracted)\n' "${BLOOD_VERSION}"
      printf '  url: %s\n  sha256: %s\n' "${url}" "${sha}"
      ensure_free_space "${CACHE_HOST}" 614400 "pinned Blood ${BLOOD_VERSION} download and extraction"
      if ! download_file "${url}" "${tarball}"; then
        bootstrap_die "failed to download ${url}" "check network access (or set ZERODECK_BLOOD_TARBALL to a local archive)"
      fi
    else
      printf 'bootstrap: using cached Blood tarball %s\n' "${tarball}"
    fi
    bytes=""
  fi
  if [[ -n "${ZERODECK_BLOOD_TARBALL:-}" ]]; then
    printf 'bootstrap: Blood tarball: %s (%s bytes)\n  sha256: %s\n' "${source_label}" "${bytes:-unknown}" "${sha}"
  fi
  command -v sha256sum >/dev/null 2>&1 || bootstrap_die "sha256sum is required to verify Blood" "provide sha256sum (GNU coreutils) and retry"
  actual="$(sha256sum "${tarball}" | awk '{print $1}')"
  if [[ "${actual}" != "${sha}" ]]; then
    if [[ -z "${ZERODECK_BLOOD_TARBALL:-}" ]]; then rm -f "${tarball}" || true; fi
    bootstrap_die "SHA-256 verification failed for Blood ${BLOOD_VERSION} (${source_label}): expected ${sha}, got ${actual}" "refusing to install unverified Blood; re-download the pinned archive and retry"
  fi
  local listing=""
  if ! listing="$(tar -tzf "${tarball}" 2>/dev/null)"; then
    bootstrap_die "cannot read Blood tarball ${tarball}" "use the official pinned archive"
  fi
  if printf '%s\n' "${listing}" | grep -E '(^/|(^|/)\.\.(/|$))' >/dev/null; then
    bootstrap_die "refusing Blood tarball with unsafe paths: ${tarball}" "use the official pinned archive"
  fi
  verbose="$(tar -tzvf "${tarball}" 2>/dev/null)" || bootstrap_die "cannot inspect Blood tarball ${tarball}" "use the official pinned archive"
  if tar_verbose_has_unsafe_links "${verbose}"; then
    bootstrap_die "refusing Blood tarball with unsafe link targets: ${tarball}" "use the official pinned archive"
  fi
  mkdir -p "${DATA_ROOT}" || bootstrap_die "cannot create ${DATA_ROOT}" "set XDG_DATA_HOME to a writable directory"
  ensure_free_space "${DATA_ROOT}" 409600 "Blood extraction into ${DATA_ROOT}"
  tmp="$(mktemp -d "${DATA_ROOT}/.blood-extract.XXXXXX")" || bootstrap_die "cannot create temp directory under ${DATA_ROOT}" "check permissions on ${DATA_ROOT}"
  track_temp_dir "${tmp}"
  if ! tar -xzf "${tarball}" -C "${tmp}"; then
    rm -rf "${tmp}"
    bootstrap_die "cannot extract Blood tarball ${tarball}" "remove the archive and retry"
  fi
  blood_bin="$(find "${tmp}" -maxdepth 4 -type f -name blood -print -quit 2>/dev/null || true)"
  if [[ -z "${blood_bin}" ]]; then
    rm -rf "${tmp}"
    bootstrap_die "Blood tarball does not contain a blood executable" "use the official pinned archive"
  fi
  src_root="$(dirname "${blood_bin}")"
  if [[ "$(basename "${src_root}")" == "bin" ]]; then src_root="$(dirname "${src_root}")"; fi
  if [[ ! -d "${src_root}/std-store" ]]; then
    rm -rf "${tmp}"
    bootstrap_die "Blood tarball does not contain std-store" "use the official pinned archive"
  fi
  mkdir -p "${DATA_ROOT}/bin" || { rm -rf "${tmp}"; bootstrap_die "cannot create ${DATA_ROOT}/bin" "check permissions on ${DATA_ROOT}"; }
  install -m 0755 "${blood_bin}" "${DATA_ROOT}/bin/blood.new" || { rm -rf "${tmp}"; bootstrap_die "cannot install blood binary" "check permissions on ${DATA_ROOT}/bin"; }
  rm -rf "${DATA_ROOT}/std-store.new"
  track_temp_dir "${DATA_ROOT}/std-store.new"
  cp -a "${src_root}/std-store" "${DATA_ROOT}/std-store.new" || { rm -rf "${tmp}" "${DATA_ROOT}/std-store.new"; bootstrap_die "cannot copy std-store" "check permissions on ${DATA_ROOT}"; }
  if ! rotate_directory "${DATA_ROOT}/std-store.new" "${DATA_ROOT}/std-store"; then
    rm -f "${DATA_ROOT}/bin/blood.new"
    bootstrap_die "cannot replace ${DATA_ROOT}/std-store atomically" "check permissions on ${DATA_ROOT}; the previous std-store was restored"
  fi
  untrack_temp_dir "${DATA_ROOT}/std-store.new"
  mv -f "${DATA_ROOT}/bin/blood.new" "${DATA_ROOT}/bin/blood"
  if [[ -d "${src_root}/share/migrations" ]]; then
    mkdir -p "${DATA_ROOT}/share/blood"
    rm -rf "${DATA_ROOT}/share/blood/migrations"
    cp -a "${src_root}/share/migrations" "${DATA_ROOT}/share/blood/migrations" || true
  fi
  if [[ -f "${src_root}/LICENSE" ]]; then install -m 0644 "${src_root}/LICENSE" "${DATA_ROOT}/LICENSE" || true; fi
  if [[ -f "${src_root}/THIRD-PARTY-NOTICES.md" ]]; then install -m 0644 "${src_root}/THIRD-PARTY-NOTICES.md" "${DATA_ROOT}/THIRD-PARTY-NOTICES.md" || true; fi
  rm -rf "${tmp}"
  untrack_temp_dir "${tmp}"
  version_line="$(BLOOD_STD_STORE="${USER_BLOOD_STORE}" "${USER_BLOOD_BIN}" --version 2>/dev/null | head -n 1 || true)"
  version_token="$(version_token_from_line "${version_line}")"
  if [[ "${version_token}" != "${BLOOD_VERSION}" ]]; then
    bootstrap_die "installed Blood at ${USER_BLOOD_BIN} reported '${version_line:-no version}', expected ${BLOOD_VERSION}" "remove ${DATA_ROOT} and retry with the pinned archive"
  fi
  activate_user_blood
  printf 'bootstrap: installed Blood %s at %s (BLOOD_STD_STORE=%s)\n' "${BLOOD_VERSION}" "${USER_BLOOD_BIN}" "${USER_BLOOD_STORE}"
}

bootstrap() {
  local version os arch username
  version="$(cat "${ROOT}/VERSION" 2>/dev/null || printf 'unknown')"
  os="$(uname -s | tr '[:upper:]' '[:lower:]')"
  arch="$(uname -m)"
  username="$(id -un)"
  resolve_cache_paths || true
  printf 'ZeroDeck bootstrap %s - %s/%s - user %s (uid %s)\n' "${version}" "${os}" "${arch}" "${username}" "$(id -u)"
  printf 'Workspace: %s\n' "${ROOT}"
  printf 'Data:      %s\n' "${DATA_ROOT}"
  printf 'Cache:     %s\n' "${CACHE_HOST:-unknown}"
  printf 'Logs:      %s/logs\n' "${HOME_DIR}"
  bootstrap_resolve_runtime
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
  local controller="${HOME_DIR}/bin/zerodeckctl" msg=""
  if [[ -x "${controller}" ]]; then
    msg="$("${controller}" steam-preflight 2>&1 || true)"
    msg="${msg//$'\r'/}"
    msg="${msg//$'\n'/ }"
    printf 'dev: CEF/Steam preflight: %s\n' "${msg:-unavailable}"
  else
    printf 'dev: CEF/Steam preflight: skipped (zerodeckctl not built)\n'
  fi
  if ! tcp_open 127.0.0.1 8080; then
    printf 'dev: note: Steam remote debugging is not reachable on 127.0.0.1:8080; enable ~/.steam/steam/.cef-enable-remote-debugging (or run zerodeckctl steam-preflight --enable-marker) and restart Steam for QAM.\n'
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
  if [[ -n "${worker_failures}" ]]; then
    printf '\ndev: ZeroDeck is reachable, but plugin workers failed (see %s).\n' "${LOG_FILE}"
  else
    printf '\ndev: ZeroDeck is ready.\n'
  fi
  printf '  URL:         http://127.0.0.1:%s (health: /healthz, ready: /readyz with X-Decky-Auth)\n' "${PORT}"
  printf '  Dev home:    %s\n' "${HOME_DIR}"
  printf '  Log:         %s\n' "${LOG_FILE}"
  printf '  Frontend:    %s\n' "${frontend_status}"
  printf '  Demo plugin: %s\n' "${demo_status}"
  printf '  CLI:         %s/bin/zd status | doctor | logs | qam status | dashboard\n' "${HOME_DIR}"
  printf '  Environment: source %s/dev.env\n' "${HOME_DIR}"
  printf '  Stop:        Ctrl-C\n\n'

  local status=0
  wait "${DAEMON_PID}" || status=$?
  DAEMON_PID=""
  rm -f "${HOME_DIR}/daemon.pid"
  exit "${status}"
}

# ---------------------------------------------------------------------------
# Doctor
# ---------------------------------------------------------------------------

doc_ok() {
  DOCTOR_OK=$((DOCTOR_OK + 1))
  printf '[ok]   %s: %s\n' "$1" "$2"
}

doc_warn() {
  DOCTOR_WARN=$((DOCTOR_WARN + 1))
  printf '[warn] %s: %s\n' "$1" "$2"
  printf '       fix: %s\n' "$3"
}

doc_fail() {
  DOCTOR_FAIL=$((DOCTOR_FAIL + 1))
  printf '[fail] %s: %s\n' "$1" "$2"
  printf '       fix: %s\n' "$3"
}

doc_info() {
  printf '[info] %s: %s\n' "$1" "$2"
}

doctor() {
  DOCTOR_OK=0
  DOCTOR_WARN=0
  DOCTOR_FAIL=0
  local runtime_selected="" native_needed=0 docker_ok=0 python_ok=0 python_path="" python_ver=""
  local git_path="" git_ver="" git_dubious=0 git_missing=0

  printf 'ZeroDeck developer diagnostics\n'
  printf 'Repository: %s\n' "${ROOT}"
  printf 'Dev home:   %s\n' "${HOME_DIR}"
  printf '\n'

  printf 'Runtime\n'
  detect_blood_on_path
  if [[ "${BLOOD_PATH_STATE}" == "ok" ]]; then
    doc_ok "blood" "${BLOOD_VERSION} on PATH (${BLOOD_PATH_BIN})"
  elif [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
    doc_warn "blood" "found ${BLOOD_PATH_VERSION:-unknown} on PATH, need ${BLOOD_VERSION}" "run ./scripts/dev bootstrap or put Blood ${BLOOD_VERSION} on PATH"
  elif user_blood_ok; then
    doc_ok "blood" "${BLOOD_VERSION} (user-space at ${USER_BLOOD_BIN})"
  else
    doc_warn "blood" "Blood ${BLOOD_VERSION} not found on PATH" "run ./scripts/dev bootstrap"
  fi
  if [[ "${MODE}" != "native" ]]; then
    classify_docker
    case "${DOCKER_STATE}" in
      ok)
        docker_ok=1
        doc_ok "docker" "daemon reachable"
        ;;
      missing)
        doc_warn "docker" "CLI not found on PATH" "run ./scripts/dev bootstrap --docker or install Docker"
        ;;
      daemon_down)
        doc_warn "docker" "CLI found but daemon is not reachable (${DOCKER_DETAIL})" "start the Docker daemon (or rootless Docker) and retry"
        ;;
      permission_denied)
        doc_warn "docker" "permission denied on Docker socket (${DOCKER_DETAIL})" "add $(id -un) to the docker group and re-login, or use rootless Docker"
        ;;
      *)
        doc_warn "docker" "docker info failed (${DOCKER_DETAIL})" "inspect docker info output"
        ;;
    esac
  fi
  if choose_runtime; then
    runtime_selected="${RUNTIME}"
    if [[ "${RUNTIME}" == "native" ]]; then
      native_needed=1
      doc_ok "runtime" "native (Blood ${BLOOD_VERSION})"
    else
      doc_ok "runtime" "docker (${BLOOD_IMAGE})"
    fi
  else
    doc_fail "runtime" "${RUNTIME_REASON}" "${RUNTIME_NEXT:-run ./scripts/dev bootstrap}"
  fi
  if [[ "${runtime_selected}" == "docker" ]]; then
    if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
      doc_ok "blood image" "${BLOOD_IMAGE} present"
    else
      doc_warn "blood image" "${BLOOD_IMAGE} not built yet" "run ./scripts/dev setup or ./scripts/dev bootstrap --docker"
    fi
  fi

  printf '\nBuild tools\n'
  if python_path="$(command -v python3 2>/dev/null)" && [[ -n "${python_path}" ]]; then
    python_ver="$("${python_path}" --version 2>&1 | head -n 1 || true)"
    if "${python_path}" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
      python_ok=1
      doc_ok "python3" "${python_ver} (${python_path})"
    else
      doc_fail "python3" "${python_ver:-unknown} at ${python_path} (need >= 3.10)" "put Python >= 3.10 first on PATH"
    fi
  else
    doc_fail "python3" "not found on PATH (need >= 3.10 for the Python worker host)" "put Python >= 3.10 first on PATH"
  fi
  if git_path="$(command -v git 2>/dev/null)" && [[ -n "${git_path}" ]]; then
    git_ver="$("${git_path}" --version 2>/dev/null | head -n 1 || true)"
    local git_out="" git_rc=0
    set +e
    git_out="$("${git_path}" -C "${ROOT}" rev-parse --is-inside-work-tree 2>&1)"
    git_rc=$?
    set -e
    if [[ "${git_rc}" -eq 0 ]]; then
      local dirty=""
      dirty="$("${git_path}" -C "${ROOT}" status --porcelain 2>/dev/null || true)"
      if [[ -z "${dirty}" ]]; then
        doc_ok "git" "${git_ver:-git} (working tree clean)"
      else
        doc_warn "git" "${git_ver:-git} (working tree has uncommitted changes)" "commit or stash changes before cutting a release"
      fi
    elif [[ "${git_rc}" -eq 128 && "${git_out}" == *"dubious ownership"* ]]; then
      git_dubious=1
      doc_fail "git" "dubious ownership for ${ROOT} (exit 128)" "git config --global --add safe.directory ${ROOT}"
    else
      doc_warn "git" "${ROOT} is not a git checkout" "run from a git clone or ignore (dev.sh only uses git metadata for diagnostics)"
    fi
  else
    git_missing=1
    if [[ "${native_needed}" -eq 1 ]]; then
      doc_fail "git" "not found on PATH (Blood pkg fetch needs git)" "install git or use --docker"
    else
      doc_warn "git" "not found on PATH" "install git for native Blood builds and git status"
    fi
  fi
  if command -v clang >/dev/null 2>&1; then
    local clang_ver
    clang_ver="$(clang --version 2>/dev/null | sed -n '1s/[^0-9]*\([0-9][0-9]*\).*/\1/p' || true)"
    if [[ "${clang_ver}" =~ ^[0-9]+$ ]] && (( clang_ver >= 16 )); then
      doc_ok "clang" "$(clang --version 2>/dev/null | head -n 1) ($(command -v clang))"
    elif [[ "${native_needed}" -eq 1 ]]; then
      doc_fail "clang" "version ${clang_ver:-unknown} (need >= 16)" "put Clang >= 16 on PATH or use --docker"
    else
      doc_warn "clang" "version ${clang_ver:-unknown} (need >= 16 for native builds)" "put Clang >= 16 on PATH or use --docker"
    fi
  elif [[ "${native_needed}" -eq 1 ]]; then
    doc_fail "clang" "not found (need >= 16 for native builds)" "put Clang >= 16 on PATH or use --docker"
  else
    doc_warn "clang" "not found (needed for native Blood builds)" "put Clang >= 16 on PATH or use --docker"
  fi
  if command -v ld.lld >/dev/null 2>&1 || command -v lld >/dev/null 2>&1; then
    doc_ok "lld" "$(command -v ld.lld 2>/dev/null || command -v lld)"
  elif [[ "${native_needed}" -eq 1 ]]; then
    doc_fail "lld" "not found (needed for native Blood builds)" "put lld on PATH or use --docker"
  else
    doc_warn "lld" "not found (needed for native Blood builds)" "put lld on PATH or use --docker"
  fi
  if command -v xz >/dev/null 2>&1; then
    doc_ok "xz" "present ($(command -v xz))"
  elif [[ "${native_needed}" -eq 1 ]]; then
    doc_fail "xz" "not found on PATH (needed to extract the pinned Node.js tarball in native mode)" "use Docker (--docker) or a Distrobox container (the pinned images include xz-utils), or pass --no-frontend"
  else
    doc_warn "xz" "not found on PATH (needed to extract the pinned Node.js tarball in native mode)" "use Docker (--docker) or a Distrobox container (the pinned images include xz-utils), or pass --no-frontend"
  fi
  if header_present "openssl/ssl.h"; then
    doc_ok "libssl-dev" "headers present (openssl/ssl.h)"
  elif [[ "${native_needed}" -eq 1 ]]; then
    doc_fail "libssl-dev" "headers missing (openssl/ssl.h)" "provide OpenSSL development headers or use --docker"
  else
    doc_warn "libssl-dev" "headers missing (openssl/ssl.h)" "provide OpenSSL development headers for native builds or use --docker"
  fi
  if header_present "sodium.h"; then
    doc_ok "libsodium-dev" "headers present (sodium.h)"
  elif [[ "${native_needed}" -eq 1 ]]; then
    doc_fail "libsodium-dev" "headers missing (sodium.h)" "provide libsodium development headers or use --docker"
  else
    doc_warn "libsodium-dev" "headers missing (sodium.h)" "provide libsodium development headers for native builds or use --docker"
  fi
  if command -v flock >/dev/null 2>&1; then
    doc_ok "flock" "present ($(command -v flock))"
  else
    doc_warn "flock" "not found; concurrent builds may race on the Blood cache" "install util-linux (provides flock)"
  fi

  printf '\nRuntime libraries\n'
  local lib
  for lib in libssl.so.3 libcrypto.so.3 libsodium.so.23; do
    if library_present "${lib}"; then
      if [[ "${lib}" == "libsodium.so.23" ]]; then
        doc_ok "${lib}" "present (needed by zerodeckctl)"
      else
        doc_ok "${lib}" "present (needed by zerodeckd and zerodeckctl)"
      fi
    else
      if [[ "${lib}" == "libsodium.so.23" ]]; then
        doc_fail "${lib}" "not found (zerodeckctl links against it)" "provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside the container image / a Distrobox (stock SteamOS may not ship it)"
      else
        doc_fail "${lib}" "not found (zerodeckd and zerodeckctl link against it)" "provide the OpenSSL 3 runtime in the loader path (SteamOS ships libssl3) or use a container that has it"
      fi
    fi
  done

  printf '\nFrontend\n'
  if host_pnpm_ok; then
    doc_ok "host toolchain" "node $(node --version 2>/dev/null || true) / pnpm $(pnpm --version 2>/dev/null || true)"
  elif user_pnpm_ok; then
    doc_ok "user toolchain" "node v${NODE_VERSION} / pnpm ${PNPM_VERSION} at ${DATA_ROOT}"
  else
    local have_node="" have_pnpm=""
    have_node="$(node --version 2>/dev/null || true)"
    have_pnpm="$(pnpm --version 2>/dev/null || true)"
    local pin_hint="pinned Node.js ${NODE_VERSION:-26} and pnpm@${PNPM_VERSION}"
    if [[ -n "${have_node}" || -n "${have_pnpm}" ]]; then
      doc_warn "host toolchain" "node ${have_node:-missing} / pnpm ${have_pnpm:-missing} (need Node >= 26 and pnpm ${PNPM_VERSION})" "run ./scripts/dev bootstrap --native --yes to install ${pin_hint} in user space, pass --no-frontend, or use --docker / Distrobox"
    else
      doc_warn "host toolchain" "node and pnpm not found (need Node >= 26 and pnpm ${PNPM_VERSION})" "run ./scripts/dev bootstrap --native --yes to install ${pin_hint} in user space, pass --no-frontend, or use --docker / Distrobox"
    fi
  fi
  if [[ "${MODE}" != "native" ]] && command -v docker >/dev/null 2>&1 && [[ "${docker_ok}" -eq 1 ]]; then
    if docker image inspect "${FRONTEND_IMAGE}" >/dev/null 2>&1; then
      doc_ok "frontend image" "${FRONTEND_IMAGE} present"
    else
      doc_warn "frontend image" "${FRONTEND_IMAGE} not built yet (frontend build will build ~456 MB)" "run ./scripts/dev setup; pass --no-frontend or install host Node/pnpm to avoid the image"
    fi
  fi

  printf '\nPorts\n'
  if tcp_open 127.0.0.1 "${PORT}"; then
    if [[ "${PORT}" == "1337" ]]; then
      doc_warn "port" "1337 is already in use on 127.0.0.1 (Decky Loader or another zerodeckd)" "pass --port 1338 or stop the other daemon"
    else
      doc_warn "port" "${PORT} is already in use on 127.0.0.1" "stop the other process or pass --port <N>"
    fi
  else
    doc_ok "port" "${PORT} is free on 127.0.0.1"
  fi

  printf '\nSteam/QAM\n'
  local cef_marker="${HOME:-/nonexistent}/.steam/steam/.cef-enable-remote-debugging"
  if [[ -f "${cef_marker}" ]]; then
    doc_ok "steam cef marker" "present (${cef_marker})"
  else
    doc_info "steam cef marker" "absent (${cef_marker}); optional, needed for QAM"
  fi
  if tcp_open 127.0.0.1 8080; then
    doc_ok "steam cef debugger" "127.0.0.1:8080 reachable"
  else
    doc_info "steam cef debugger" "127.0.0.1:8080 not reachable (QAM needs Steam running with remote debugging)"
  fi

  printf '\nDev home\n'
  if dir_writable_problem "${ROOT}"; then
    doc_ok "workspace" "${ROOT} writable"
  else
    doc_warn "workspace" "${CHECK_DETAIL}" "use a checkout owned by your user or pass --home DIR (frontend/dist is built under the dev home when --home is set)"
  fi
  if [[ -d "${HOME_DIR}" ]]; then
    if dir_writable_problem "${HOME_DIR}"; then
      doc_ok "dev home" "${HOME_DIR} writable"
    else
      doc_fail "dev home" "${CHECK_DETAIL}" "chown -R \"$(id -u):$(id -g)\" \"${HOME_DIR}\" or pass --home DIR pointing to a writable directory"
    fi
  else
    if dir_writable_problem "${HOME_DIR}"; then
      doc_warn "dev home" "${HOME_DIR} not created yet" "run ./scripts/dev setup --home ${HOME_DIR}"
    else
      doc_fail "dev home" "${CHECK_DETAIL}" "pass --home DIR under a writable directory"
    fi
  fi
  if [[ -d "${HOME_DIR}" ]]; then
    local missing_bins=() b
    for b in zerodeckd zerodeck zerodeckctl zd; do
      if [[ ! -x "${HOME_DIR}/bin/${b}" ]]; then missing_bins+=("${b}"); fi
    done
    if [[ ${#missing_bins[@]} -eq 0 ]]; then
      doc_ok "binaries" "zerodeckd, zerodeck, zerodeckctl and zd are executable"
    else
      doc_warn "binaries" "missing or not executable: ${missing_bins[*]}" "run ./scripts/dev setup --home ${HOME_DIR}"
    fi
    if [[ -f "${HOME_DIR}/dev.env" ]]; then
      if grep -q '^export ZERODECK_READY_URL=' "${HOME_DIR}/dev.env" && grep -q '^export ZERODECK_PYTHON_BIN=' "${HOME_DIR}/dev.env"; then
        doc_ok "dev.env" "present with ZERODECK_READY_URL and ZERODECK_PYTHON_BIN"
      else
        doc_warn "dev.env" "present but missing ZERODECK_READY_URL or ZERODECK_PYTHON_BIN" "rerun ./scripts/dev setup --home ${HOME_DIR} to regenerate dev.env"
      fi
    else
      doc_warn "dev.env" "not generated yet" "run ./scripts/dev setup --home ${HOME_DIR}"
    fi
  fi
  if check_cache_writable; then
    doc_ok "blood cache" "${CACHE_HOST} writable (lock ${LOCK_PATH})"
  else
    doc_fail "blood cache" "${CHECK_DETAIL}" "$(cache_fix_hint)"
  fi
  local free_kb disk_path disk_dev extra_path extra_dev disk_label
  disk_path="${HOME_DIR}"
  disk_dev="$(path_device "${disk_path}")"
  free_kb="$(free_kb_for_path "${disk_path}")"
  if [[ -n "${free_kb}" ]]; then
    if (( free_kb < 6291456 )); then
      doc_warn "disk space" "$(awk -v kb="${free_kb}" 'BEGIN {printf "%.1f", kb / 1048576}') GiB free at ${disk_path} (warn below 6 GiB)" "free disk space or pass --no-frontend to skip the large frontend image"
    else
      doc_ok "disk space" "$(awk -v kb="${free_kb}" 'BEGIN {printf "%.1f", kb / 1048576}') GiB free at ${disk_path}"
    fi
  else
    doc_warn "disk space" "could not determine free space at ${disk_path}" "check df -h output"
  fi
  for extra_path in "${DATA_ROOT}" "${CACHE_HOST}"; do
    [[ -n "${extra_path}" ]] || continue
    [[ "${extra_path}" == "${disk_path}" ]] && continue
    extra_dev="$(path_device "${extra_path}")"
    if [[ -z "${disk_dev}" || -z "${extra_dev}" || "${extra_dev}" == "${disk_dev}" ]]; then
      continue
    fi
    if [[ "${extra_path}" == "${DATA_ROOT}" ]]; then
      disk_label="data"
    else
      disk_label="cache"
    fi
    free_kb="$(free_kb_for_path "${extra_path}")"
    if [[ -n "${free_kb}" ]]; then
      if (( free_kb < 6291456 )); then
        doc_warn "disk space ${disk_label}" "$(awk -v kb="${free_kb}" 'BEGIN {printf "%.1f", kb / 1048576}') GiB free at ${extra_path} (warn below 6 GiB)" "free disk space or pass --no-frontend to skip the large frontend image"
      else
        doc_ok "disk space ${disk_label}" "$(awk -v kb="${free_kb}" 'BEGIN {printf "%.1f", kb / 1048576}') GiB free at ${extra_path}"
      fi
    else
      doc_warn "disk space ${disk_label}" "could not determine free space at ${extra_path}" "check df -h output"
    fi
  done

  printf '\nNetwork\n'
  if command -v curl >/dev/null 2>&1; then
    doc_ok "http client" "curl ($(command -v curl))"
  elif command -v wget >/dev/null 2>&1; then
    doc_ok "http client" "wget ($(command -v wget))"
  elif [[ "${python_ok}" -eq 1 ]]; then
    doc_ok "http client" "python3 urllib fallback (${python_path})"
  else
    doc_fail "http client" "curl, wget and python3 fallback unavailable" "install curl or wget, or put python3 >= 3.10 on PATH"
  fi

  printf '\n'
  printf 'doctor: %s ok %s %s warn %s %s fail\n' "${DOCTOR_OK}" "${DOT}" "${DOCTOR_WARN}" "${DOT}" "${DOCTOR_FAIL}"
  if [[ "${DOCTOR_FAIL}" -gt 0 ]]; then
    exit 1
  fi
  exit 0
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
