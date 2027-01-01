# shellcheck shell=bash
# shellcheck disable=SC2034 # Shared globals initialized/read by the sourcing script (scripts/dev.sh).
# RUNTIME, RUNTIME_RESOLVED, BOOTSTRAP_NEEDS_INSTALL, USER_BLOOD_PROBED, USER_BLOOD_OK_STATE.
# Cache, downloads, checksum verification and user-space toolchain bootstrap.
set -euo pipefail

# Standalone callers (tests) source this module without dev-terminal.sh; keep progress hooks inert.
if ! declare -F dev_now_ms >/dev/null 2>&1; then
  dev_now_ms() { printf '0'; }
fi
if ! declare -F run_with_spinner >/dev/null 2>&1; then
  run_with_spinner() {
    local _label="$1"
    shift
    "$@"
  }
fi
if ! declare -F dev_record_download_time >/dev/null 2>&1; then
  dev_record_download_time() { :; }
fi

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
      local dl_start
      dl_start="$(dev_now_ms)"
      if ! run_with_spinner "downloading Node.js ${NODE_VERSION}" download_file "${url}" "${tarball}"; then
        die "failed to download pinned Node.js ${NODE_VERSION} from ${url}" "check network access, pass --no-frontend, install Node.js >= 26 and pnpm@${PNPM_VERSION}, or use --docker / Distrobox"
      fi
      dev_record_download_time "${dl_start}" "Download Node.js ${NODE_VERSION}"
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
      local dl_start
      dl_start="$(dev_now_ms)"
      if ! run_with_spinner "downloading pnpm ${PNPM_VERSION}" download_file "${pnpm_url}" "${pnpm_tarball}"; then
        die "failed to download pinned pnpm ${PNPM_VERSION} from ${pnpm_url}" "check network access, pass --no-frontend, install pnpm@${PNPM_VERSION} on PATH, or use --docker / Distrobox"
      fi
      dev_record_download_time "${dl_start}" "Download pnpm ${PNPM_VERSION}"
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

bootstrap_missing_toolchain_error() {
  printf 'bootstrap: error: cannot bootstrap natively on this host: missing build prerequisites: %s\n' "${TOOLCHAIN_MISSING}" >&2
  printf '  note: the pinned Blood tarball alone cannot compile ZeroDeck; it needs Clang >= 16, lld,\n' >&2
  printf '        libssl-dev and libsodium-dev headers.\n' >&2
  printf '  options:\n' >&2
  # shellcheck disable=SC2153 # MODE is initialized by the sourcing script (scripts/dev.sh).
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
  printf '  next: in a Distrobox with the listed build tools, run ./scripts/dev bootstrap --native\n' >&2
  printf '        or start a working Docker daemon before ./scripts/dev bootstrap --docker\n' >&2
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
  # Resolve, validate and lock the Blood cache before any download path reads CACHE_HOST; the
  # bootstrap caller only runs init_cache later for the shared frontend toolchain branch.
  init_cache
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
      local dl_start
      dl_start="$(dev_now_ms)"
      if ! run_with_spinner "downloading Blood ${BLOOD_VERSION}" download_file "${url}" "${tarball}"; then
        bootstrap_die "failed to download ${url}" "check network access (or set ZERODECK_BLOOD_TARBALL to a local archive)"
      fi
      dev_record_download_time "${dl_start}" "Download Blood ${BLOOD_VERSION}"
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
  if [[ -d "${src_root}/share/guide" ]]; then
    mkdir -p "${DATA_ROOT}/share/blood"
    rm -rf "${DATA_ROOT}/share/blood/guide"
    cp -a "${src_root}/share/guide" "${DATA_ROOT}/share/blood/guide" || true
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
  # The bootstrap resolution probed user-space Blood before installing it; clear the memo so a
  # later probe in this process sees the newly installed toolchain.
  # shellcheck disable=SC2034 # Memo flags are read by scripts/dev.sh (user_blood_ok).
  USER_BLOOD_PROBED=0
  USER_BLOOD_OK_STATE=0
  printf 'bootstrap: installed Blood %s at %s (BLOOD_STD_STORE=%s)\n' "${BLOOD_VERSION}" "${USER_BLOOD_BIN}" "${USER_BLOOD_STORE}"
}
