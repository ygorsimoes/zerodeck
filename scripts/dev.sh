#!/usr/bin/env bash
# ZeroDeck unified contributor entrypoint.
#
# From a fresh clone: `./scripts/dev.sh` builds the daemon, CLI, controller and frontend,
# prepares a dev home (plugins, settings, data, logs, update root, dev.env and `bin/zd`),
# and runs zerodeckd on 127.0.0.1:1337.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
HOME_DIR=""
HOME_SET=0
PORT="${SERVER_PORT:-1337}"
SUBCMD="run"
MODE="${ZERODECK_DEV_RUNTIME:-auto}"
DEV_IMAGE="${ZERODECK_DEV_IMAGE:-zerodeck-dev:local}"
PNPM_VERSION="12.29.0"
BUILD_FRONTEND=1
DEMO_PLUGIN=1
CEF_CHECK=1
BUILD_ONLY=0
FORCE_REBUILD=0
CHECK_ONLY=0
FOLLOW=0
YES=0
RUNTIME=""
RUNTIME_REASON=""
CACHE_HOST=""
LOCK_FD=""
FRONTEND_DIR=""
FRONTEND_EXPECTED=0
HTTP_TOOL=""
DAEMON_PID=""
LOG_FILE=""
SUBCMD_SET=0
PORT_SET=0
MODE_SET=0

usage() {
  cat <<'EOF'
Usage:
  ./scripts/dev.sh [GLOBAL OPTIONS] [run|setup|doctor|logs|clean|check] [OPTIONS]
  ./scripts/dev.sh [run] [options]   build, prepare and run ZeroDeck locally
  ./scripts/dev.sh setup [options]   prepare toolchain, cache, binaries, frontend and dev home
  ./scripts/dev.sh doctor [options]  show an environment diagnostics report
  ./scripts/dev.sh logs [-f]         show (or follow) the dev daemon log
  ./scripts/dev.sh clean [--yes]     stop the dev daemon and remove the dev home
  ./scripts/dev.sh check             run blood check and available policy gates
  ./scripts/dev.sh --help            show this help

Global options (accepted before or after the subcommand, by every subcommand):
  --root DIR          Repository root containing workspace.blood (default: script parent)
  --home DIR          Dev home directory (default: <repo>/.dev-home)
  -h, --help          Show this help

Run/setup options:
  --port N            Loopback port for zerodeckd (default: 1337 or $SERVER_PORT; run, setup, doctor)
  --no-frontend       Skip building frontend/dist (run, setup)
  --no-demo-plugin    Do not install the ci-echo fixture into <home>/plugins (run, setup)
  --no-cef-check      Skip the Steam/CEF preflight line before launch (run, setup)
  --force-rebuild     Rebuild binaries and frontend even when up to date (run, setup)
  --rebuild           Alias for --force-rebuild (run, setup)
  --docker            Use the pinned Blood Docker image even if host Blood exists (run, setup, check, doctor)
  --native            Use host Blood matching tools/blood/toolchain.env and never start Docker (run, setup, check, doctor)

Run options:
  --build-only        Prepare everything and exit without launching zerodeckd
  --check             Legacy dev-run.sh option: run `check` instead of launching

Logs options:
  -f, --follow        Follow the daemon log

Clean options:
  -y, --yes           Do not prompt before removing the dev home

Options are validated against the selected subcommand; incompatible flags exit 2.
EOF
}

die() {
  printf 'dev: error: %s\n' "$1" >&2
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
    run|setup|doctor|logs|clean|check)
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
    --docker) MODE="docker"; MODE_SET=1; shift ;;
    --native) MODE="native"; MODE_SET=1; shift ;;
    -f|--follow) FOLLOW=1; shift ;;
    -y|--yes) YES=1; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; [[ $# -eq 0 ]] || die_usage "unexpected argument: $1" ;;
    -*) die_usage "unknown option: $1" ;;
    *) if [[ "${SUBCMD_SET}" -eq 1 ]]; then die_usage "unexpected argument: $1"; else die_usage "unknown subcommand: $1"; fi ;;
  esac
done

