# shellcheck shell=bash
# Runtime, tool, library and header detection for scripts/dev.
set -euo pipefail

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
  if [[ "${BLOOD_PATH_PROBED:-0}" -eq 1 ]]; then
    return 0
  fi
  BLOOD_PATH_PROBED=1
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
  if [[ "${USER_BLOOD_PROBED:-0}" -eq 1 ]]; then
    [[ "${USER_BLOOD_OK_STATE:-0}" -eq 1 ]]
    return
  fi
  USER_BLOOD_PROBED=1
  USER_BLOOD_OK_STATE=0
  if [[ -x "${USER_BLOOD_BIN}" && -d "${USER_BLOOD_STORE}" ]] \
    && [[ "$(user_blood_version_token)" == "${BLOOD_VERSION}" ]]; then
    USER_BLOOD_OK_STATE=1
    return 0
  fi
  return 1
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

LIBRARY_PROBE_LIBS=(libssl.so.3 libcrypto.so.3 libsodium.so.23)
LIBRARY_FALLBACK_DIRS=(/lib /usr/lib /lib64 /usr/lib64 /usr/local/lib)

library_probe_python() {
  local py=""
  py="$(command -v python3 2>/dev/null || true)"
  [[ -n "${py}" ]] || return 1
  "${py}" - "$@" <<'PY'
import ctypes
import sys

for name in sys.argv[1:]:
    try:
        ctypes.CDLL(name)
    except OSError:
        print(f"{name}=missing")
    else:
        print(f"{name}=ok")
PY
}

library_probe_load() {
  if [[ "${LIBRARY_PROBE_READY:-0}" -eq 1 ]]; then
    return 0
  fi
  LIBRARY_PROBE_READY=1
  LIBRARY_PROBE_STATE="unavailable"
  LIBRARY_PROBE_OUTPUT=""
  local out=""
  if out="$(library_probe_python "${LIBRARY_PROBE_LIBS[@]}" 2>/dev/null)"; then
    LIBRARY_PROBE_STATE="ok"
    LIBRARY_PROBE_OUTPUT="${out}"
  fi
}

ldconfig_binary() {
  if [[ "${LDCONFIG_BIN_PROBED:-0}" -eq 1 ]]; then
    printf '%s' "${LDCONFIG_BIN:-}"
    return 0
  fi
  LDCONFIG_BIN_PROBED=1
  LDCONFIG_BIN=""
  local candidate
  for candidate in /sbin/ldconfig /usr/sbin/ldconfig; do
    if [[ -x "${candidate}" ]]; then
      LDCONFIG_BIN="${candidate}"
      printf '%s' "${LDCONFIG_BIN}"
      return 0
    fi
  done
  LDCONFIG_BIN="$(command -v ldconfig 2>/dev/null || true)"
  printf '%s' "${LDCONFIG_BIN}"
}

