# shellcheck shell=bash
# Preflight checks, build plan, binaries, frontend staging and dev-home generation.
set -euo pipefail

# Standalone callers (tests) source this module without dev-terminal.sh; keep progress hooks inert.
if ! declare -F dev_now_ms >/dev/null 2>&1; then
  dev_now_ms() { printf '0'; }
fi
if ! declare -F dev_record_image_time >/dev/null 2>&1; then
  dev_record_image_time() { :; }
fi
if ! declare -F dev_stage_finish >/dev/null 2>&1; then
  dev_stage_finish() {
    local out_var="$3"
    printf -v "${out_var}_MS" '%s' "0"
    printf -v "${out_var}_TEXT" '%s' ""
  }
fi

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
    step "Runtime"
    if ! choose_runtime; then
      die "${RUNTIME_REASON}" "${RUNTIME_NEXT}"
    fi
    RUNTIME_RESOLVED=1
  fi
  if [[ -n "${RUNTIME_WARNING}" ]]; then
    printf 'dev: warning: %s\n' "${RUNTIME_WARNING}" >&2
  fi
  if [[ "${BUILD_ONLY}" -eq 0 && ( "${SUBCMD}" == "run" || "${SUBCMD}" == "bootstrap" ) ]]; then
    preflight_port
  fi
  preflight_python
  preflight_runtime_libs
  preflight_cache
  preflight_git
  preflight_home
}

# ---------------------------------------------------------------------------
# Cache identity
# ---------------------------------------------------------------------------

workspace_canonical_root() {
  if declare -F canonical_path >/dev/null 2>&1; then
    canonical_path "${ROOT}"
  elif command -v realpath >/dev/null 2>&1; then
    realpath -m -- "${ROOT}"
  elif command -v readlink >/dev/null 2>&1; then
    readlink -f -- "${ROOT}" 2>/dev/null || readlink -m -- "${ROOT}"
  else
    (cd "${ROOT}" && pwd -P)
  fi
}

file_fingerprint() {
  local file="$1" out=""
  if [[ ! -f "${file}" ]]; then
    printf 'missing'
    return 0
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    out="$(sha256sum "${file}" 2>/dev/null | awk '{print $1}' || true)"
  elif command -v cksum >/dev/null 2>&1; then
    out="$(cksum "${file}" 2>/dev/null | awk '{print $1 "-" $2}' || true)"
  else
    out="$(wc -c < "${file}" 2>/dev/null | tr -d ' ' || true)"
  fi
  printf '%s' "${out:-missing}"
}

workspace_blood_version() {
  if [[ -n "${BLOOD_VERSION:-}" ]]; then
    printf '%s' "${BLOOD_VERSION}"
    return 0
  fi
  local pin="${ROOT}/tools/blood/toolchain.env"
  if [[ -f "${pin}" ]]; then
    sed -n 's/^BLOOD_VERSION=//p' "${pin}" | head -n 1 || true
  fi
}

workspace_toolchain_identity() {
  local mode="${RUNTIME:-unknown}" image="-"
  if [[ "${mode}" == "docker" ]]; then
    image="${BLOOD_IMAGE:-unknown}"
  fi
  printf 'mode=%s;image=%s;blood_pin=%s;node_pin=%s' \
    "${mode}" "${image}" \
    "$(file_fingerprint "${ROOT}/tools/blood/toolchain.env")" \
    "$(file_fingerprint "${ROOT}/tools/node-toolchain.env")"
}

cache_identity_block() {
  local platform
  platform="$(uname -s 2>/dev/null || printf unknown)/$(uname -m 2>/dev/null || printf unknown)"
  printf '# zerodeck-cache-identity v1\n'
  printf 'workspace=%s\n' "$(workspace_canonical_root)"
  printf 'blood_version=%s\n' "$(workspace_blood_version)"
  printf 'platform=%s\n' "${platform}"
  printf 'toolchain=%s\n' "$(workspace_toolchain_identity)"
  printf '# inputs\n'
}

# ---------------------------------------------------------------------------
# Build and dev-home preparation
# ---------------------------------------------------------------------------