[[ "${PORT}" =~ ^[1-9][0-9]*$ ]] && (( PORT >= 1 && PORT <= 65535 )) \
  || die_usage "invalid port: ${PORT} (expected 1-65535)"
[[ "${PORT_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "doctor" ]] \
  || die_usage "--port is only valid for run, setup or doctor"
[[ "${BUILD_FRONTEND}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" ]] \
  || die_usage "--no-frontend is only valid for run or setup"
[[ "${DEMO_PLUGIN}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" ]] \
  || die_usage "--no-demo-plugin is only valid for run or setup"
[[ "${CEF_CHECK}" -eq 1 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" ]] \
  || die_usage "--no-cef-check is only valid for run or setup"
[[ "${FORCE_REBUILD}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" ]] \
  || die_usage "--force-rebuild/--rebuild is only valid for run or setup"
[[ "${BUILD_ONLY}" -eq 0 || "${SUBCMD}" == "run" ]] || die_usage "--build-only is only valid for run"
[[ "${CHECK_ONLY}" -eq 0 || "${SUBCMD}" == "run" ]] || die_usage "--check is only valid for run"
[[ "${FOLLOW}" -eq 0 || "${SUBCMD}" == "logs" ]] || die_usage "-f/--follow is only valid for logs"
[[ "${YES}" -eq 0 || "${SUBCMD}" == "clean" ]] || die_usage "--yes is only valid for clean"
[[ "${MODE_SET}" -eq 0 || "${SUBCMD}" == "run" || "${SUBCMD}" == "setup" || "${SUBCMD}" == "check" || "${SUBCMD}" == "doctor" ]] \
  || die_usage "--docker/--native is only valid for run, setup, check or doctor"

[[ -f "${ROOT}/workspace.blood" ]] || die "no workspace.blood under ${ROOT}" "pass --root DIR pointing at the ZeroDeck checkout"
ROOT="$(cd "${ROOT}" && pwd)"
if [[ "${HOME_SET}" -eq 0 ]]; then HOME_DIR="${ROOT}/.dev-home"; fi
case "${HOME_DIR}" in
  /*) ;;
  *) HOME_DIR="${PWD}/${HOME_DIR}" ;;
esac
HOME_DIR="$(canonical_path "${HOME_DIR}")"

TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"
[[ -f "${TOOLCHAIN_ENV}" ]] || die "missing Blood toolchain pin at ${TOOLCHAIN_ENV}" "restore tools/blood/toolchain.env"
BLOOD_VERSION="$(sed -n 's/^BLOOD_VERSION=//p' "${TOOLCHAIN_ENV}" | head -n 1)"
[[ -n "${BLOOD_VERSION}" ]] || die "BLOOD_VERSION is missing from ${TOOLCHAIN_ENV}" "set BLOOD_VERSION in tools/blood/toolchain.env"
BLOOD_IMAGE="${ZERODECK_BLOOD_IMAGE:-zerodeck-blood-dev:${BLOOD_VERSION}}"

tcp_open() {
  (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null
}

native_blood_version() {
  blood --version 2>/dev/null | head -n 1 || true
}

choose_runtime() {
  RUNTIME=""
  RUNTIME_REASON=""
  case "${MODE}" in
    native)
      if ! command -v blood >/dev/null 2>&1; then
        RUNTIME_REASON="--native requires Blood ${BLOOD_VERSION} on PATH"
        return 1
      fi
      local bv
      bv="$(native_blood_version)"
      if [[ "${bv}" != *"${BLOOD_VERSION}"* ]]; then
        RUNTIME_REASON="host blood is '${bv:-unknown}', need ${BLOOD_VERSION}"
        return 1
      fi
      RUNTIME="native"
      return 0
      ;;
    docker)
      if ! command -v docker >/dev/null 2>&1; then
        RUNTIME_REASON="--docker requires Docker"
        return 1
      fi
      if ! docker info >/dev/null 2>&1; then
        RUNTIME_REASON="cannot reach the Docker daemon"
        return 1
      fi
      RUNTIME="docker"
      return 0
      ;;
    auto)
      if command -v blood >/dev/null 2>&1; then
        local bv
        bv="$(native_blood_version)"
        if [[ "${bv}" == *"${BLOOD_VERSION}"* ]]; then
          RUNTIME="native"
          return 0
        fi
        printf 'dev: warning: host blood is "%s" (expected %s); preferring Docker\n' "${bv:-unknown}" "${BLOOD_VERSION}" >&2
      fi
      if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
        RUNTIME="docker"
        return 0
      fi
      RUNTIME_REASON="no Blood ${BLOOD_VERSION} on PATH and no reachable Docker daemon"
      return 1
      ;;
    *)
      RUNTIME_REASON="invalid runtime mode: ${MODE}"
      return 1
      ;;
  esac
}

init_cache() {
  local base cache_root
  if [[ -n "${ZERODECK_BLOOD_CACHE:-}" ]]; then
    cache_root="${ZERODECK_BLOOD_CACHE}"
  elif [[ -n "${XDG_CACHE_HOME:-}" ]]; then
    cache_root="${XDG_CACHE_HOME}/blood"
  elif [[ -n "${HOME:-}" ]]; then
    cache_root="${HOME}/.cache/blood"
  else
    die "cannot locate the Blood cache" "set ZERODECK_BLOOD_CACHE, XDG_CACHE_HOME or HOME to a directory outside the checkout"
  fi
  base="$(dirname "${cache_root}")"
  CACHE_HOST="${cache_root}"
  mkdir -p "${CACHE_HOST}" || die "cannot create Blood cache ${CACHE_HOST}" "set ZERODECK_BLOOD_CACHE to a writable directory"
  if command -v flock >/dev/null 2>&1 && [[ -z "${LOCK_FD}" ]]; then
    exec {LOCK_FD}>"${base}/zerodeck-dev.lock"
    flock -w 900 "${LOCK_FD}" || die "timed out waiting for another dev build lock" "retry once the other ./scripts/dev.sh finishes"
  elif ! command -v flock >/dev/null 2>&1; then
    printf 'dev: warning: flock is unavailable; concurrent builds may race on the Blood cache\n' >&2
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
    printf 'dev: building pinned Blood image %s from tools/blood/Dockerfile...\n' "${BLOOD_IMAGE}" >&2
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
  mkdir -p "${HOME_DIR}/bin" "${HOME_DIR}/plugins" "${HOME_DIR}/homebrew" \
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
  printf 'dev: building zerodeckd, zerodeck and zerodeckctl (%s)...\n' "${RUNTIME}"
  run_blood pkg fetch || die "blood pkg fetch failed" "check network access or seed ~/.cache/blood"
  local target_prefix="${HOME_DIR}/bin"
  if [[ "${RUNTIME}" == "docker" ]]; then target_prefix="/dev-home/bin"; fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeckd"; then
    run_blood build daemon.main -o "${target_prefix}/zerodeckd" || die "failed to build daemon.main" "run ./scripts/dev.sh check"
  fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeck"; then
    run_blood build zerodeck_cli.main -o "${target_prefix}/zerodeck" || die "failed to build zerodeck_cli.main" "run ./scripts/dev.sh check"
  fi
  if needs_blood_build "${HOME_DIR}/bin/zerodeckctl"; then
    run_blood build controller.main -o "${target_prefix}/zerodeckctl" || die "failed to build controller.main" "run ./scripts/dev.sh check"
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

prepare_frontend() {
  if [[ "${BUILD_FRONTEND}" -eq 0 ]]; then
    FRONTEND_DIR=""
    FRONTEND_EXPECTED=0
    printf 'dev: frontend build skipped (--no-frontend)\n'
    return 0
  fi
  local writable=0
  if [[ -w "${ROOT}" ]]; then writable=1; fi
  local out_dir="${ROOT}/frontend/dist"
  if [[ "${writable}" -eq 0 ]]; then out_dir="${HOME_DIR}/frontend-dist"; fi
  if ! frontend_stale "${out_dir}"; then
    FRONTEND_DIR="${out_dir}"
    FRONTEND_EXPECTED=1
    printf 'dev: frontend up to date at %s\n' "${FRONTEND_DIR}"
    return 0
  fi
  printf 'dev: building frontend (frontend/dist)...\n'
  local stage="${HOME_DIR}/frontend-src"
  if host_pnpm_ok && [[ "${writable}" -eq 1 ]]; then
    if [[ ! -d "${ROOT}/frontend/node_modules" ]]; then
      (cd "${ROOT}" && pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false) \
        || die "frontend dependency install failed" "check network access and pnpm ${PNPM_VERSION}"
    fi
    (cd "${ROOT}" && pnpm --dir frontend build) || die "frontend build failed" "run pnpm --dir frontend build manually"
    FRONTEND_DIR="${ROOT}/frontend/dist"
  else
    if host_pnpm_ok; then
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
    else
      command -v docker >/dev/null 2>&1 \
        || die "frontend build needs pnpm ${PNPM_VERSION} (with Node >= 26) or Docker" "install pnpm@${PNPM_VERSION}, or build the dev image: docker build --target dev -t ${DEV_IMAGE} ."
      if ! docker image inspect "${DEV_IMAGE}" >/dev/null 2>&1; then
        printf 'dev: building dev image %s (Node/pnpm toolchain)...\n' "${DEV_IMAGE}" >&2
        docker build --target dev --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
          -t "${DEV_IMAGE}" -f "${ROOT}/Dockerfile" "${ROOT}" \
          || die "failed to build ${DEV_IMAGE}" "install pnpm@${PNPM_VERSION} or build the image manually"
      fi
      stage_frontend_sources "${stage}"
      if ! docker run --rm --user "$(id -u):$(id -g)" -e HOME=/home/dev \
        -v "${stage}:/app" -w /app "${DEV_IMAGE}" \
        bash -lc 'pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false && pnpm --dir frontend build'; then
        rm -rf "${stage}"
        die "frontend build in Docker failed" "check network access and the ${DEV_IMAGE} image"
      fi
      rm -rf "${out_dir}"
      mkdir -p "${out_dir}"
      cp -R "${stage}/frontend/dist/." "${out_dir}/" || { rm -rf "${stage}"; die "failed to copy built frontend" "check permissions on ${out_dir}"; }
      rm -rf "${stage}"
      FRONTEND_DIR="${out_dir}"
    fi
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
  {
    printf '# Generated by scripts/dev.sh\n'
    printf 'export ZERODECK_DEV_HOME=%q\n' "${HOME_DIR}"
    printf 'export UNPRIVILEGED_PATH=%q\n' "${HOME_DIR}"
    printf 'export PRIVILEGED_PATH=%q\n' "${HOME_DIR}"
    printf 'export DECKY_USER_HOME=%q\n' "${HOME_DIR}"
    printf 'export ZERODECK_PYTHON_HOST=%q\n' "${ROOT}/hosts/python"
    printf 'export PYTHONPATH=%q\n' "${ROOT}/hosts/python"
    printf 'export ZERODECK_CONTROLLER=%q\n' "${HOME_DIR}/bin/zerodeckctl"
    printf 'export ZERODECK_UPDATE_ROOT=%q\n' "${HOME_DIR}/update-root"
    printf 'export ZERODECK_DEV_PORT=%q\n' "${PORT}"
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

prepare_all() {
  prepare_home
  if ! choose_runtime; then
    die "${RUNTIME_REASON}" "install Blood ${BLOOD_VERSION} or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker"
  fi
  init_cache
  prepare_binaries
  prepare_frontend
  prepare_demo_plugin
  write_dev_env
  write_zd_wrapper
  release_lock
}

run_check() {
  mkdir -p "${HOME_DIR}"
  if ! choose_runtime; then
    die "${RUNTIME_REASON}" "install Blood ${BLOOD_VERSION} or Docker (see docs/guides/troubleshooting.md)"
  fi
  init_cache
  ensure_blood_image
  printf 'dev: running blood check (%s)...\n' "${RUNTIME}"
  run_blood pkg fetch || die "blood pkg fetch failed" "check network access or seed ~/.cache/blood"
  run_blood check || die "blood check failed" "fix the reported diagnostics and rerun"
  local bin_prefix="${HOME_DIR}/bin"
  if [[ "${RUNTIME}" == "docker" ]]; then bin_prefix="/dev-home/bin"; fi
  mkdir -p "${HOME_DIR}/bin" || die "cannot create ${HOME_DIR}/bin" "pass --home DIR pointing to a writable directory"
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

pick_http_tool() {
  if command -v curl >/dev/null 2>&1; then
    HTTP_TOOL="curl"
  elif command -v wget >/dev/null 2>&1; then
    HTTP_TOOL="wget"
  else
    die "curl or wget is required for readiness checks" "install curl or wget and rerun"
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
  else
    if [[ -n "${header}" ]]; then
      wget -q -T 2 -O - --header="${header}" "${url}" 2>/dev/null
    else
      wget -q -T 2 -O - "${url}" 2>/dev/null
    fi
  fi
}

http_status() {
  local url="$1" code=""
  if [[ "${HTTP_TOOL}" == "curl" ]]; then
    code="$(curl -sS --max-time 2 -o /dev/null -w '%{http_code}' "${url}" 2>/dev/null || true)"
  else
    code="$(wget -q -T 2 -S -O /dev/null "${url}" 2>&1 | awk 'toupper($1) ~ /^HTTP\// {c=$2} END {print c}' || true)"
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

launch_daemon() {
  if tcp_open 127.0.0.1 "${PORT}"; then
    die "port ${PORT} on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)" "stop that process or pass --port <N>"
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
  trap 'rm -f "${HOME_DIR}/daemon.pid" 2>/dev/null || true' EXIT

  local deadline=$((SECONDS + 20)) ready=0 token="" body=""
  while (( SECONDS < deadline )); do
    if ! kill -0 "${DAEMON_PID}" 2>/dev/null; then
      wait "${DAEMON_PID}" 2>/dev/null || true
      DAEMON_PID=""
      print_last_log
      die "zerodeckd exited before becoming ready" "read ${LOG_FILE} or run ./scripts/dev.sh doctor"
    fi
    if [[ "$(http_status "http://127.0.0.1:${PORT}/healthz")" == "200" ]]; then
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
    die "zerodeckd did not become ready at http://127.0.0.1:${PORT} within 20 seconds" "inspect ${LOG_FILE} or try ./scripts/dev.sh doctor"
  fi

  local demo_status="disabled (--no-demo-plugin)"
  if [[ -d "${HOME_DIR}/plugins/ci-echo" ]]; then
    demo_status="installed at ${HOME_DIR}/plugins/ci-echo (CI Echo)"
  fi
  local frontend_status="skipped (--no-frontend)"
  if [[ -n "${FRONTEND_DIR}" ]]; then frontend_status="${FRONTEND_DIR}"; fi
  printf '\ndev: ZeroDeck is ready.\n'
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

doctor() {
  local blocking=0
  printf 'ZeroDeck developer diagnostics\n'
  printf '  Repository: %s\n' "${ROOT}"
  printf '  Dev home:   %s\n' "${HOME_DIR}"
  printf '\nRuntime\n'
  if choose_runtime; then
    if [[ "${RUNTIME}" == "native" ]]; then
      printf '  [ok]   native Blood: %s\n' "$(native_blood_version)"
    else
      printf '  [ok]   Docker runtime: %s\n' "${BLOOD_IMAGE}"
      if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
        printf '  [ok]   Blood image present (%s)\n' "${BLOOD_IMAGE}"
      else
        printf '  [warn] Blood image missing; setup will build it from tools/blood/Dockerfile\n'
      fi
    fi
  else
    printf '  [FAIL] %s\n' "${RUNTIME_REASON}"
    blocking=1
  fi
  printf '\nPrerequisites\n'
  if command -v python3 >/dev/null 2>&1; then
    local pyver
    pyver="$(python3 --version 2>&1 | head -n 1)"
    if python3 -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
      printf '  [ok]   python3: %s\n' "${pyver}"
    else
      printf '  [FAIL] python3: %s (need >= 3.10)\n' "${pyver}"
      blocking=1
    fi
  else
    printf '  [FAIL] python3 not found (need >= 3.10 for the Python worker host)\n'
    blocking=1
  fi
  if host_pnpm_ok; then
    printf '  [ok]   frontend toolchain: node %s · pnpm %s\n' "$(node --version 2>/dev/null || true)" "$(pnpm --version 2>/dev/null || true)"
  elif command -v docker >/dev/null 2>&1 && docker image inspect "${DEV_IMAGE}" >/dev/null 2>&1; then
    printf '  [ok]   frontend toolchain: Docker image %s (no matching host pnpm)\n' "${DEV_IMAGE}"
  else
    printf '  [warn] frontend toolchain: pnpm %s not found and %s image absent\n' "${PNPM_VERSION}" "${DEV_IMAGE}"
  fi
  if ldconfig -p 2>/dev/null | grep -q 'libsodium\.so\.23' \
    || find /usr/lib /lib /lib64 -name 'libsodium.so.23' -print -quit 2>/dev/null | grep -q .; then
    printf '  [ok]   libsodium.so.23 present (needed by zerodeckctl)\n'
  else
    printf '  [warn] libsodium.so.23 not found (zerodeckctl needs libsodium)\n'
  fi
  if tcp_open 127.0.0.1 "${PORT}"; then
    printf '  [warn] port %s is in use on 127.0.0.1 (Decky Loader or another zerodeckd? use --port)\n' "${PORT}"
  else
    printf '  [ok]   port %s is free on 127.0.0.1\n' "${PORT}"
  fi
  local cef_marker="${HOME:-/nonexistent}/.steam/steam/.cef-enable-remote-debugging"
  if [[ -f "${cef_marker}" ]]; then
    printf '  [ok]   Steam CEF marker present: %s\n' "${cef_marker}"
  else
    printf '  [info] Steam CEF marker absent: %s\n' "${cef_marker}"
  fi
  if tcp_open 127.0.0.1 8080; then
    printf '  [ok]   Steam CEF debugger port 127.0.0.1:8080 is reachable\n'
  else
    printf '  [info] Steam CEF debugger port 127.0.0.1:8080 is not reachable (QAM needs Steam running)\n'
  fi
  printf '\nDev home\n'
  if [[ -d "${HOME_DIR}" ]]; then
    local bins="" b plugins=0 p
    for b in zerodeckd zerodeck zerodeckctl zd; do
      if [[ -x "${HOME_DIR}/bin/${b}" ]]; then bins="${bins} ${b}"; else bins="${bins} -${b}"; fi
    done
    if [[ -d "${HOME_DIR}/plugins" ]]; then
      for p in "${HOME_DIR}/plugins"/*; do
        if [[ -e "${p}" ]]; then plugins=$((plugins + 1)); fi
      done
    fi
    printf '  [ok]   %s\n' "${HOME_DIR}"
    printf '         binaries:%s\n' "${bins}"
    printf '         plugins: %s · dev.env: %s · daemon.log: %s\n' \
      "${plugins}" \
      "$([[ -f "${HOME_DIR}/dev.env" ]] && printf present || printf missing)" \
      "$([[ -f "${HOME_DIR}/logs/daemon.log" ]] && printf present || printf missing)"
  else
    printf '  [warn] dev home not created yet (run ./scripts/dev.sh setup)\n'
  fi
  printf '\nGit\n'
  if command -v git >/dev/null 2>&1 && git -C "${ROOT}" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    local dirty
    dirty="$(git -C "${ROOT}" status --porcelain 2>/dev/null || true)"
    if [[ -z "${dirty}" ]]; then
      printf '  [ok]   working tree clean\n'
    else
      printf '  [warn] working tree has uncommitted changes\n'
    fi
  else
    printf '  [info] not a git checkout\n'
  fi
  printf '\n'
  if [[ "${blocking}" -ne 0 ]]; then
    printf 'doctor: blocking prerequisite missing (see [FAIL] above)\n'
    exit 1
  fi
  printf 'doctor: no blocking issues found.\n'
}

show_logs() {
  local log="${HOME_DIR}/logs/daemon.log"
  [[ -f "${log}" ]] || die "no dev daemon log at ${log}" "run ./scripts/dev.sh once, or check --home DIR"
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
    printf 'dev: setup complete. Run ./scripts/dev.sh to launch, or source %s/dev.env\n' "${HOME_DIR}"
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