library_present() {
  local lib="$1" ld entries="" found=""
  library_probe_load
  if [[ "${LIBRARY_PROBE_STATE}" == "ok" ]]; then
    case $'\n'"${LIBRARY_PROBE_OUTPUT}"$'\n' in
      *$'\n'"${lib}=ok"$'\n'*) return 0 ;;
      *$'\n'"${lib}=missing"$'\n'*) return 1 ;;
    esac
  fi
  ld="$(ldconfig_binary)"
  if [[ -n "${ld}" ]]; then
    if [[ "${LDCONFIG_ENTRIES_PROBED:-0}" -ne 1 ]]; then
      LDCONFIG_ENTRIES_PROBED=1
      LDCONFIG_ENTRIES="$("${ld}" -p 2>/dev/null || true)"
    fi
    entries="${LDCONFIG_ENTRIES:-}"
    if [[ "${entries}" == *"${lib} "* ]]; then
      return 0
    fi
  fi
  if [[ ${#LIBRARY_FALLBACK_DIRS[@]} -gt 0 ]]; then
    found="$(find "${LIBRARY_FALLBACK_DIRS[@]}" -maxdepth 4 -name "${lib}" -print -quit 2>/dev/null || true)"
  fi
  [[ -n "${found}" ]]
}

host_node_version() {
  if [[ "${HOST_NODE_PROBED:-0}" -ne 1 ]]; then
    HOST_NODE_PROBED=1
    HOST_NODE_VERSION=""
    if command -v node >/dev/null 2>&1; then
      HOST_NODE_VERSION="$(node --version 2>/dev/null || true)"
    fi
  fi
}

host_pnpm_version() {
  if [[ "${HOST_PNPM_PROBED:-0}" -ne 1 ]]; then
    HOST_PNPM_PROBED=1
    HOST_PNPM_VERSION=""
    if command -v pnpm >/dev/null 2>&1; then
      HOST_PNPM_VERSION="$(pnpm --version 2>/dev/null || true)"
    fi
  fi
}

host_pnpm_ok() {
  host_node_version
  host_pnpm_version
  [[ -n "${HOST_NODE_VERSION:-}" && -n "${HOST_PNPM_VERSION:-}" ]] || return 1
  local node_v="${HOST_NODE_VERSION#v}" major
  major="${node_v%%.*}"
  [[ "${major}" =~ ^[0-9]+$ ]] && (( major >= 26 )) || return 1
  [[ "${HOST_PNPM_VERSION}" == "${PNPM_VERSION:-}" ]]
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

header_search_dirs() {
  # Advisory listing: callers may stop reading early (for example grep -q in a pipeline). Run the
  # writer in a subshell that ignores SIGPIPE so an early-closing consumer sees a clean exit 0
  # instead of a failed producer under pipefail or a broken-pipe diagnostic.
  (
    trap '' PIPE 2>/dev/null || true
    local dir pkg inc
    printf '%s\n' /usr/include /usr/local/include 2>/dev/null || exit 0
    for dir in /usr/include/*-linux-gnu; do
      if [[ -d "${dir}" ]]; then
        printf '%s\n' "${dir}" 2>/dev/null || exit 0
      fi
    done
    if command -v pkg-config >/dev/null 2>&1; then
      for pkg in openssl libsodium; do
        inc="$(pkg-config --variable=includedir "${pkg}" 2>/dev/null || true)"
        if [[ -n "${inc}" && -d "${inc}" ]]; then
          printf '%s\n' "${inc}" 2>/dev/null || exit 0
        fi
      done
    fi
    exit 0
  )
}

header_dirs_load() {
  if [[ "${HEADER_DIRS_READY:-0}" -eq 1 ]]; then
    return 0
  fi
  HEADER_DIRS=()
  local dir
  # Consume the full listing so the process-substitution writer never hits an early SIGPIPE.
  while IFS= read -r dir; do
    if [[ -n "${dir}" ]]; then
      HEADER_DIRS+=("${dir}")
    fi
  done < <(header_search_dirs || true)
  HEADER_DIRS_READY=1
}

header_present() {
  local rel="$1" dir found=1
  header_dirs_load
  for dir in "${HEADER_DIRS[@]}"; do
    if [[ -f "${dir}/${rel}" ]]; then
      found=0
    fi
  done
  [[ "${found}" -eq 0 ]]
}

probe_clang() {
  if [[ "${CLANG_PROBED:-0}" -eq 1 ]]; then
    return 0
  fi
  CLANG_PROBED=1
  CLANG_BIN=""
  CLANG_LINE=""
  CLANG_VER=""
  if command -v clang >/dev/null 2>&1; then
    CLANG_BIN="$(command -v clang)"
    CLANG_LINE="$("${CLANG_BIN}" --version 2>/dev/null | head -n 1 || true)"
    CLANG_VER="$(printf '%s\n' "${CLANG_LINE}" | sed -n '1s/[^0-9]*\([0-9][0-9]*\).*/\1/p' || true)"
  fi
}

check_bootstrap_toolchain() {
  TOOLCHAIN_MISSING=""
  local missing=() lld_bin=""
  probe_clang
  if [[ -z "${CLANG_BIN}" ]]; then
    missing+=("clang >= 16")
  elif [[ ! "${CLANG_VER}" =~ ^[0-9]+$ ]] || (( CLANG_VER < 16 )); then
    missing+=("clang >= 16 (found ${CLANG_VER:-unknown})")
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