tcp_open() {
  (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null
}

ensure_blood_image() {
  [[ "${RUNTIME}" == "docker" ]] || return 0
  if ! docker image inspect "${BLOOD_IMAGE}" >/dev/null 2>&1; then
    printf 'dev: building pinned Blood image %s from tools/blood/Dockerfile (about 1.5 GB)...\n' "${BLOOD_IMAGE}" >&2
    ensure_free_space "${ROOT}" 2097152 "Docker image ${BLOOD_IMAGE}"
    local build_start
    build_start="$(dev_now_ms)"
    if ! docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
      -t "${BLOOD_IMAGE}" -f "${ROOT}/tools/blood/Dockerfile" "${ROOT}/tools/blood"; then
      die "failed to build Blood image ${BLOOD_IMAGE}" "check network access and tools/blood/Dockerfile, or install Blood ${BLOOD_VERSION} on PATH"
    fi
    dev_record_image_time "${build_start}" "Blood image build"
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
  local build_start
  build_start="$(dev_now_ms)"
  if ! docker build "${build_args[@]}" --target frontend-build \
    -t "${FRONTEND_IMAGE}" -f "${ROOT}/Dockerfile" "${ROOT}"; then
    die "failed to build frontend image ${FRONTEND_IMAGE}: check that the Docker daemon is reachable and inspect the build output above" "install Node.js >= 26 and pnpm@${PNPM_VERSION} on the host, use --native, or build ${FRONTEND_IMAGE} manually"
  fi
  dev_record_image_time "${build_start}" "Frontend image build"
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

BLOOD_BUILD_TARGETS=(zerodeckd zerodeck zerodeckctl)
BLOOD_BUILD_MAINS=(daemon.main zerodeck_cli.main controller.main)
BLOOD_BUILD_PLAN=()
BLOOD_BUILD_NEEDED=()
BLOOD_BUILD_INPUTS=""
BLOOD_BUILD_MANIFEST=""

blood_input_files() {
  local path
  while IFS= read -r -d '' path; do
    [[ -n "${path}" ]] || continue
    printf '%s\n' "${path#"${ROOT}/"}"
  done < <(find "${ROOT}/apps" "${ROOT}/packages" \
    "${ROOT}/workspace.blood" "${ROOT}/package.lock" \
    ! -path '*/__pycache__/*' ! -name '*.pyc' \
    -type f -print0 2>/dev/null || true) | LC_ALL=C sort -u
}

# Cache manifest lives beside the binaries in the dev home, outside any served path.
blood_build_manifest_path() {
  printf '%s/blood-build.inputs' "${HOME_DIR}/bin"
}

blood_build_manifest_content() {
  cache_identity_block
  if [[ -n "${BLOOD_BUILD_INPUTS}" ]]; then
    printf '%s\n' "${BLOOD_BUILD_INPUTS}"
  fi
}

compute_blood_build_plan() {
  local latest="" target out state i rel path manifest stored="" current="" manifest_changed=0
  manifest="$(blood_build_manifest_path)"
  BLOOD_BUILD_MANIFEST="${manifest}"
  BLOOD_BUILD_INPUTS="$(blood_input_files)"
  if [[ "${FORCE_REBUILD}" -ne 1 ]]; then
    if [[ ! -f "${manifest}" ]]; then
      manifest_changed=1
    else
      stored="$(< "${manifest}")"
      current="$(blood_build_manifest_content)"
      if [[ "${current}" != "${stored}" ]]; then
        manifest_changed=1
      fi
    fi
    while IFS= read -r rel; do
      [[ -n "${rel}" ]] || continue
      path="${ROOT}/${rel}"
      if [[ -z "${latest}" || "${path}" -nt "${latest}" ]]; then
        latest="${path}"
      fi
    done <<< "${BLOOD_BUILD_INPUTS}"
  fi
  BLOOD_BUILD_PLAN=()
  BLOOD_BUILD_NEEDED=()
  for i in "${!BLOOD_BUILD_TARGETS[@]}"; do
    target="${BLOOD_BUILD_TARGETS[$i]}"
    out="${HOME_DIR}/bin/${target}"
    if [[ "${FORCE_REBUILD}" -eq 1 || ! -f "${out}" || "${manifest_changed}" -eq 1 || ( -n "${latest}" && "${latest}" -nt "${out}" ) ]]; then
      state="rebuild"
      BLOOD_BUILD_NEEDED+=("${target}")
    else
      state="cached"
    fi
    BLOOD_BUILD_PLAN+=("${target}=${state}")
  done
}

write_blood_build_manifest() {
  local manifest="${BLOOD_BUILD_MANIFEST:-}" tmp
  if [[ -z "${manifest}" ]]; then
    manifest="$(blood_build_manifest_path)"
  fi
  mkdir -p "${HOME_DIR}/bin" || return 1
  tmp="${manifest}.tmp.$$"
  if ! blood_build_manifest_content > "${tmp}"; then
    rm -f "${tmp}"
    return 1
  fi
  mv -f "${tmp}" "${manifest}"
}

prepare_home() {
  mkdir -p "${HOME_DIR}/bin" "${HOME_DIR}/plugins" \
    "${HOME_DIR}/data" "${HOME_DIR}/settings" "${HOME_DIR}/logs" "${HOME_DIR}/update-root" \
    || die "cannot create dev home ${HOME_DIR}" "pass --home DIR pointing to a writable directory"
}

# Print per-component reuse markers on TTY and record counts for the final summary.
print_blood_build_markers() {
  local entry target state word
  BUILD_CACHED_COUNT=0
  BUILD_BUILT_COUNT=0
  for entry in "${BLOOD_BUILD_PLAN[@]}"; do
    target="${entry%%=*}"
    state="${entry#*=}"
    if [[ "${state}" == "cached" ]]; then
      word="cached"
      BUILD_CACHED_COUNT=$(( BUILD_CACHED_COUNT + 1 ))
    else
      word="built"
      BUILD_BUILT_COUNT=$(( BUILD_BUILT_COUNT + 1 ))
    fi
    if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
      printf '  %s %s\n' "${target}" "${word}"
    fi
  done
}

prepare_binaries() {
  local target main target_prefix plan_line target_list="" i
  compute_blood_build_plan
  plan_line="${BLOOD_BUILD_PLAN[*]}"
  printf 'dev: build plan: %s\n' "${plan_line}"
  if [[ ${#BLOOD_BUILD_NEEDED[@]} -eq 0 ]]; then
    print_blood_build_markers
    printf 'dev: binaries up to date in %s/bin\n' "${HOME_DIR}"
    return 0
  fi
  for target in "${BLOOD_BUILD_NEEDED[@]}"; do
    if [[ -n "${target_list}" ]]; then target_list+=", "; fi
    target_list+="${target}"
  done
  ensure_blood_image
  require_cache_writable
  printf 'dev: building %s (%s)...\n' "${target_list}" "${RUNTIME}"
  (cd "${ROOT}" && run_blood pkg fetch) || die "blood pkg fetch failed" "check network access or seed the Blood cache"
  target_prefix="${HOME_DIR}/bin"
  if [[ "${RUNTIME}" == "docker" ]]; then target_prefix="/dev-home/bin"; fi
  for target in "${BLOOD_BUILD_NEEDED[@]}"; do
    main=""
    for i in "${!BLOOD_BUILD_TARGETS[@]}"; do
      if [[ "${BLOOD_BUILD_TARGETS[$i]}" == "${target}" ]]; then
        main="${BLOOD_BUILD_MAINS[$i]}"
        break
      fi
    done
    run_blood build "${main}" -o "${target_prefix}/${target}" \
      || die "failed to build ${main}" "run ./scripts/dev check"
  done
  write_blood_build_manifest \
    || die "cannot write the Blood build input manifest at ${BLOOD_BUILD_MANIFEST}" "check write permissions on ${HOME_DIR}/bin"
  print_blood_build_markers
  printf 'dev: built binaries in %s/bin\n' "${HOME_DIR}"
}

# Build outputs that must never be copied into the frontend staging tree or treated as inputs.
FRONTEND_STAGE_EXCLUDES=(
  node_modules
  dist
  dist-e2e
  .astro
  .vite
  coverage
  test-results
  playwright-report
)

# Single source of truth for the root files staged alongside frontend/ and watched for
# cache invalidation. Root tsconfig*.json files are appended dynamically by the helpers below.
FRONTEND_ROOT_INPUTS=(
  package.json
  pnpm-workspace.yaml
  pnpm-lock.yaml
  tsconfig.base.json
  tools/blood/toolchain.env
  tools/node-toolchain.env
)

frontend_root_inputs() {
  local rel path
  for rel in "${FRONTEND_ROOT_INPUTS[@]}"; do
    if [[ -f "${ROOT}/${rel}" ]]; then
      printf '%s\n' "${rel}"
    fi
  done
  for path in "${ROOT}"/tsconfig*.json; do
    [[ -f "${path}" ]] || continue
    rel="${path#"${ROOT}/"}"
    if [[ "${rel}" == "tsconfig.base.json" ]]; then
      continue
    fi
    printf '%s\n' "${rel}"
  done
  return 0
}

frontend_input_files() {
  local path exclude
  local prune=( -name '*.tsbuildinfo' )
  for exclude in "${FRONTEND_STAGE_EXCLUDES[@]}"; do
    prune+=( -o -path "${ROOT}/frontend/${exclude}" )
  done
  {
    frontend_root_inputs
    while IFS= read -r path; do
      [[ -n "${path}" ]] || continue
      printf '%s\n' "${path#"${ROOT}/"}"
    done < <(find "${ROOT}/frontend" -mindepth 1 \( "${prune[@]}" \) -prune \
      -o \( -type f -o -type l \) -print 2>/dev/null)
  } | LC_ALL=C sort -u
}

# Cache manifest lives beside the built directory so it is never served by the daemon.
frontend_manifest_path() {
  printf '%s.inputs' "${1%/}"
}

frontend_manifest_content() {
  local inputs="$1"
  cache_identity_block
  if [[ -n "${inputs}" ]]; then
    printf '%s\n' "${inputs}"
  fi
}

write_frontend_manifest() {
  local out="$1" manifest tmp inputs=""
  manifest="$(frontend_manifest_path "${out}")"
  mkdir -p "${out}" || return 1
  rm -f "${out}/.zerodeck-frontend-inputs"
  tmp="${manifest}.tmp.$$"
  if ! inputs="$(frontend_input_files)"; then
    rm -f "${tmp}"
    return 1
  fi
  if ! frontend_manifest_content "${inputs}" > "${tmp}"; then
    rm -f "${tmp}"
    return 1
  fi
  mv -f "${tmp}" "${manifest}"
}

frontend_stale() {
  local out="$1" manifest inputs current rel
  manifest="$(frontend_manifest_path "${out}")"
  if [[ ! -f "${out}/index.js" ]]; then return 0; fi
  if [[ "${FORCE_REBUILD}" -eq 1 ]]; then return 0; fi
  if [[ ! -f "${manifest}" ]]; then return 0; fi
  inputs="$(frontend_input_files)" || return 0
  current="$(frontend_manifest_content "${inputs}")"
  if [[ "${current}" != "$(< "${manifest}")" ]]; then
    return 0
  fi
  while IFS= read -r rel; do
    [[ -n "${rel}" ]] || continue
    if [[ "${ROOT}/${rel}" -nt "${out}/index.js" ]]; then
      return 0
    fi
  done <<< "${inputs}"
  return 1
}

stage_frontend_sources() {
  local stage="$1" exclude rel
  local tar_args=(--exclude='*.tsbuildinfo')
  for exclude in "${FRONTEND_STAGE_EXCLUDES[@]}"; do
    tar_args+=("--exclude=frontend/${exclude}")
  done
  rm -rf "${stage}"
  mkdir -p "${stage}"
  while IFS= read -r rel; do
    [[ -n "${rel}" ]] || continue
    mkdir -p "${stage}/$(dirname "${rel}")"
    cp "${ROOT}/${rel}" "${stage}/${rel}"
  done < <(frontend_root_inputs)
  # Copy only the frontend sources: tar filters build outputs before writing them while
  # preserving hidden files, symlinks and read-only checkouts.
  tar -C "${ROOT}" -cf - "${tar_args[@]}" frontend | tar -C "${stage}" -xf - \
    || die "failed to stage frontend sources" "check read permissions on ${ROOT}/frontend"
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
    FRONTEND_STATE="skipped"
    printf 'dev: frontend build skipped (--no-frontend)\n'
    return 0
  fi
  local out_dir use_repo_out=0 manifest=""
  if [[ "${HOME_SET}" -eq 1 || "${REPO_WRITABLE}" -eq 0 ]]; then
    out_dir="${HOME_DIR}/frontend-dist"
  else
    out_dir="${ROOT}/frontend/dist"
    use_repo_out=1
  fi
  if ! frontend_stale "${out_dir}"; then
    FRONTEND_DIR="${out_dir}"
    FRONTEND_EXPECTED=1
    FRONTEND_STATE="cached"
    if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
      printf '  frontend cached\n'
    fi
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
  manifest="$(frontend_manifest_path "${out_dir}")"
  write_frontend_manifest "${out_dir}" \
    || die "cannot write the frontend cache manifest at ${manifest}" "check write permissions on $(dirname "${manifest}")"
  FRONTEND_STATE="built"
  if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
    printf '  frontend built\n'
  fi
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
  local stage_start
  step "Dev home"
  printf 'dev: dev home: %s\n' "$(dim "${HOME_DIR}")"
  prepare_home
  init_cache
  stage_start="$(dev_now_ms)"
  step "Build"
  prepare_binaries
  dev_stage_finish "Build" "${stage_start}" "BUILD_TIME"
  stage_start="$(dev_now_ms)"
  step "Frontend"
  prepare_frontend
  if [[ "${FRONTEND_STATE}" != "skipped" ]]; then
    dev_stage_finish "Frontend" "${stage_start}" "FRONTEND_TIME"
  else
    FRONTEND_TIME_MS=0
    FRONTEND_TIME_TEXT=""
  fi
  step "Environment"
  prepare_demo_plugin
  write_dev_env
  write_zd_wrapper
  release_lock
}

prepare_all() {
  preflight_all
  prepare_after_preflight
}
