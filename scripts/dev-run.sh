#!/usr/bin/env bash
# Run ZeroDeck locally on a Steam Deck (or any Linux host) with one command.
#
# Detects the host, uses Blood from PATH or the pinned tools/blood Docker image, builds the
# daemon and CLI into the dev home, then runs zerodeckd in the foreground on 127.0.0.1.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
HOME_DIR=""
HOME_SET=0
PORT="${SERVER_PORT:-1337}"
BUILD_ONLY=0
CHECK_ONLY=0
MODE="auto" # auto | native | docker
BLOOD_IMAGE="${ZERODECK_BLOOD_IMAGE:-zerodeck-blood-dev:0.0.24}"
DAEMON_PID=""

usage() {
  cat <<'EOF'
usage: ./scripts/dev-run.sh [options]

Build and run ZeroDeck locally on 127.0.0.1:1337 (no root required).

  --home DIR      Dev home for plugins, settings and binaries (default: ./.dev-home)
  --root DIR      Repository root containing workspace.blood (default: script's parent)
  --port N        Loopback port for zerodeckd (default: 1337 or $SERVER_PORT)
  --build-only    Build the daemon and CLI, then exit
  --check         Run `blood check` and `blood test --engine native`, then exit
  --docker        Use the pinned Blood container even if Blood is installed
  --native        Use host Blood; never start Docker
  -h, --help      Show this message

Examples:
  ./scripts/dev-run.sh                 # build and run on http://127.0.0.1:1337
  ./scripts/dev-run.sh --check         # typecheck + native tests
  ./scripts/dev-run.sh --port 1338 --home /tmp/zd-dev
EOF
}

die() {
  printf 'dev-run: error: %s\n' "$1" >&2
  if [[ $# -ge 2 && -n "$2" ]]; then
    printf '  next: %s\n' "$2" >&2
  fi
  exit 1
}

need_value() {
  [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value" "run --help to see usage"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --home) need_value "$@"; HOME_DIR="$2"; HOME_SET=1; shift 2 ;;
    --root) need_value "$@"; ROOT="$2"; shift 2 ;;
    --port) need_value "$@"; PORT="$2"; shift 2 ;;
    --build-only) BUILD_ONLY=1; shift ;;
    --check) CHECK_ONLY=1; shift ;;
    --docker) MODE="docker"; shift ;;
    --native) MODE="native"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1" "run --help to see supported options" ;;
  esac
done

[[ -f "${ROOT}/workspace.blood" ]] || die "no workspace.blood under ${ROOT}" "pass --root DIR pointing at the ZeroDeck checkout"
if [[ ! "${PORT}" =~ ^[1-9][0-9]*$ ]] || (( PORT < 1 || PORT > 65535 )); then
  die "invalid port: ${PORT}" "pass --port between 1 and 65535"
fi
ROOT="$(cd "${ROOT}" && pwd)"
[[ -w "${ROOT}" ]] || die "checkout ${ROOT} is not writable" "run as its owner or pass --root DIR pointing at a writable checkout"
if [[ "${HOME_SET}" -eq 0 ]]; then HOME_DIR="${ROOT}/.dev-home"; fi
mkdir -p "${HOME_DIR}/bin" "${HOME_DIR}/plugins" "${HOME_DIR}/settings" "${HOME_DIR}/logs" "${HOME_DIR}/data" \
  || die "cannot create dev home ${HOME_DIR}" "pass --home DIR pointing to a writable directory"
HOME_DIR="$(cd "${HOME_DIR}" && pwd)"

detect_env() {
  if [[ -n "${ZERODECK_IN_CONTAINER:-}" || -f /.dockerenv || -f /run/.containerenv ]]; then
    echo "container"
  elif [[ -r /etc/os-release ]]; then
    local id name version
    id="$(. /etc/os-release; printf '%s' "${ID:-unknown}")"
    name="$(. /etc/os-release; printf '%s' "${NAME:-Linux}")"
    version="$(. /etc/os-release; printf '%s' "${VERSION:-}")"
    if [[ "${id}" == "steamos" ]]; then
      if [[ -n "${version}" ]]; then echo "SteamOS ${version}"; else echo "SteamOS"; fi
    else
      echo "${name}"
    fi
  else
    echo "Linux"
  fi
}
ENV_LABEL="$(detect_env)"

