#!/usr/bin/env bash
# Thin POSIX-compatible bootstrap shim for ZeroDeck's Blood developer CLI (`apps/dev`).
#
# When Blood matching `tools/blood/toolchain.env` is available (on PATH, installed in user space,
# or inside the pinned Docker image), this shim builds (if missing/stale) and `exec`s the native
# `zerodeck-dev` binary. On a bare host without Blood or Docker, it handles `--help`, bare-host
# runtime diagnostics (`tools/clean-host-smoke.sh`) and user-space Blood bootstrapping via
# `scripts/lib/dev-bootstrap.sh` before handing off to `zerodeck-dev`.
set -euo pipefail

TEMP_DIRS=()
# shellcheck disable=SC2317 # Called only from the EXIT/INT/TERM/HUP traps below.
cleanup_temp_dirs() {
  local dir
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for dir in "${TEMP_DIRS[@]}"; do
      if [[ -n "${dir}" && -d "${dir}" ]]; then rm -rf "${dir}" 2>/dev/null || true; fi
    done
    TEMP_DIRS=()
  fi
}
track_temp_dir() {
  local dir="$1" existing
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for existing in "${TEMP_DIRS[@]}"; do [[ "${existing}" == "${dir}" ]] && return 0; done
  fi
  TEMP_DIRS+=("${dir}")
}
untrack_temp_dir() {
  local target="$1" dir next=()
  if [[ ${#TEMP_DIRS[@]} -gt 0 ]]; then
    for dir in "${TEMP_DIRS[@]}"; do [[ "${dir}" == "${target}" ]] || next+=("${dir}"); done
  fi
  TEMP_DIRS=("${next[@]}")
}
trap cleanup_temp_dirs EXIT
trap 'cleanup_temp_dirs; exit 130' INT
trap 'cleanup_temp_dirs; exit 143' TERM
trap 'cleanup_temp_dirs; exit 129' HUP

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
ORIG_ARGS=("$@")
HOME_DIR=""
HOME_SET=0
SUBCMD="run"
SUBCMD_SET=0
MODE="${ZERODECK_DEV_RUNTIME:-auto}"
MODE_SET=0
DOCKER_SET=0
NATIVE_SET=0
PORT="${SERVER_PORT:-1337}"
PORT_SET=0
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
DOCKER_STATE=""
DOCKER_DETAIL=""
DOCKER_PROBED=0
BLOOD_PATH_STATE=""
BLOOD_PATH_BIN=""
BLOOD_PATH_VERSION=""
USER_BLOOD_PROBED=0
USER_BLOOD_OK_STATE=0
BOOTSTRAP_NEEDS_INSTALL=0
TOOLCHAIN_MISSING=""
CHECK_PATH=""
CHECK_DETAIL=""
CACHE_HOST=""
CACHE_PARENT=""
LOCK_PATH=""
LOCK_FD=""
DOT=$'\xc2\xb7'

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
  ./scripts/dev check                fast Blood+policy subset; run `just check` for the full local gate
  ./scripts/dev --help               show this help

Entry point:
  ./scripts/dev is the canonical command backed by the Blood dev CLI (apps/dev, zerodeck-dev).
  ./scripts/dev.sh is an equivalent bootstrap alias; both accept the same arguments.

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

Utility subcommands (internal/CI helpers):
  sha256 FILE         Print the lowercase SHA-256 hex digest of FILE
  http-get URL        Loopback HTTP/1.1 GET probe (--header K:V, --status)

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
  if [[ $# -ge 2 && -n "$2" ]]; then printf '  next: %s\n' "$2" >&2; fi
  if [[ "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]]; then
    printf '  hint: run ./scripts/dev doctor for a full diagnostics report\n' >&2
  fi
  exit 1
}

bootstrap_die() {
  printf 'bootstrap: error: %s\n' "$1" >&2
  if [[ $# -ge 2 && -n "$2" ]]; then printf '  next: %s\n' "$2" >&2; fi
  exit 1
}

die_usage() {
  printf 'dev: error: %s\n\n' "$1" >&2
  usage >&2
  exit 2
}

need_value() { [[ $# -ge 2 && -n "$2" ]] || die_usage "$1 requires a value"; }

canonical_path() {
  if command -v realpath >/dev/null 2>&1; then realpath -m -- "$1"
  elif command -v readlink >/dev/null 2>&1; then readlink -m -- "$1"
  else printf '%s\n' "$1"; fi
}

# Fast-path argument scan (full validation also lives in apps/dev/args.blood).
while [[ $# -gt 0 ]]; do
  case "$1" in
    run|setup|bootstrap|doctor|logs|clean|check|sha256|http-get)
      if [[ "${SUBCMD_SET}" -eq 1 ]]; then die_usage "unexpected argument: $1"; fi
      SUBCMD="$1"; SUBCMD_SET=1; shift
      if [[ "${SUBCMD}" == "sha256" || "${SUBCMD}" == "http-get" ]]; then break; fi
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
    --no-color) NO_COLOR=1; export NO_COLOR; shift ;;
    --color) shift ;;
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
if [[ ! "${PORT}" =~ ^[1-9][0-9]*$ ]] || (( PORT < 1 || PORT > 65535 )); then
  die_usage "invalid port: ${PORT} (expected 1-65535)"
fi
[[ "${PORT_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" || "${SUBCMD}" == "doctor" ]] || die_usage "--port is only valid for run, setup or doctor (and bootstrap)"
[[ "${BUILD_FRONTEND}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--no-frontend is only valid for run or setup (and bootstrap)"
[[ "${DEMO_PLUGIN}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--no-demo-plugin is only valid for run or setup (and bootstrap)"
[[ "${CEF_CHECK}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--no-cef-check is only valid for run or setup (and bootstrap)"
[[ "${FORCE_REBUILD}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--force-rebuild/--rebuild is only valid for run or setup (and bootstrap)"
[[ "${BUILD_ONLY}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--build-only is only valid for run (and bootstrap)"
[[ "${CHECK_ONLY}" -eq 0 || "${SUBCMD}" == "run" ]] || die_usage "--check is only valid for run"
[[ "${FOLLOW}" -eq 0 || "${SUBCMD}" == "logs" ]] || die_usage "-f/--follow is only valid for logs"
[[ "${YES}" -eq 0 || "${SUBCMD}" == "clean" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--yes is only valid for clean (and bootstrap)"
[[ "${MODE_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "check" || "${SUBCMD}" == "doctor" || "${SUBCMD}" == "bootstrap" ]] || die_usage "--docker/--native is only valid for run, setup, check or doctor (and bootstrap)"

[[ -f "${ROOT}/workspace.blood" ]] || die "no workspace.blood under ${ROOT}" "pass --root DIR pointing at the ZeroDeck checkout"
ROOT="$(cd "${ROOT}" && pwd)"

# Pin resolution (enforced by zerodeck-release pin check).
PNPM_VERSION="$(sed -n 's/.*"packageManager"[[:space:]]*:[[:space:]]*"pnpm@\([^"]*\)".*/\1/p' "${ROOT}/package.json" 2>/dev/null | head -n 1)"
[[ -n "${PNPM_VERSION}" ]] || die "cannot resolve the pnpm version from ${ROOT}/package.json" "keep packageManager set to pnpm@<version> in package.json"
TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"
[[ -f "${TOOLCHAIN_ENV}" ]] || die "missing Blood toolchain pin at ${TOOLCHAIN_ENV}" "restore tools/blood/toolchain.env"
BLOOD_VERSION="$(sed -n 's/^BLOOD_VERSION=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
BLOOD_SHA256_AMD64="$(sed -n 's/^BLOOD_SHA256_AMD64=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
BLOOD_SHA256_ARM64="$(sed -n 's/^BLOOD_SHA256_ARM64=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
[[ -n "${BLOOD_VERSION}" ]] || die "BLOOD_VERSION is missing from ${TOOLCHAIN_ENV}" "set BLOOD_VERSION in tools/blood/toolchain.env"
BLOOD_IMAGE="${ZERODECK_BLOOD_IMAGE:-zerodeck-blood-dev:${BLOOD_VERSION}}"

NODE_VERSION=""
NODE_SHA256_AMD64=""
NODE_SHA256_ARM64=""
PNPM_SHA256=""
NODE_TOOLCHAIN_ENV="${ROOT}/tools/node-toolchain.env"
if [[ -f "${NODE_TOOLCHAIN_ENV}" ]]; then
  NODE_VERSION="$(sed -n 's/^NODE_VERSION=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  NODE_SHA256_AMD64="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  NODE_SHA256_ARM64="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
  PNPM_SHA256="$(sed -n 's/^PNPM_SHA256=//p' "${NODE_TOOLCHAIN_ENV}" | head -n 1)"
fi

if [[ -z "${XDG_DATA_HOME:-}" && -z "${HOME:-}" ]]; then
  die "cannot resolve the user-space data directory: HOME is unset and XDG_DATA_HOME is empty" "set HOME or XDG_DATA_HOME, or pass --home DIR"
fi
XDG_DATA_HOME_EFF="${XDG_DATA_HOME:-${HOME:-}/.local/share}"
DATA_ROOT="$(canonical_path "${XDG_DATA_HOME_EFF}/zerodeck")"
USER_BLOOD_BIN="${DATA_ROOT}/bin/blood"
USER_BLOOD_STORE="${DATA_ROOT}/std-store"
USER_NODE_DIR="${DATA_ROOT}/node/node-v${NODE_VERSION}"
USER_PNPM_PREFIX="${DATA_ROOT}/pnpm"
if [[ "${HOME_SET}" -eq 0 ]]; then
  if [[ -w "${ROOT}" ]]; then
    HOME_DIR="${ROOT}/.dev-home"
  else
    HOME_DIR="${XDG_STATE_HOME:-${HOME:-}/.local/state}/zerodeck/workspaces/dev/dev-home"
  fi
fi
HOME_DIR="$(canonical_path "${HOME_DIR}")"

# --- Minimal bootstrap helpers (used by untouched scripts/lib/dev-bootstrap.sh) ---------------

version_token_from_line() { local l="$1"; l="${l#"blood "}"; printf '%s' "${l%% *}"; }
detect_blood_on_path() {
  BLOOD_PATH_STATE="missing"; BLOOD_PATH_BIN=""; BLOOD_PATH_VERSION=""
  if command -v blood >/dev/null 2>&1; then
    BLOOD_PATH_BIN="$(command -v blood)"
    BLOOD_PATH_VERSION="$(version_token_from_line "$("${BLOOD_PATH_BIN}" --version 2>/dev/null | head -n 1 || true)")"
    if [[ "${BLOOD_PATH_VERSION}" == "${BLOOD_VERSION}" ]]; then BLOOD_PATH_STATE="ok"; else BLOOD_PATH_STATE="mismatch"; fi
  fi
}
user_blood_ok() {
  if [[ "${USER_BLOOD_PROBED:-0}" -eq 1 ]]; then [[ "${USER_BLOOD_OK_STATE:-0}" -eq 1 ]]; return; fi
  USER_BLOOD_PROBED=1; USER_BLOOD_OK_STATE=0
  if [[ -x "${USER_BLOOD_BIN}" && -d "${USER_BLOOD_STORE}" ]]; then
    local v
    v="$(version_token_from_line "$(BLOOD_STD_STORE="${USER_BLOOD_STORE}" "${USER_BLOOD_BIN}" --version 2>/dev/null | head -n 1 || true)")"
    if [[ "${v}" == "${BLOOD_VERSION}" ]]; then USER_BLOOD_OK_STATE=1; return 0; fi
  fi
  return 1
}
activate_user_blood() {
  export BLOOD_STD_STORE="${USER_BLOOD_STORE}"
  case ":${PATH}:" in *":${DATA_ROOT}/bin:"*) ;; *) export PATH="${DATA_ROOT}/bin:${PATH}" ;; esac
}
classify_docker() {
  if [[ "${DOCKER_PROBED}" -eq 1 ]]; then return 0; fi
  DOCKER_PROBED=1; DOCKER_STATE="error"; DOCKER_DETAIL=""
  if ! command -v docker >/dev/null 2>&1; then DOCKER_STATE="missing"; DOCKER_DETAIL="docker CLI not found on PATH"; return 0; fi
  local out="" rc=0
  set +e; out="$(docker info 2>&1)"; rc=$?; set -e
  if [[ "${rc}" -eq 0 ]]; then DOCKER_STATE="ok"; return 0; fi
  DOCKER_DETAIL="$(printf '%s\n' "${out}" | head -n 1 || true)"
  case "${out}" in *[Pp][Ee][Rr][Mm][Ii][Ss][Ss][Ii][Oo][Nn]*[Dd][Ee][Nn][Ii][Ee][Dd]*|*[Dd][Ee][Nn][Ii][Ee][Dd]*) DOCKER_STATE="permission_denied" ;; *) DOCKER_STATE="daemon_down" ;; esac
}
docker_failure_reason() {
  case "${DOCKER_STATE}" in
    missing) RUNTIME_REASON="docker CLI not found on PATH"; RUNTIME_NEXT="install Docker or run ./scripts/dev bootstrap" ;;
    daemon_down) RUNTIME_REASON="docker CLI found but the daemon is not reachable (${DOCKER_DETAIL})"; RUNTIME_NEXT="start the Docker daemon (or rootless Docker) and retry" ;;
    permission_denied) RUNTIME_REASON="docker socket permission denied for $(id -un) (${DOCKER_DETAIL})"; RUNTIME_NEXT="add $(id -un) to the docker group and re-login, or use rootless Docker" ;;
    *) RUNTIME_REASON="docker info failed (${DOCKER_DETAIL})"; RUNTIME_NEXT="check docker info output and retry" ;;
  esac
}
header_present() {
  local rel="$1" dir inc
  for dir in /usr/include /usr/local/include /usr/include/*-linux-gnu; do
    [[ -f "${dir}/${rel}" ]] && return 0
  done
  if command -v pkg-config >/dev/null 2>&1; then
    for pkg in openssl libsodium; do
      inc="$(pkg-config --variable=includedir "${pkg}" 2>/dev/null || true)"
      [[ -n "${inc}" && -f "${inc}/${rel}" ]] && return 0
    done
  fi
  return 1
}
library_present() {
  local lib="$1"
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import ctypes,sys; ctypes.CDLL(sys.argv[1])' "${lib}" >/dev/null 2>&1 && return 0 || return 1
  fi
  [[ -n "$(find /lib /usr/lib /lib64 /usr/lib64 /usr/local/lib -maxdepth 4 -name "${lib}" -print -quit 2>/dev/null || true)" ]]
}
check_bootstrap_toolchain() {
  TOOLCHAIN_MISSING=""
  local missing=() cv=""
  if command -v clang >/dev/null 2>&1; then
    cv="$(clang --version 2>/dev/null | head -n 1 | sed -n '1s/[^0-9]*\([0-9][0-9]*\).*/\1/p' || true)"
    [[ "${cv}" =~ ^[0-9]+$ ]] && (( cv >= 16 )) || missing+=("clang >= 16")
  else missing+=("clang >= 16"); fi
  command -v ld.lld >/dev/null 2>&1 || command -v lld >/dev/null 2>&1 || missing+=("lld")
  header_present "openssl/ssl.h" || missing+=("libssl-dev headers (openssl/ssl.h)")
  header_present "sodium.h" || missing+=("libsodium-dev headers (sodium.h)")
  if [[ ${#missing[@]} -gt 0 ]]; then TOOLCHAIN_MISSING="$(IFS=', '; printf '%s' "${missing[*]}")"; return 1; fi
  return 0
}
free_kb_for_path() {
  local ex="$1" p
  while [[ ! -e "${ex}" ]]; do p="$(dirname "${ex}")"; [[ "${p}" == "${ex}" ]] && break; ex="${p}"; done
  df -Pk "${ex}" 2>/dev/null | awk 'NR==2 {print $4}' || true
}
ensure_free_space() {
  local have; have="$(free_kb_for_path "$1")"
  if [[ "${have}" =~ ^[0-9]+$ ]] && (( have < $2 )); then
    die "not enough free disk space for $3" "free disk space or point XDG_DATA_HOME/XDG_CACHE_HOME at a larger filesystem"
  fi
}
rotate_directory() {
  local staged="$1" target="$2" backup="${2}.old" had=0
  rm -rf "${backup}" || return 1
  if [[ -e "${target}" || -L "${target}" ]]; then mv "${target}" "${backup}" || return 1; had=1; fi
  if ! mv "${staged}" "${target}"; then
    if [[ "${had}" -eq 1 ]]; then
      mv "${backup}" "${target}" 2>/dev/null || true
    fi
    return 1
  fi
  rm -rf "${backup}" 2>/dev/null || true
}
tar_verbose_has_unsafe_links() {
  printf '%s\n' "$1" | awk '
    { line=$0; for(i=0;i<5;i++) sub(/^[^ ]+ +/,"",line);
      if (index(line," -> ")>0) { t=substr(line,index(line," -> ")+4) }
      else if (index(line," link to ")>0) { t=substr(line,index(line," link to ")+9) }
      else next;
      if (t ~ /^\// || t ~ /(^|\/)\.\.(\/|$)/) f=1 }
    END { exit(f?0:1) }'
}
host_pnpm_ok() {
  local nv pv m
  nv="$(node --version 2>/dev/null || true)"; pv="$(pnpm --version 2>/dev/null || true)"
  m="${nv#v}"; m="${m%%.*}"
  [[ "${m}" =~ ^[0-9]+$ ]] && (( m >= 26 )) && [[ "${pv}" == "${PNPM_VERSION}" ]]
}
user_pnpm_ok() {
  [[ -x "${USER_NODE_DIR}/bin/node" && -x "${USER_PNPM_PREFIX}/bin/pnpm" ]] || return 1
  [[ "$("${USER_NODE_DIR}/bin/node" --version 2>/dev/null || true)" == "v${NODE_VERSION}" ]] \
    && [[ "$(PATH="${USER_NODE_DIR}/bin:${PATH}" "${USER_PNPM_PREFIX}/bin/pnpm" --version 2>/dev/null || true)" == "${PNPM_VERSION}" ]]
}
activate_user_frontend_toolchain() {
  export PATH="${USER_NODE_DIR}/bin:${USER_PNPM_PREFIX}/bin:${PATH}"
}

# --- Build & exec the Blood dev CLI (`apps/dev`, `zerodeck-dev`) -----------------------------

dev_cli_stale() {
  local bin="$1" f
  [[ -x "${bin}" ]] || return 0
  for f in "${ROOT}/apps/dev"/*.blood "${ROOT}/packages/platform/hash/hash.blood" \
    "${ROOT}/workspace.blood" "${ROOT}/package.lock" "${TOOLCHAIN_ENV}"; do
    [[ -f "${f}" && "${f}" -nt "${bin}" ]] && return 0
  done
  return 1
}

try_exec_blood_dev_cli() {
  if declare -F release_lock >/dev/null 2>&1; then release_lock; fi
  export ZERODECK_DEV_ROOT="${ROOT}"
  if [[ -n "${ZERODECK_DEV_BIN:-}" && -x "${ZERODECK_DEV_BIN}" ]]; then
    exec "${ZERODECK_DEV_BIN}" "${ORIG_ARGS[@]}"
  fi
  local cache_bin="${XDG_CACHE_HOME:-${HOME:-}/.cache}/zerodeck/dev/zerodeck-dev"
  if [[ "${BLOOD_PATH_STATE}" == "ok" ]] || user_blood_ok; then
    [[ "${BLOOD_PATH_STATE}" == "ok" ]] || activate_user_blood
    if dev_cli_stale "${cache_bin}"; then
      mkdir -p "$(dirname "${cache_bin}")"
      (cd "${ROOT}" && BLOOD_OFFLINE=1 blood build dev.main -o "${cache_bin}" >/dev/null 2>&1) \
        || (cd "${ROOT}" && blood pkg fetch >/dev/null 2>&1 && blood build dev.main -o "${cache_bin}" >/dev/null 2>&1) \
        || return 1
    fi
    exec "${cache_bin}" "${ORIG_ARGS[@]}"
  fi
  return 1
}

# Minimal bare-host doctor fallback (used only when no Blood binary exists yet, e.g. clean-host-smoke).
bare_host_doctor() {
  local ok=0 warn=0 fail=0
  printf 'ZeroDeck developer diagnostics (bootstrap fallback)\nRepository: %s\nDev home:   %s\n\nRuntime\n' "${ROOT}" "${HOME_DIR}"
  if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
    warn=$((warn + 1)); printf '[warn] blood: found %s on PATH, need %s\n       fix: run ./scripts/dev bootstrap\n' "${BLOOD_PATH_VERSION:-unknown}" "${BLOOD_VERSION}"
  else
    warn=$((warn + 1)); printf '[warn] blood: Blood %s not found on PATH\n       fix: run ./scripts/dev bootstrap\n' "${BLOOD_VERSION}"
  fi
  classify_docker
  if [[ "${DOCKER_STATE}" == "ok" ]]; then ok=$((ok + 1)); printf '[ok]   docker: daemon reachable\n'
  else warn=$((warn + 1)); printf '[warn] docker: %s\n       fix: install Docker and start its daemon, or use a native toolchain\n' "${DOCKER_DETAIL}"; fi
  fail=$((fail + 1)); printf '[fail] runtime: Blood %s not found and Docker unavailable\n       fix: run ./scripts/dev bootstrap\n' "${BLOOD_VERSION}"
  printf '\nBuild tools\n'
  for pair in "libssl-dev:openssl/ssl.h" "libsodium-dev:sodium.h"; do
    local p="${pair%%:*}" h="${pair#*:}"
    if header_present "${h}"; then ok=$((ok + 1)); printf '[ok]   %s: headers present (%s)\n' "${p}" "${h}"
    else warn=$((warn + 1)); printf '[warn] %s: headers missing (%s)\n       fix: provide development headers or use a Docker/Distrobox container\n' "${p}" "${h}"; fi
  done
  printf '\nRuntime libraries\n'
  for lib in libssl.so.3 libcrypto.so.3 libsodium.so.23; do
    if library_present "${lib}"; then ok=$((ok + 1)); printf '[ok]   %s: present\n' "${lib}"
    elif [[ "${lib}" == "libsodium.so.23" ]]; then
      fail=$((fail + 1)); printf '[fail] libsodium.so.23: not found (zerodeckctl links against it)\n       fix: provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside the container image / a Distrobox (stock SteamOS may not ship it)\n'
    else
      fail=$((fail + 1)); printf '[fail] %s: not found\n       fix: provide OpenSSL 3 in the loader path\n' "${lib}"
    fi
  done
  printf '\nFrontend\n[warn] host toolchain: not probed (bootstrap fallback)\n'
  warn=$((warn + 1))
  printf '\ndoctor: %s ok %s %s warn %s %s fail\n' "${ok}" "${DOT}" "${warn}" "${DOT}" "${fail}"
  exit 1
}

# Avoid probing `blood --version` in the shim when a ready zerodeck-dev binary already exists
# (except for `bootstrap`, which may need to install user-space Blood/Node/pnpm first).
CACHE_DEV_BIN="${XDG_CACHE_HOME:-${HOME:-}/.cache}/zerodeck/dev/zerodeck-dev"
if [[ "${SUBCMD}" != "bootstrap" ]]; then
  if [[ -n "${ZERODECK_DEV_BIN:-}" && -x "${ZERODECK_DEV_BIN}" ]]; then
    export ZERODECK_DEV_ROOT="${ROOT}"
    exec "${ZERODECK_DEV_BIN}" "${ORIG_ARGS[@]}"
  fi
  if ! dev_cli_stale "${CACHE_DEV_BIN}"; then
    export ZERODECK_DEV_ROOT="${ROOT}"
    exec "${CACHE_DEV_BIN}" "${ORIG_ARGS[@]}"
  fi
fi

detect_blood_on_path
if [[ "${MODE}" != "docker" && "${SUBCMD}" != "bootstrap" ]] && try_exec_blood_dev_cli; then
  exit 0
fi

# shellcheck source=lib/dev-bootstrap.sh
. "${SCRIPT_DIR}/lib/dev-bootstrap.sh"

case "${SUBCMD}" in
  doctor)
    bare_host_doctor
    ;;
  bootstrap)
    PYTHON_BIN="${PYTHON_BIN:-python3}"
    bootstrap_resolve_runtime
    if [[ "${BOOTSTRAP_NEEDS_INSTALL}" -eq 1 ]]; then
      bootstrap_install_user_blood
    fi
    if [[ "${RUNTIME}" == "native" && "${BUILD_FRONTEND}" -eq 1 ]] && ! host_pnpm_ok && ! user_pnpm_ok; then
      init_cache
      install_user_frontend_toolchain
      release_lock
    fi
    if [[ "${RUNTIME}" == "docker" ]]; then
      if [[ -n "${ZERODECK_DEV_BIN:-}" && -x "${ZERODECK_DEV_BIN}" ]]; then
        export ZERODECK_DEV_ROOT="${ROOT}"
        exec "${ZERODECK_DEV_BIN}" "${ORIG_ARGS[@]}"
      fi
      if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
        mkdir -p "$(dirname "${CACHE_DEV_BIN}")"
        if dev_cli_stale "${CACHE_DEV_BIN}"; then
          docker run --rm --user "$(id -u):$(id -g)" \
            -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
            -v "${ROOT}:/workspace" -v "$(dirname "${CACHE_DEV_BIN}"):/out" \
            -v "${XDG_CACHE_HOME:-${HOME:-}/.cache}/blood:/home/dev/.cache/blood" \
            -w /workspace "${BLOOD_IMAGE}" blood build dev.main -o /out/zerodeck-dev >/dev/null 2>&1 \
            || die "failed to build zerodeck-dev in ${BLOOD_IMAGE}" "run ./scripts/dev doctor"
        fi
        export ZERODECK_DEV_ROOT="${ROOT}"
        exec "${CACHE_DEV_BIN}" "${ORIG_ARGS[@]}"
      fi
      die "Blood image ${BLOOD_IMAGE} is not built yet" "build the pinned images with just setup (or: docker build -t ${BLOOD_IMAGE} -f tools/blood/Dockerfile tools/blood)"
    fi
    if try_exec_blood_dev_cli; then exit 0; fi
    die "Blood ${BLOOD_VERSION} is installed but zerodeck-dev could not be built" "run ./scripts/dev check"
    ;;
  *)
    if [[ "${MODE}" == "docker" ]]; then
      classify_docker
      if [[ "${DOCKER_STATE}" != "ok" ]]; then
        docker_failure_reason
        die "${RUNTIME_REASON}" "${RUNTIME_NEXT}"
      fi
      if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
        mkdir -p "$(dirname "${CACHE_DEV_BIN}")"
        if dev_cli_stale "${CACHE_DEV_BIN}"; then
          docker run --rm --user "$(id -u):$(id -g)" \
            -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
            -v "${ROOT}:/workspace" -v "$(dirname "${CACHE_DEV_BIN}"):/out" \
            -v "${XDG_CACHE_HOME:-${HOME:-}/.cache}/blood:/home/dev/.cache/blood" \
            -w /workspace "${BLOOD_IMAGE}" blood build dev.main -o /out/zerodeck-dev >/dev/null 2>&1 \
            || die "failed to build zerodeck-dev in ${BLOOD_IMAGE}" "run ./scripts/dev doctor"
        fi
        export ZERODECK_DEV_ROOT="${ROOT}"
        exec "${CACHE_DEV_BIN}" "${ORIG_ARGS[@]}"
      fi
      die "Blood image ${BLOOD_IMAGE} is not built yet" "build the pinned images with just setup (or: docker build -t ${BLOOD_IMAGE} -f tools/blood/Dockerfile tools/blood)"
    fi
    if [[ "${MODE}" == "native" ]]; then
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        die "host Blood is ${BLOOD_PATH_VERSION:-unknown}, need ${BLOOD_VERSION}" "run ./scripts/dev bootstrap (installs user-space Blood ${BLOOD_VERSION}) or put Blood ${BLOOD_VERSION} on PATH"
      fi
      die "Blood ${BLOOD_VERSION} not found on PATH" "run ./scripts/dev bootstrap (installs user-space Blood ${BLOOD_VERSION}) or put Blood ${BLOOD_VERSION} on PATH"
    fi
    classify_docker
    if [[ "${DOCKER_STATE}" == "ok" ]]; then
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        printf 'dev: warning: host Blood is %s; need %s\n' "${BLOOD_PATH_VERSION:-unknown}" "${BLOOD_VERSION}" >&2
      fi
      if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
        mkdir -p "$(dirname "${CACHE_DEV_BIN}")"
        if dev_cli_stale "${CACHE_DEV_BIN}"; then
          docker run --rm --user "$(id -u):$(id -g)" \
            -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
            -v "${ROOT}:/workspace" -v "$(dirname "${CACHE_DEV_BIN}"):/out" \
            -v "${XDG_CACHE_HOME:-${HOME:-}/.cache}/blood:/home/dev/.cache/blood" \
            -w /workspace "${BLOOD_IMAGE}" blood build dev.main -o /out/zerodeck-dev >/dev/null 2>&1 \
            || die "failed to build zerodeck-dev in ${BLOOD_IMAGE}" "run ./scripts/dev doctor"
        fi
        export ZERODECK_DEV_ROOT="${ROOT}"
        exec "${CACHE_DEV_BIN}" "${ORIG_ARGS[@]}"
      fi
      if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
        die "host Blood is ${BLOOD_PATH_VERSION:-unknown}, need ${BLOOD_VERSION}; Docker image ${BLOOD_IMAGE} is not built yet" "build the pinned images with just setup (or: docker build -t ${BLOOD_IMAGE} -f tools/blood/Dockerfile tools/blood) or install Blood ${BLOOD_VERSION}"
      fi
      die "no Blood ${BLOOD_VERSION} on PATH and Docker image ${BLOOD_IMAGE} is not built yet" "build the pinned images with just setup (or: docker build -t ${BLOOD_IMAGE} -f tools/blood/Dockerfile tools/blood) or install Blood ${BLOOD_VERSION}"
    fi
    if [[ "${BLOOD_PATH_STATE}" == "mismatch" ]]; then
      die "host Blood is ${BLOOD_PATH_VERSION:-unknown}, need ${BLOOD_VERSION}; Docker unavailable (${DOCKER_DETAIL})" "run ./scripts/dev bootstrap to install a runtime (or install Blood ${BLOOD_VERSION} / Docker)"
    fi
    die "no Blood ${BLOOD_VERSION} on PATH; Docker unavailable (${DOCKER_DETAIL})" "run ./scripts/dev bootstrap to install a runtime (or install Blood ${BLOOD_VERSION} / Docker)"
    ;;
esac
