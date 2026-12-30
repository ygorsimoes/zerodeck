# shellcheck shell=bash
# Grouped developer diagnostics report for scripts/dev doctor.
set -euo pipefail

doc_ok() {
  DOCTOR_OK=$((DOCTOR_OK + 1))
  ui_row ok "$1" "$2"
}

doc_warn() {
  DOCTOR_WARN=$((DOCTOR_WARN + 1))
  ui_row warn "$1" "$2" "$3"
}

doc_fail() {
  DOCTOR_FAIL=$((DOCTOR_FAIL + 1))
  if [[ -z "${FIRST_BLOCKER}" ]]; then
    FIRST_BLOCKER="$1: $2"
    FIRST_FIX="$3"
  fi
  ui_row fail "$1" "$2" "$3"
}

doc_info() {
  ui_row info "$1" "$2"
}

doctor_native_tools_present() {
  probe_clang
  [[ -n "${CLANG_BIN}" ]] || return 1
  [[ "${CLANG_VER}" =~ ^[0-9]+$ ]] && (( CLANG_VER >= 16 )) || return 1
  command -v ld.lld >/dev/null 2>&1 || command -v lld >/dev/null 2>&1 || return 1
  command -v git >/dev/null 2>&1 || return 1
  header_present "openssl/ssl.h" || return 1
  header_present "sodium.h" || return 1
  return 0
}