if [[ "${MODE}" == "auto" ]]; then
  if command -v blood >/dev/null 2>&1; then
    MODE="native"
  elif command -v docker >/dev/null 2>&1; then
    MODE="docker"
  else
    die "no Blood toolchain or Docker found" "install Blood 0.0.24 or Docker (see tools/blood/README.md), then rerun"
  fi
fi

if [[ "${MODE}" == "native" ]]; then
  command -v blood >/dev/null 2>&1 || die "--native requires blood in PATH" "install Blood 0.0.24 or drop --native to use Docker"
  BIN_DIR="${HOME_DIR}/bin"
  run_blood() { (cd "${ROOT}" && blood "$@"); }
else
  command -v docker >/dev/null 2>&1 || die "--docker requires Docker" "install Docker or pass --native with Blood on PATH"
  docker info >/dev/null 2>&1 || die "cannot reach the Docker daemon" "start Docker, or install Blood 0.0.24 and pass --native"
  if ! docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
    printf 'dev-run: building pinned Blood image %s from tools/blood/Dockerfile...\n' "${BLOOD_IMAGE}" >&2
    docker build -t "${BLOOD_IMAGE}" -f "${ROOT}/tools/blood/Dockerfile" "${ROOT}/tools/blood" \
      || die "failed to build Blood image ${BLOOD_IMAGE}" "check network access and tools/blood/Dockerfile, then rerun"
  fi
  # Reuse an existing host cache; never mount a missing path because Docker would create it as root.
  # Keep the fallback outside the checkout, matching CONTRIBUTING.md and tools/blood/README.md.
  if [[ -n "${HOME:-}" && -d "${HOME}/.cache/blood" ]]; then
    CACHE_HOST="${HOME}/.cache/blood"
  else
    if [[ -n "${XDG_CACHE_HOME:-}" ]]; then
      cache_root="${XDG_CACHE_HOME}"
    elif [[ -n "${HOME:-}" ]]; then
      cache_root="${HOME}/.cache"
    else
      die "cannot locate the Blood cache" "set HOME or XDG_CACHE_HOME to a cache directory outside the checkout"
    fi
    CACHE_HOST="${cache_root}/zerodeck-blood"
    mkdir -p "${CACHE_HOST}" || die "cannot create Blood cache in ${CACHE_HOST}" "set HOME or XDG_CACHE_HOME to a writable directory"
  fi
  BIN_DIR="/dev-home/bin"
  run_blood() {
    (cd "${ROOT}" && docker run --rm --user "$(id -u):$(id -g)" \
      -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
      -v "${ROOT}:/workspace" -v "${HOME_DIR}:/dev-home" \
      -v "${CACHE_HOST}:/home/dev/.cache/blood" \
      -w /workspace "${BLOOD_IMAGE}" blood "$@")
  }
fi

printf 'dev-run: %s · %s toolchain · verifying pinned Blood packages...\n' "${ENV_LABEL}" "${MODE}"
run_blood pkg fetch || die "blood pkg fetch failed" "check network access (packages come from GitHub) or seed ~/.cache/blood on an online run"

if [[ "${CHECK_ONLY}" -eq 1 ]]; then
  printf 'dev-run: running blood check...\n'
  run_blood check || die "blood check failed" "fix the reported diagnostics and rerun"
  printf 'dev-run: running blood test --engine native...\n'
  run_blood test --engine native || die "native Blood tests failed" "rerun the failing test with: blood test --engine native <path>"
  printf 'dev-run: checks passed (%s, %s).\n' "${ENV_LABEL}" "${MODE}"
  exit 0
