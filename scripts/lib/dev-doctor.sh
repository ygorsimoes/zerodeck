# shellcheck shell=bash
# Grouped developer diagnostics report for scripts/dev doctor.
set -euo pipefail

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