doctor() {
  DOCTOR_OK=0
  DOCTOR_WARN=0
  DOCTOR_FAIL=0
  FIRST_BLOCKER=""
  FIRST_FIX=""
  local runtime_selected="" native_needed=0 docker_ok=0 python_ok=0 python_path="" python_ver=""
  local git_path="" git_ver="" git_dubious=0 git_missing=0
  local docker_cli=0
  if command -v docker >/dev/null 2>&1; then docker_cli=1; fi
  local docker_alt="a Docker or Distrobox container"
  if [[ "${docker_cli}" -eq 1 ]]; then docker_alt="--docker or a Distrobox container"; fi
  local runtime_missing=0 python_fail=0 git_not_clone=0
  local clang_missing=0 lld_missing=0 xz_missing=0 headers_missing=0
  local runtime_libs_missing=0
  local host_frontend_missing=0 blood_image_missing=0 frontend_image_missing=0
  local port_busy=0 cef_marker_missing=0 cef_debugger_missing=0
  local devhome_missing=0 devhome_unwritable=0 devhome_problem=""
  local binaries_missing=0 devenv_missing=0 devenv_bad=0
  local cache_fail=0 cache_fail_path=""
  local workspace_bad=0

  heading "ZeroDeck developer diagnostics"
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "$(dim "${ROOT}")" "Repository: " "            " "${TERM_WIDTH}"
    dev_print_wrapped "$(dim "${HOME_DIR}")" "Dev home:   " "            " "${TERM_WIDTH}"
  else
    printf 'Repository: %s\n' "$(dim "${ROOT}")"
    printf 'Dev home:   %s\n' "$(dim "${HOME_DIR}")"
  fi
  printf '\n'

  heading "Runtime"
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
        doc_warn "docker" "CLI not found on PATH" "install Docker and start its daemon, or use a native toolchain"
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
    runtime_missing=1
    local runtime_fix="${RUNTIME_NEXT:-run ./scripts/dev bootstrap}"
    if [[ "${docker_cli}" -eq 0 ]]; then
      if doctor_native_tools_present; then
        runtime_fix="run ./scripts/dev bootstrap"
      else
        runtime_fix="install Docker and start its daemon, or in a Distrobox install Clang >= 16, lld, libssl-dev, libsodium-dev and git and run ./scripts/dev bootstrap --native"
      fi
    fi
    doc_fail "runtime" "${RUNTIME_REASON}" "${runtime_fix}"
  fi
  if [[ "${runtime_selected}" == "docker" ]]; then
    if docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
      doc_ok "blood image" "${BLOOD_IMAGE} present"
    else
      blood_image_missing=1
      doc_warn "blood image" "${BLOOD_IMAGE} not built yet" "run ./scripts/dev setup or ./scripts/dev bootstrap --docker"
    fi
  fi

  printf '\n'
  heading "Build tools"
  if python_path="$(command -v python3 2>/dev/null)" && [[ -n "${python_path}" ]]; then
    python_ver="$("${python_path}" --version 2>&1 | head -n 1 || true)"
    if "${python_path}" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
      python_ok=1
      doc_ok "python3" "${python_ver} (${python_path})"
    else
      python_fail=1
      doc_fail "python3" "${python_ver:-unknown} at ${python_path} (need >= 3.10)" "put Python >= 3.10 first on PATH"
    fi
  else
    python_fail=1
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
      git_not_clone=1
      doc_warn "git" "${ROOT} is not a git checkout" "run from a git clone or ignore (dev.sh only uses git metadata for diagnostics)"
    fi
  else
    git_missing=1
    if [[ "${native_needed}" -eq 1 ]]; then
      doc_fail "git" "not found on PATH (Blood pkg fetch needs git)" "install git or use ${docker_alt}"
    else
      doc_warn "git" "not found on PATH" "install git for native Blood builds and git status"
    fi
  fi
  probe_clang
  if [[ -n "${CLANG_BIN}" ]]; then
    local clang_line="${CLANG_LINE}" clang_ver="${CLANG_VER}"
    if [[ "${clang_ver}" =~ ^[0-9]+$ ]] && (( clang_ver >= 16 )); then
      doc_ok "clang" "${clang_line} (${CLANG_BIN})"
    elif [[ "${native_needed}" -eq 1 ]]; then
      clang_missing=1
      doc_fail "clang" "version ${clang_ver:-unknown} (need >= 16)" "put Clang >= 16 on PATH or use ${docker_alt}"
    else
      clang_missing=1
      doc_warn "clang" "version ${clang_ver:-unknown} (need >= 16 for native builds)" "put Clang >= 16 on PATH or use ${docker_alt}"
    fi
  elif [[ "${native_needed}" -eq 1 ]]; then
    clang_missing=1
    doc_fail "clang" "not found (need >= 16 for native builds)" "put Clang >= 16 on PATH or use ${docker_alt}"
  else
    clang_missing=1
    doc_warn "clang" "not found (needed for native Blood builds)" "put Clang >= 16 on PATH or use ${docker_alt}"
  fi
  local lld_bin=""
  lld_bin="$(command -v ld.lld 2>/dev/null || command -v lld 2>/dev/null || true)"
  if [[ -n "${lld_bin}" ]]; then
    doc_ok "lld" "${lld_bin}"
  elif [[ "${native_needed}" -eq 1 ]]; then
    lld_missing=1
    doc_fail "lld" "not found (needed for native Blood builds)" "put lld on PATH or use ${docker_alt}"
  else
    lld_missing=1
    doc_warn "lld" "not found (needed for native Blood builds)" "put lld on PATH or use ${docker_alt}"
  fi
  local xz_bin=""
  xz_bin="$(command -v xz 2>/dev/null || true)"
  if [[ -n "${xz_bin}" ]]; then
    doc_ok "xz" "present (${xz_bin})"
  elif [[ "${native_needed}" -eq 1 ]]; then
    xz_missing=1
    doc_fail "xz" "not found on PATH (needed to extract the pinned Node.js tarball in native mode)" "use ${docker_alt} (the pinned images include xz-utils), or pass --no-frontend"
  else
    xz_missing=1
    doc_warn "xz" "not found on PATH (needed to extract the pinned Node.js tarball in native mode)" "use ${docker_alt} (the pinned images include xz-utils), or pass --no-frontend"
  fi
  if header_present "openssl/ssl.h"; then
    doc_ok "libssl-dev" "headers present (openssl/ssl.h)"
  elif [[ "${native_needed}" -eq 1 ]]; then
    headers_missing=1
    doc_fail "libssl-dev" "headers missing (openssl/ssl.h)" "provide OpenSSL development headers or use ${docker_alt}"
  else
    headers_missing=1
    doc_warn "libssl-dev" "headers missing (openssl/ssl.h)" "provide OpenSSL development headers for native builds or use ${docker_alt}"
  fi
  if header_present "sodium.h"; then
    doc_ok "libsodium-dev" "headers present (sodium.h)"
  elif [[ "${native_needed}" -eq 1 ]]; then
    headers_missing=1
    doc_fail "libsodium-dev" "headers missing (sodium.h)" "provide libsodium development headers or use ${docker_alt}"
  else
    headers_missing=1
    doc_warn "libsodium-dev" "headers missing (sodium.h)" "provide libsodium development headers for native builds or use ${docker_alt}"
  fi
  if command -v flock >/dev/null 2>&1; then
    doc_ok "flock" "present ($(command -v flock))"
  else
    doc_warn "flock" "not found; concurrent builds may race on the Blood cache" "install util-linux (provides flock)"
  fi

  printf '\n'
  heading "Runtime libraries"
  local lib
  for lib in libssl.so.3 libcrypto.so.3 libsodium.so.23; do
    if library_present "${lib}"; then
      if [[ "${lib}" == "libsodium.so.23" ]]; then
        doc_ok "${lib}" "present (needed by zerodeckctl)"
      else
        doc_ok "${lib}" "present (needed by zerodeckd and zerodeckctl)"
      fi
    else
      runtime_libs_missing=1
      if [[ "${lib}" == "libsodium.so.23" ]]; then
        doc_fail "${lib}" "not found (zerodeckctl links against it)" "provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside the container image / a Distrobox (stock SteamOS may not ship it)"
      else
        doc_fail "${lib}" "not found (zerodeckd and zerodeckctl link against it)" "provide the OpenSSL 3 runtime in the loader path (SteamOS ships libssl3) or use a container that has it"
      fi
    fi
  done

  printf '\n'
  heading "Frontend"
  if host_pnpm_ok; then
    doc_ok "host toolchain" "node ${HOST_NODE_VERSION:-} / pnpm ${HOST_PNPM_VERSION:-}"
  elif user_pnpm_ok; then
    doc_ok "user toolchain" "node v${NODE_VERSION} / pnpm ${PNPM_VERSION} at ${DATA_ROOT}"
  else
    host_frontend_missing=1
    local have_node="${HOST_NODE_VERSION:-}" have_pnpm="${HOST_PNPM_VERSION:-}"
    local pin_hint="pinned Node.js ${NODE_VERSION:-26} and pnpm@${PNPM_VERSION}"
    if [[ -n "${have_node}" || -n "${have_pnpm}" ]]; then
      doc_warn "host toolchain" "node ${have_node:-missing} / pnpm ${have_pnpm:-missing} (need Node >= 26 and pnpm ${PNPM_VERSION})" "run ./scripts/dev bootstrap --native --yes to install ${pin_hint} in user space, pass --no-frontend, or use ${docker_alt}"
    else
      doc_warn "host toolchain" "node and pnpm not found (need Node >= 26 and pnpm ${PNPM_VERSION})" "run ./scripts/dev bootstrap --native --yes to install ${pin_hint} in user space, pass --no-frontend, or use ${docker_alt}"
    fi
  fi
  if [[ "${MODE}" != "native" ]] && command -v docker >/dev/null 2>&1 && [[ "${docker_ok}" -eq 1 ]]; then
    if docker image inspect "${FRONTEND_IMAGE}" >/dev/null 2>&1; then
      doc_ok "frontend image" "${FRONTEND_IMAGE} present"
    else
      frontend_image_missing=1
      doc_warn "frontend image" "${FRONTEND_IMAGE} not built yet (frontend build will build ~456 MB)" "run ./scripts/dev setup; pass --no-frontend or install host Node/pnpm to avoid the image"
    fi
  fi

  printf '\n'
  heading "Ports"
  if tcp_open 127.0.0.1 "${PORT}"; then
    port_busy=1
    if [[ "${PORT}" == "1337" ]]; then
      doc_warn "port" "1337 is already in use on 127.0.0.1 (Decky Loader or another zerodeckd)" "pass --port 1338 or stop the other daemon"
    else
      doc_warn "port" "${PORT} is already in use on 127.0.0.1" "stop the other process or pass --port <N>"
    fi
  else
    doc_ok "port" "${PORT} is free on 127.0.0.1"
  fi

  printf '\n'
  heading "Steam/QAM"
  local cef_marker="${HOME:-/nonexistent}/.steam/steam/.cef-enable-remote-debugging"
  if [[ -f "${cef_marker}" ]]; then
    doc_ok "steam cef marker" "present (${cef_marker})"
  else
    cef_marker_missing=1
    doc_info "steam cef marker" "absent (${cef_marker}); optional, needed for QAM"
  fi
  if tcp_open 127.0.0.1 8080; then
    doc_ok "steam cef debugger" "127.0.0.1:8080 reachable"
  else
    cef_debugger_missing=1
    doc_info "steam cef debugger" "127.0.0.1:8080 not reachable (QAM needs Steam running with remote debugging)"
  fi

  printf '\n'
  heading "Dev home"
  if dir_writable_problem "${ROOT}"; then
    doc_ok "workspace" "${ROOT} writable"
  else
    workspace_bad=1
    doc_warn "workspace" "${CHECK_DETAIL}" "use a checkout owned by your user or pass --home DIR (frontend/dist is built under the dev home when --home is set)"
  fi
  if [[ -d "${HOME_DIR}" ]]; then
    if dir_writable_problem "${HOME_DIR}"; then
      doc_ok "dev home" "${HOME_DIR} writable"
    else
      devhome_unwritable=1
      devhome_problem="${CHECK_DETAIL}"
      doc_fail "dev home" "${devhome_problem}" "chown -R \"$(id -u):$(id -g)\" \"${HOME_DIR}\" or pass --home DIR pointing to a writable directory"
    fi
  else
    if dir_writable_problem "${HOME_DIR}"; then
      devhome_missing=1
      doc_warn "dev home" "${HOME_DIR} not created yet" "run ./scripts/dev setup --home ${HOME_DIR}"
    else
      devhome_unwritable=1
      devhome_problem="${CHECK_DETAIL}"
      doc_fail "dev home" "${devhome_problem}" "pass --home DIR under a writable directory"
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
      binaries_missing=1
      doc_warn "binaries" "missing or not executable: ${missing_bins[*]}" "run ./scripts/dev setup --home ${HOME_DIR}"
    fi
    if [[ -f "${HOME_DIR}/dev.env" ]]; then
      if grep -q '^export ZERODECK_READY_URL=' "${HOME_DIR}/dev.env" && grep -q '^export ZERODECK_PYTHON_BIN=' "${HOME_DIR}/dev.env"; then
        doc_ok "dev.env" "present with ZERODECK_READY_URL and ZERODECK_PYTHON_BIN"
      else
        devenv_bad=1
        doc_warn "dev.env" "present but missing ZERODECK_READY_URL or ZERODECK_PYTHON_BIN" "rerun ./scripts/dev setup --home ${HOME_DIR} to regenerate dev.env"
      fi
    else
      devenv_missing=1
      doc_warn "dev.env" "not generated yet" "run ./scripts/dev setup --home ${HOME_DIR}"
    fi
  fi
  if check_cache_writable; then
    doc_ok "blood cache" "${CACHE_HOST} writable (lock ${LOCK_PATH})"
  else
    cache_fail=1
    cache_fail_path="${CHECK_PATH:-${CACHE_HOST:-}}"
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

  printf '\n'
  heading "Network"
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
  summary "${DOCTOR_OK}" "${DOCTOR_WARN}" "${DOCTOR_FAIL}"

  local home_arg=""
  if [[ "${HOME_SET}" -eq 1 ]]; then
    if [[ "${HOME_DIR}" == *[[:space:]]* ]]; then
      home_arg=" --home \"${HOME_DIR}\""
    else
      home_arg=" --home ${HOME_DIR}"
    fi
  fi
  local native_toolchain_missing=0
  if [[ "${clang_missing}" -eq 1 || "${lld_missing}" -eq 1 || "${headers_missing}" -eq 1 ]]; then
    native_toolchain_missing=1
  fi
  local hard_toolchain_missing=0
  if [[ "${native_toolchain_missing}" -eq 1 || "${runtime_libs_missing}" -eq 1 ]]; then
    hard_toolchain_missing=1
  fi
  local next_cmd="" next_reason="" next_note="" next_text=""
  if [[ "${git_dubious}" -eq 1 ]]; then
    next_cmd="git config --global --add safe.directory ${ROOT}"
    next_reason="fix the git repository ownership check."
  elif [[ "${python_fail}" -eq 1 ]]; then
    next_text="install Python >= 3.10, put it first on PATH, and rerun ./scripts/dev doctor."
  elif [[ "${cache_fail}" -eq 1 ]]; then
    if [[ -n "${cache_fail_path}" ]] && cache_path_under_home "${cache_fail_path}" && [[ -e "${cache_fail_path}" ]]; then
      next_cmd="chown -R \"$(id -u):$(id -g)\" \"${cache_fail_path}\""
      next_reason="make the Blood cache writable by your user."
    else
      next_cmd="ZERODECK_BLOOD_CACHE=\"\${HOME}/.cache/blood\" ./scripts/dev doctor${home_arg}"
      next_reason="point the Blood cache at a writable directory."
    fi
  elif [[ "${runtime_selected}" != "docker" ]] && [[ "${hard_toolchain_missing}" -eq 1 ]] && [[ "${docker_cli}" -eq 1 ]]; then
    next_cmd="./scripts/dev bootstrap --docker${home_arg}"
    next_reason="use the pinned Docker toolchain instead of the missing host prerequisites."
    if [[ "${docker_ok}" -eq 0 && -n "${DOCKER_STATE:-}" ]]; then
      if [[ "${DOCKER_STATE}" == "permission_denied" ]]; then
        next_note="First fix Docker socket permissions (or use rootless Docker)."
      else
        next_note="First start the Docker daemon (or use rootless Docker)."
      fi
    fi
  elif [[ "${runtime_selected}" != "docker" ]] && [[ "${hard_toolchain_missing}" -eq 1 ]]; then
    next_text="this host needs Docker or a Distrobox container with Clang >= 16, lld, libssl-dev and libsodium-dev; install Docker or run inside Distrobox (see docs/guides/quickstart.md#prerequisites)."
  elif [[ "${runtime_selected}" == "native" ]] && [[ "${xz_missing}" -eq 1 || "${git_missing}" -eq 1 ]] && [[ "${docker_cli}" -eq 1 ]]; then
    next_cmd="./scripts/dev bootstrap --docker${home_arg}"
    next_reason="use the pinned Docker toolchain instead of the missing native host tools."
    if [[ "${docker_ok}" -eq 0 && -n "${DOCKER_STATE:-}" ]]; then
      if [[ "${DOCKER_STATE}" == "permission_denied" ]]; then
        next_note="First fix Docker socket permissions (or use rootless Docker)."
      else
        next_note="First start the Docker daemon (or use rootless Docker)."
      fi
    fi
  elif [[ "${runtime_selected}" == "native" && "${xz_missing}" -eq 1 ]]; then
    next_cmd="./scripts/dev --no-frontend${home_arg}"
    next_reason="xz is unavailable to extract the pinned Node.js tarball; run backend-only or use a Distrobox container for the frontend."
  elif [[ "${runtime_selected}" == "native" && "${git_missing}" -eq 1 ]]; then
    next_text="install git on PATH (or use a Docker or Distrobox container) and rerun ./scripts/dev doctor."
  elif [[ "${runtime_missing}" -eq 1 ]]; then
    next_cmd="./scripts/dev bootstrap${home_arg}"
    next_reason="install the pinned user-space Blood runtime (host compiler prerequisites are present)."
  elif [[ "${runtime_selected}" == "docker" && "${runtime_libs_missing}" -eq 1 ]]; then
    next_text="provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside a container/Distrobox that ships the runtime libraries."
  elif [[ "${runtime_selected}" == "native" && "${host_frontend_missing}" -eq 1 ]]; then
    next_cmd="./scripts/dev bootstrap --native --yes${home_arg}"
    next_reason="install the pinned SHA-256-verified Node.js and pnpm toolchain in user space."
  elif [[ "${devhome_unwritable}" -eq 1 ]]; then
    if [[ -d "${HOME_DIR}" ]]; then
      next_cmd="chown -R \"$(id -u):$(id -g)\" \"${HOME_DIR}\""
      next_reason="make the dev home writable by your user."
    else
      next_text="pass --home DIR pointing to a writable directory and rerun ./scripts/dev doctor."
    fi
  elif [[ "${devhome_missing}" -eq 1 || "${binaries_missing}" -eq 1 || "${devenv_missing}" -eq 1 || "${devenv_bad}" -eq 1 ]]; then
    next_cmd="./scripts/dev setup${home_arg}"
    next_reason="prepare the dev home, binaries, frontend, demo plugin and dev.env."
  elif [[ "${port_busy}" -eq 1 ]]; then
    if [[ "${PORT}" == "1337" ]]; then
      next_cmd="./scripts/dev --port 1338${home_arg}"
      next_reason="start on port 1338 to coexist with the process already using 1337."
    else
      next_text="stop the process listening on 127.0.0.1:${PORT} or pass --port <free-port> to ./scripts/dev."
    fi
  elif [[ "${runtime_selected}" == "docker" && ( "${blood_image_missing}" -eq 1 || "${frontend_image_missing}" -eq 1 ) ]]; then
    next_cmd="./scripts/dev setup${home_arg}"
    next_reason="build the missing pinned Docker image and prepare the dev home."
  elif [[ "${runtime_selected}" != "" ]]; then
    next_cmd="./scripts/dev${home_arg}"
    next_reason="launch ZeroDeck locally."
    if [[ "${cef_marker_missing}" -eq 1 || "${cef_debugger_missing}" -eq 1 ]]; then
      next_note="For the Steam QAM panel, enable CEF remote debugging and restart Steam (see docs/guides/quickstart.md#steam-cef-and-qam-note)."
    fi
  else
    next_text="install Docker or a Distrobox container with the build prerequisites, or put Blood ${BLOOD_VERSION} and the toolchain on PATH (see docs/guides/quickstart.md#prerequisites)."
  fi

  printf '\n'
  heading "Next step"
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    if [[ -n "${next_cmd}" ]]; then
      dev_print_wrapped "${next_reason}" "  " "  " "${TERM_WIDTH}"
      dev_print_wrapped "Run: ${next_cmd}" "  " "  " "${TERM_WIDTH}"
    else
      dev_print_wrapped "${next_text}" "  " "  " "${TERM_WIDTH}"
    fi
    if [[ -n "${next_note}" ]]; then
      dev_print_wrapped "${next_note}" "  " "  " "${TERM_WIDTH}"
    fi
  else
    if [[ -n "${next_cmd}" ]]; then
      printf '  %s\n' "${next_reason}"
      printf '  Run: %s\n' "${next_cmd}"
    else
      printf '  %s\n' "${next_text}"
    fi
    if [[ -n "${next_note}" ]]; then
      printf '  %s\n' "${next_note}"
    fi
  fi

  if [[ "${COLOR_ENABLED}" -eq 1 && "${DOCTOR_FAIL}" -gt 0 && -n "${FIRST_BLOCKER}" ]]; then
    if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
      printf '\n'
      dev_print_wrapped "${FIRST_BLOCKER}" "${C_BRAND:-}Start here${C_RESET:-}  " "  " "${TERM_WIDTH}"
      dev_print_wrapped "${FIRST_FIX}" "  " "  " "${TERM_WIDTH}"
    else
      printf '\n%sStart here%s  %s\n  %s\n' "${C_BRAND:-}" "${C_RESET:-}" "${FIRST_BLOCKER}" "${FIRST_FIX}"
    fi
  fi

  if [[ "${DOCTOR_FAIL}" -gt 0 ]]; then
    exit 1
  fi
  exit 0
}