fi

printf 'dev-run: %s · %s toolchain · building daemon and CLI...\n' "${ENV_LABEL}" "${MODE}"
run_blood build daemon.main -o "${BIN_DIR}/zerodeckd" \
  || die "failed to build daemon.main" "run ./scripts/dev-run.sh --check, or inspect: blood build daemon.main"
run_blood build zerodeck_cli.main -o "${BIN_DIR}/zerodeck" \
  || die "failed to build zerodeck_cli.main" "run ./scripts/dev-run.sh --check, or inspect: blood build zerodeck_cli.main"

if [[ "${BUILD_ONLY}" -eq 1 ]]; then
  printf 'dev-run: built %s/bin/zerodeckd and %s/bin/zerodeck\n' "${HOME_DIR}" "${HOME_DIR}"
  exit 0
fi

if command -v curl >/dev/null 2>&1; then
  health_get() { curl -fsS --max-time 1 "$1" >/dev/null 2>&1; }
elif command -v wget >/dev/null 2>&1; then
  health_get() { wget -q -T 1 -O /dev/null "$1" >/dev/null 2>&1; }
else
  die "curl or wget is required for the /healthz check" "install curl or wget and rerun"
fi

if (exec 3<>"/dev/tcp/127.0.0.1/${PORT}") 2>/dev/null; then
  die "port ${PORT} is already in use on 127.0.0.1" "stop the process using it (for example Decky Loader) or pass --port 1338"
fi

stop_daemon() {
  if [[ -n "${DAEMON_PID}" ]] && kill -0 "${DAEMON_PID}" 2>/dev/null; then
    kill -TERM "${DAEMON_PID}" 2>/dev/null || true
    wait "${DAEMON_PID}" 2>/dev/null || true
  fi
  DAEMON_PID=""
}
on_signal() {
  stop_daemon
  printf '\ndev-run: stopped.\n' >&2
  exit 130
}
trap on_signal INT TERM
trap stop_daemon EXIT

printf '\ndev-run: starting zerodeckd on http://127.0.0.1:%s (home: %s)\n' "${PORT}" "${HOME_DIR}"
printf 'dev-run: health endpoint http://127.0.0.1:%s/healthz · press Ctrl-C to stop\n\n' "${PORT}"

(
  cd "${ROOT}"
  export DECKY_USER_HOME="${HOME_DIR}"
  export UNPRIVILEGED_PATH="${HOME_DIR}"
  export PRIVILEGED_PATH="${HOME_DIR}"
  export SERVER_HOST=127.0.0.1
  export SERVER_PORT="${PORT}"
  export PYTHONPATH="${ROOT}/hosts/python"
  export ZERODECK_PYTHON_HOST="${ROOT}/hosts/python"
  exec "${HOME_DIR}/bin/zerodeckd" --host 127.0.0.1 --port "${PORT}"
) &
DAEMON_PID=$!

deadline=$((SECONDS + 15))
healthy=0
while (( SECONDS < deadline )); do
  if ! kill -0 "${DAEMON_PID}" 2>/dev/null; then
    wait "${DAEMON_PID}" || true
    DAEMON_PID=""
    die "zerodeckd exited before becoming ready" "read the output above; try ./scripts/dev-run.sh --check"
  fi
  if health_get "http://127.0.0.1:${PORT}/healthz"; then
    healthy=1
    break
  fi
  sleep 0.2
done
if [[ "${healthy}" -eq 0 ]]; then
  stop_daemon
  die "health check timed out at http://127.0.0.1:${PORT}/healthz" "check the daemon output above; stop whatever blocks the port or pass --port 1338"
fi

printf 'dev-run: ready — zerodeckd is running at http://127.0.0.1:%s (home: %s). Press Ctrl-C to stop.\n' "${PORT}" "${HOME_DIR}"
status=0
wait "${DAEMON_PID}" || status=$?
DAEMON_PID=""
exit "${status}"
