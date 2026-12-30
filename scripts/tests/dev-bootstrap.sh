#!/usr/bin/env bash
# Bootstrap, diagnostics and doctor checks for scripts/dev (no build required).
#
# Runs as a non-root user with a scratch HOME/XDG tree inside the pinned dev or Blood image.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
DEV="${ROOT}/scripts/dev"
DEV_SH="${ROOT}/scripts/dev.sh"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/zd-dev-bootstrap.XXXXXX")"
PIDS=()
BASE_PATH="/usr/bin:/bin"
DOT="$(printf '\xc2\xb7')"
RC=0
OUT=""

cleanup() {
  local pid
  for pid in "${PIDS[@]:-}"; do
    if [[ -n "${pid}" ]]; then kill -KILL "${pid}" 2>/dev/null || true; fi
  done
  chmod -R u+rwX "${WORK}" 2>/dev/null || true
  rm -rf "${WORK}"
}
trap cleanup EXIT

fail() {
  printf 'dev-bootstrap: FAIL: %s\n' "$1" >&2
  if [[ -n "${OUT}" ]]; then printf '%s\n' "${OUT}" | tail -n 40 >&2; fi
  exit 1
}

run_capture() {
  local outfile="$1"; shift
  set +e
  "$@" >"${outfile}" 2>&1
  RC=$?
  set -e
  OUT="$(cat "${outfile}")"
}

assert_mentions() {
  local needle
  for needle in "$@"; do
    [[ "${OUT}" == *"${needle}"* ]] || fail "output missing '${needle}'"
  done
}

assert_not_mentions() {
  local needle
  for needle in "$@"; do
    [[ "${OUT}" != *"${needle}"* ]] || fail "output unexpectedly contains '${needle}'"
  done
}

make_home() {
  local home="$1"
  mkdir -p "${home}"
  printf '[safe]\n\tdirectory = *\n' > "${home}/.gitconfig"
}

base_env() {
  local home="$1" path="$2"; shift 2
  env -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME \
    -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE \
    -u ZERODECK_NODE_TARBALL -u ZERODECK_PNPM_TARBALL -u ZERODECK_FRONTEND_IMAGE \
    -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
    HOME="${home}" XDG_CACHE_HOME="${home}/.cache" XDG_DATA_HOME="${home}/.local/share" \
    XDG_STATE_HOME="${home}/.local/state" PATH="${path}" "$@"
}

find_free_port() {
  local port=$((20000 + ($$ % 20000))) attempt=0
  while (( attempt < 200 )); do
    if ! (exec 3<>"/dev/tcp/127.0.0.1/${port}") 2>/dev/null; then
      printf '%s' "${port}"
      return 0
    fi
    port=$((port + 1))
    attempt=$((attempt + 1))
  done
  return 1
}

write_fake_blood() {
  local path="$1"
  mkdir -p "$(dirname "${path}")"
  cat > "${path}" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "blood 0.0.28 (fake)"
  exit 0
fi
if [ "${1:-}" = "pkg" ]; then
  echo "pkg ${BLOOD_STD_STORE:-}" >> "${FAKE_BLOOD_LOG:-/dev/null}"
  exit 0
fi
if [ "${1:-}" = "build" ]; then
  echo "build ${BLOOD_STD_STORE:-} $*" >> "${FAKE_BLOOD_LOG:-/dev/null}"
  shift
  while [ $# -gt 0 ]; do
    if [ "$1" = "-o" ]; then
      shift
      mkdir -p "$(dirname "$1")"
      printf '#!/bin/sh\nexit 0\n' > "$1"
      chmod +x "$1"
    fi
    shift
  done
  exit 0
fi
exit 0
EOF
  chmod +x "${path}"
}

make_filtered_bin() {
  local dir="$1"; shift
  local excludes=("$@")
  mkdir -p "${dir}"
  local f base skip ex
  for f in /usr/bin/*; do
    base="${f##*/}"
    skip=0
    for ex in "${excludes[@]}"; do
      case "${base}" in
        ${ex}) skip=1 ;;
      esac
    done
    if [[ "${skip}" -eq 0 ]]; then
      ln -s "${f}" "${dir}/${base}" 2>/dev/null || true
    fi
  done
}

# --- Canonical entrypoint parity -------------------------------------------------------------
help_dev="$("${DEV}" --help 2>&1)" || fail "scripts/dev --help failed"
help_sh="$("${DEV_SH}" --help 2>&1)" || fail "scripts/dev.sh --help failed"
[[ "${help_dev}" == "${help_sh}" ]] || fail "scripts/dev and scripts/dev.sh --help differ"
[[ "${help_dev}" == *"./scripts/dev"* && "${help_dev}" == *"bootstrap"* ]] || fail "--help does not document canonical entrypoint and bootstrap"
[[ ! -e "${ROOT}/scripts/dev-run.sh" ]] || fail "legacy scripts/dev-run.sh shim still exists"
set +e
legacy_out="$("${ROOT}/scripts/dev-run.sh" --help 2>&1)"
legacy_rc=$?
set -e
[[ "${legacy_rc}" -ne 0 ]] || fail "removed scripts/dev-run.sh shim unexpectedly succeeded"
[[ "${legacy_out}" == *"No such file or directory"* || "${legacy_out}" == *"not found"* ]] \
  || fail "scripts/dev-run.sh did not fail as an unknown file: ${legacy_out}"

# --- Runtime failure diagnostics (five distinct cases) ---------------------------------------
no_runtime_home="${WORK}/home-no-runtime"
make_home "${no_runtime_home}"
out_file="${WORK}/out-no-runtime"
run_capture "${out_file}" base_env "${no_runtime_home}" "${BASE_PATH}" \
  "${DEV}" --home "${no_runtime_home}/devhome" setup --no-frontend --no-demo-plugin
[[ "${RC}" -eq 1 ]] || fail "no-runtime expected exit 1, got ${RC}"
assert_mentions "no Blood 0.0.28 on PATH" "no Docker CLI on PATH" "next:" "doctor"
assert_not_mentions "pass --native"
[[ ! -e "${no_runtime_home}/devhome" ]] || fail "failed preflight created the dev home"

wrong_dir="${WORK}/wrong-blood"
mkdir -p "${wrong_dir}"
cat > "${wrong_dir}/blood" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "blood 0.0.24 (test)"; fi
EOF
chmod +x "${wrong_dir}/blood"
wrong_home="${WORK}/home-wrong-blood"
make_home "${wrong_home}"
run_capture "${out_file}" base_env "${wrong_home}" "${wrong_dir}:${BASE_PATH}" \
  "${DEV}" --home "${wrong_home}/devhome" setup --no-frontend --no-demo-plugin
[[ "${RC}" -eq 1 ]] || fail "wrong-version expected exit 1, got ${RC}"
assert_mentions "host Blood is 0.0.24, need 0.0.28" "next:"
[[ ! -e "${wrong_home}/devhome" ]] || fail "wrong-version preflight created the dev home"

docker_missing_home="${WORK}/home-docker-missing"
make_home "${docker_missing_home}"
run_capture "${out_file}" base_env "${docker_missing_home}" "${BASE_PATH}" \
  "${DEV}" --docker --home "${docker_missing_home}/devhome" setup --no-frontend --no-demo-plugin
[[ "${RC}" -eq 1 ]] || fail "missing docker CLI expected exit 1, got ${RC}"
assert_mentions "docker CLI not found on PATH" "next:"

docker_down_dir="${WORK}/docker-down"
mkdir -p "${docker_down_dir}"
cat > "${docker_down_dir}/docker" <<'EOF'
#!/bin/sh
echo "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?" >&2
exit 1
EOF
chmod +x "${docker_down_dir}/docker"
docker_down_home="${WORK}/home-docker-down"
make_home "${docker_down_home}"
run_capture "${out_file}" base_env "${docker_down_home}" "${docker_down_dir}:${BASE_PATH}" \
  "${DEV}" --docker --home "${docker_down_home}/devhome" setup --no-frontend --no-demo-plugin
[[ "${RC}" -eq 1 ]] || fail "docker daemon down expected exit 1, got ${RC}"
assert_mentions "daemon is not reachable" "Cannot connect to the Docker daemon" "next:"

docker_denied_dir="${WORK}/docker-denied"
mkdir -p "${docker_denied_dir}"
cat > "${docker_denied_dir}/docker" <<'EOF'
#!/bin/sh
echo "permission denied while trying to connect to the docker API at unix:///var/run/docker.sock" >&2
exit 1
EOF
chmod +x "${docker_denied_dir}/docker"
docker_denied_home="${WORK}/home-docker-denied"
make_home "${docker_denied_home}"
run_capture "${out_file}" base_env "${docker_denied_home}" "${docker_denied_dir}:${BASE_PATH}" \
  "${DEV}" --docker --home "${docker_denied_home}/devhome" setup --no-frontend --no-demo-plugin
[[ "${RC}" -eq 1 ]] || fail "docker permission denied expected exit 1, got ${RC}"
assert_mentions "permission denied" "docker group" "next:"

# --- --docker selects Docker; --native never invokes Docker ----------------------------------
docker_ok_dir="${WORK}/docker-ok"
mkdir -p "${docker_ok_dir}"
cat > "${docker_ok_dir}/docker" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "info" ]; then exit 0; fi
if [ "${1:-}" = "image" ] && [ "${2:-}" = "inspect" ]; then exit 1; fi
exit 1
EOF
chmod +x "${docker_ok_dir}/docker"
docker_ok_home="${WORK}/home-docker-ok"
make_home "${docker_ok_home}"
run_capture "${out_file}" base_env "${docker_ok_home}" "${docker_ok_dir}:${BASE_PATH}" \
  "${DEV}" --docker --home "${docker_ok_home}/devhome" --port "$(find_free_port)" doctor
[[ "${RC}" -eq 0 ]] || fail "--docker doctor with reachable daemon exited ${RC}"
assert_mentions "[ok]   runtime: docker"

fake_blood_dir="${WORK}/fake-blood"
write_fake_blood "${fake_blood_dir}/blood"
force_home="${WORK}/home-docker-force"
make_home "${force_home}"
force_port="$(find_free_port)"
run_capture "${out_file}" base_env "${force_home}" "${docker_ok_dir}:${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --docker --home "${force_home}/devhome" --port "${force_port}" doctor
[[ "${RC}" -eq 0 ]] || fail "--docker doctor with host Blood and Docker expected exit 0, got ${RC}"
assert_mentions "[ok]   runtime: docker"
poison_dir="${WORK}/poison-docker"
mkdir -p "${poison_dir}"
cat > "${poison_dir}/docker" <<'EOF'
#!/bin/sh
if [ -n "${DOCKER_MARKER:-}" ]; then : > "${DOCKER_MARKER}"; fi
exit 99
EOF
chmod +x "${poison_dir}/docker"
marker="${WORK}/docker-invoked"
fake_log="${WORK}/fake-blood.log"
native_home="${WORK}/home-native"
make_home "${native_home}"
port="$(find_free_port)"
rm -f "${marker}" "${out_file}"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u GIT_CONFIG_GLOBAL \
  HOME="${native_home}" XDG_CACHE_HOME="${native_home}/.cache" XDG_DATA_HOME="${native_home}/.local/share" \
  XDG_STATE_HOME="${native_home}/.local/state" PATH="${poison_dir}:${fake_blood_dir}:${BASE_PATH}" \
  DOCKER_MARKER="${marker}" FAKE_BLOOD_LOG="${fake_log}" \
  "${DEV}" --native --home "${native_home}/devhome" --port "${port}" --no-frontend --no-demo-plugin run --build-only
[[ "${RC}" -eq 0 ]] || fail "--native build-only exited ${RC}"
[[ ! -e "${marker}" ]] || fail "--native invoked docker"
[[ -x "${native_home}/devhome/bin/zerodeckd" ]] || fail "fake build did not create binaries"
grep -q '^export ZERODECK_READY_URL=' "${native_home}/devhome/dev.env" || fail "dev.env missing ZERODECK_READY_URL"
grep -q "http://127.0.0.1:${port}" "${native_home}/devhome/dev.env" || fail "dev.env READY_URL has wrong port"
grep -q '^export ZERODECK_PYTHON_BIN=' "${native_home}/devhome/dev.env" || fail "dev.env missing ZERODECK_PYTHON_BIN"
if grep -q 'ZERODECK_DEV_PORT' "${native_home}/devhome/dev.env"; then fail "dev.env still exports dead ZERODECK_DEV_PORT"; fi
[[ ! -e "${native_home}/devhome/homebrew" ]] || fail "unused homebrew directory was created"
grep -q ' build ' "${fake_log}" || fail "fake Blood build was not called"

# --native must fail clearly (without Docker) when the host frontend toolchain is absent.
frontend_home="${WORK}/home-native-frontend"
make_home "${frontend_home}"
marker2="${WORK}/docker-invoked-frontend"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_NODE_TARBALL -u ZERODECK_PNPM_TARBALL -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL \
  HOME="${frontend_home}" XDG_CACHE_HOME="${frontend_home}/.cache" XDG_DATA_HOME="${frontend_home}/.local/share" \
  XDG_STATE_HOME="${frontend_home}/.local/state" PATH="${poison_dir}:${fake_blood_dir}:${BASE_PATH}" \
  DOCKER_MARKER="${marker2}" FAKE_BLOOD_LOG="${fake_log}" \
  "${DEV}" --native --home "${frontend_home}/devhome" --port "${port}" --no-demo-plugin setup
[[ "${RC}" -eq 1 ]] || fail "--native without frontend toolchain expected exit 1, got ${RC}"
assert_mentions "frontend build requires" "native mode never invokes Docker" "--no-frontend" "doctor"
[[ ! -e "${marker2}" ]] || fail "--native frontend step invoked docker"

marker3="${WORK}/docker-invoked-doctor"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u GIT_CONFIG_GLOBAL \
  HOME="${native_home}" XDG_CACHE_HOME="${native_home}/.cache" XDG_DATA_HOME="${native_home}/.local/share" \
  XDG_STATE_HOME="${native_home}/.local/state" PATH="${poison_dir}:${fake_blood_dir}:${BASE_PATH}" \
  DOCKER_MARKER="${marker3}" FAKE_BLOOD_LOG="${fake_log}" \
  "${DEV}" --native --home "${native_home}/devhome" --port "${port}" doctor
[[ ! -e "${marker3}" ]] || fail "--native doctor invoked docker"

# --- Build-only runs ignore a busy port; launching still checks it before build ---------------
busy_port="$(find_free_port)"
python3 - "${busy_port}" <<'PY' &
import socket, sys, time
sock = socket.socket()
sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
sock.bind(("127.0.0.1", int(sys.argv[1])))
sock.listen(1)
time.sleep(30)
PY
listener=$!
PIDS+=("${listener}")
for _ in $(seq 1 50); do
  if (exec 3<>"/dev/tcp/127.0.0.1/${busy_port}") 2>/dev/null; then break; fi
  sleep 0.05
done
port_build_home="${WORK}/home-port-build-only"
make_home "${port_build_home}"
run_capture "${out_file}" base_env "${port_build_home}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${port_build_home}/devhome" --port "${busy_port}" --no-frontend --no-demo-plugin run --build-only
[[ "${RC}" -eq 0 ]] || fail "run --build-only with busy port expected exit 0, got ${RC}"
assert_not_mentions "already in use"
[[ -x "${port_build_home}/devhome/bin/zerodeckd" ]] || fail "run --build-only with busy port did not build binaries"
port_boot_home="${WORK}/home-port-bootstrap-build-only"
make_home "${port_boot_home}"
run_capture "${out_file}" base_env "${port_boot_home}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${port_boot_home}/devhome" --port "${busy_port}" --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 0 ]] || fail "bootstrap --build-only with busy port expected exit 0, got ${RC}"
assert_not_mentions "already in use"
port_home="${WORK}/home-port"
make_home "${port_home}"
run_capture "${out_file}" base_env "${port_home}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${port_home}/devhome" --port "${busy_port}" --no-frontend --no-demo-plugin run
[[ "${RC}" -eq 1 ]] || fail "busy port launch expected exit 1, got ${RC}"
assert_mentions "already in use" "--port 1338" "doctor"
assert_not_mentions "building zerodeckd"
[[ ! -e "${port_home}/devhome" ]] || fail "port preflight created the dev home before failing"

# --- Cache write/ownership hardening ----------------------------------------------------------
if [[ "$(id -u)" -ne 0 ]]; then
  cache_home="${WORK}/home-cache-ro"
  make_home "${cache_home}"
  mkdir -p "${cache_home}/.cache/blood"
  chmod 0555 "${cache_home}/.cache/blood"
  run_capture "${out_file}" base_env "${cache_home}" "${fake_blood_dir}:${BASE_PATH}" \
    "${DEV}" --native --home "${cache_home}/devhome" --no-frontend --no-demo-plugin setup
  chmod 0755 "${cache_home}/.cache/blood"
  [[ "${RC}" -eq 1 ]] || fail "read-only cache expected exit 1, got ${RC}"
  assert_mentions "cannot use Blood cache" "ZERODECK_BLOOD_CACHE" "doctor" \
    "chown -R \"$(id -u):$(id -g)\" \"${cache_home}/.cache/blood\""
  assert_not_mentions "zerodeck-dev.lock: Permission denied"
  [[ ! -e "${cache_home}/devhome" ]] || fail "cache preflight created the dev home before failing"

  # A root-owned sticky world-writable parent such as /tmp is a valid cache parent.
  sticky_home="${WORK}/home-sticky-cache"
  make_home "${sticky_home}"
  sticky_cache="/tmp/zd-direct-cache-$$-${RANDOM}"
  rm -rf "${sticky_cache}"
  run_capture "${out_file}" base_env "${sticky_home}" "${fake_blood_dir}:${BASE_PATH}" \
    ZERODECK_BLOOD_CACHE="${sticky_cache}" \
    "${DEV}" --native --home "${sticky_home}/devhome" --port "$(find_free_port)" doctor
  rm -rf "${sticky_cache}"
  assert_mentions "[ok]   blood cache: ${sticky_cache} writable"
  [[ "${OUT}" != *"[fail] blood cache"* ]] || fail "sticky /tmp cache parent was rejected"

  # A non-sticky root-owned parent fails and the fix hint omits the unsafe system chown.
  if [[ -w / ]]; then
    mkdir -p "${WORK}/readonly-parent"
    chmod 0555 "${WORK}/readonly-parent"
    bad_parent_cache="${WORK}/readonly-parent/cache"
  else
    bad_parent_cache="/zerodeck-direct-cache-$$"
  fi
  run_capture "${out_file}" base_env "${sticky_home}" "${fake_blood_dir}:${BASE_PATH}" \
    ZERODECK_BLOOD_CACHE="${bad_parent_cache}" \
    "${DEV}" --native --home "${sticky_home}/devhome" --port "$(find_free_port)" doctor
  assert_mentions "[fail] blood cache:" "is not writable" "set ZERODECK_BLOOD_CACHE=<writable-dir>"
  assert_not_mentions "chown -R"

  # A failing cache path outside HOME also recommends only ZERODECK_BLOOD_CACHE.
  external_cache="${WORK}/external-cache"
  mkdir -p "${external_cache}"
  chmod 0555 "${external_cache}"
  run_capture "${out_file}" base_env "${sticky_home}" "${fake_blood_dir}:${BASE_PATH}" \
    ZERODECK_BLOOD_CACHE="${external_cache}" \
    "${DEV}" --native --home "${sticky_home}/devhome" --port "$(find_free_port)" doctor
  chmod 0755 "${external_cache}"
  assert_mentions "[fail] blood cache:" "is not writable" "set ZERODECK_BLOOD_CACHE=<writable-dir>"
  assert_not_mentions "chown -R"
fi

# --- Doctor output format and exit codes ------------------------------------------------------
doc_home="${WORK}/home-doctor"
make_home "${doc_home}"
doc_port="$(find_free_port)"
run_capture "${out_file}" base_env "${doc_home}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${doc_home}/devhome" --port "${doc_port}" doctor
[[ "${RC}" -eq 0 ]] || fail "doctor with native runtime expected exit 0, got ${RC}"
for section in "Runtime" "Build tools" "Runtime libraries" "Frontend" "Ports" "Steam/QAM" "Dev home" "Network"; do
  grep -qx "${section}" "${out_file}" || fail "doctor output missing section: ${section}"
done
if grep -q '^\[FAIL\]' "${out_file}"; then fail "doctor still prints legacy [FAIL] markers"; fi
awk '
  /^\[ok\]   [A-Za-z0-9._ -]+: / { if (pending) exit 1; ok=1; next }
  /^\[warn\] [A-Za-z0-9._ -]+: / { if (pending) exit 1; pending=1; next }
  /^\[fail\] [A-Za-z0-9._ -]+: / { if (pending) exit 1; pending=1; next }
  /^\[info\] [A-Za-z0-9._ -]+: / { if (pending) exit 1; next }
  /^       fix: / { if (!pending) exit 1; pending=0; next }
  { if (pending) exit 1 }
  END { if (pending || !ok) exit 1 }
' "${out_file}" || fail "doctor status/fix line format is invalid"
summary="$(grep '^doctor: ' "${out_file}" | tail -n 1 || true)"
[[ "${summary}" == doctor:*"${DOT}"*" fail" ]] || fail "doctor summary missing or malformed: '${summary}'"
[[ "${summary}" == *" 0 fail" ]] || fail "doctor with exit 0 still reports failures: '${summary}'"
[[ "${summary}" =~ ^doctor:\ [0-9]+\ ok\ .*\ [0-9]+\ warn\ .*\ [0-9]+\ fail$ ]] || fail "doctor summary does not match contract: '${summary}'"
grep -q '^\[warn\] dev home: ' "${out_file}" || fail "doctor did not warn about the missing dev home"

# Doctor failure: no runtime, and dubious git ownership (exit 128).
fail_home="${WORK}/home-doctor-fail"
make_home "${fail_home}"
fail_port="$(find_free_port)"
run_capture "${out_file}" base_env "${fail_home}" "${BASE_PATH}" \
  "${DEV}" --native --home "${fail_home}/devhome" --port "${fail_port}" doctor
[[ "${RC}" -eq 1 ]] || fail "doctor without runtime expected exit 1, got ${RC}"
assert_mentions "[fail] runtime:" "fix:" "fail"
summary="$(grep '^doctor: ' "${out_file}" | tail -n 1 || true)"
[[ "${summary}" == *" 0 fail" ]] && fail "doctor fail case reported 0 fail: '${summary}'"

# Doctor with native build tools present and no Docker recommends bootstrap, not Distrobox.
native_base="${WORK}/native-base"
make_filtered_bin "${native_base}" docker blood clang 'clang-*' ld.lld lld 'lld-*' 'llvm-*'
native_stub="${WORK}/native-stub"
mkdir -p "${native_stub}" "${WORK}/native-include/openssl"
: > "${WORK}/native-include/openssl/ssl.h"
: > "${WORK}/native-include/sodium.h"
cat > "${native_stub}/clang" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "clang version 18.0.0 (native-stub)"; exit 0; fi
exit 0
EOF
cat > "${native_stub}/ld.lld" <<'EOF'
#!/bin/sh
echo "LLD 18.0.0"
EOF
cat > "${native_stub}/git" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "git version 2.39.0"; exit 0; fi
if [ "${1:-}" = "rev-parse" ]; then echo "true"; exit 0; fi
if [ "${1:-}" = "status" ]; then exit 0; fi
exit 0
EOF
cat > "${native_stub}/pkg-config" <<EOF
#!/bin/sh
if [ "\${1:-}" = "--variable=includedir" ]; then echo "${WORK}/native-include"; exit 0; fi
exit 1
EOF
chmod +x "${native_stub}/clang" "${native_stub}/ld.lld" "${native_stub}/git" \
  "${native_stub}/pkg-config"
tools_home="${WORK}/home-doctor-native-tools"
make_home "${tools_home}"
run_capture "${out_file}" base_env "${tools_home}" "${native_stub}:${native_base}" \
  "${DEV}" --native --home "${tools_home}/devhome" --port "$(find_free_port)" doctor
[[ "${RC}" -eq 1 ]] || fail "doctor without runtime and with native tools expected exit 1, got ${RC}"
assert_mentions "[fail] runtime:" "[ok]   clang" "[ok]   lld" "[ok]   libssl-dev" "[ok]   libsodium-dev"
runtime_fix_line="$(grep -A1 '^\[fail\] runtime:' "${out_file}" | sed -n '2p')"
[[ "${runtime_fix_line}" == *"fix: run ./scripts/dev bootstrap"* ]] \
  || fail "doctor runtime fix with tools present did not recommend bootstrap: '${runtime_fix_line}'"
[[ "${runtime_fix_line}" != *"Distrobox"* ]] \
  || fail "doctor runtime fix with tools present still lists Distrobox prerequisites: '${runtime_fix_line}'"

dubious_git_dir="${WORK}/dubious-git"
mkdir -p "${dubious_git_dir}"
cat > "${dubious_git_dir}/git" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "git version 2.39.0"
  exit 0
fi
echo "fatal: detected dubious ownership in repository at '/workspace'" >&2
exit 128
EOF
chmod +x "${dubious_git_dir}/git"
dubious_home="${WORK}/home-dubious"
make_home "${dubious_home}"
run_capture "${out_file}" base_env "${dubious_home}" "${dubious_git_dir}:${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${dubious_home}/devhome" --port "${fail_port}" doctor
[[ "${RC}" -eq 1 ]] || fail "doctor with dubious git ownership expected exit 1, got ${RC}"
assert_mentions "[fail] git:" "dubious ownership" "safe.directory"

dubious_setup_home="${WORK}/home-dubious-setup"
make_home "${dubious_setup_home}"
run_capture "${out_file}" base_env "${dubious_setup_home}" "${dubious_git_dir}:${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --home "${dubious_setup_home}/devhome" --no-frontend --no-demo-plugin setup
[[ "${RC}" -eq 1 ]] || fail "setup with dubious git ownership expected exit 1, got ${RC}"
assert_mentions "dubious ownership" "safe.directory" "doctor"
[[ ! -e "${dubious_setup_home}/devhome" ]] || fail "dubious-ownership preflight created the dev home"

# --- Single probe per command: doctor spawns each external tool once ---------------------------
probe_bin="${WORK}/probe-bin"
mkdir -p "${probe_bin}"
cat > "${probe_bin}/blood" <<'EOF'
#!/bin/sh
printf 'blood %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--version" ]; then echo "blood 0.0.28 (probe)"; exit 0; fi
exit 0
EOF
cat > "${probe_bin}/clang" <<'EOF'
#!/bin/sh
printf 'clang %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--version" ]; then echo "clang version 18.0.0 (probe)"; exit 0; fi
exit 0
EOF
cat > "${probe_bin}/pkg-config" <<'EOF'
#!/bin/sh
printf 'pkg-config %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--variable=includedir" ]; then echo "/usr/include"; exit 0; fi
exit 1
EOF
cat > "${probe_bin}/node" <<'EOF'
#!/bin/sh
printf 'node %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--version" ]; then echo "v26.0.0"; exit 0; fi
exit 0
EOF
cat > "${probe_bin}/pnpm" <<'EOF'
#!/bin/sh
printf 'pnpm %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--version" ]; then echo "1.0.0"; exit 0; fi
exit 0
EOF
cat > "${probe_bin}/docker" <<'EOF'
#!/bin/sh
printf 'docker %s\n' "$*" >> "${PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "info" ]; then exit 0; fi
exit 1
EOF
chmod +x "${probe_bin}/blood" "${probe_bin}/clang" "${probe_bin}/pkg-config" \
  "${probe_bin}/node" "${probe_bin}/pnpm" "${probe_bin}/docker"
probe_home="${WORK}/home-probe-doctor"
make_home "${probe_home}"
probe_log="${WORK}/probe-doctor.log"
: > "${probe_log}"
run_capture "${out_file}" base_env "${probe_home}" "${probe_bin}:${BASE_PATH}" \
  PROBE_LOG="${probe_log}" "${DEV}" --home "${probe_home}/devhome" \
  --port "$(find_free_port)" doctor
[[ "${RC}" -eq 0 || "${RC}" -eq 1 ]] || fail "probe-count doctor exited ${RC}"
probe_count() {
  grep -c "^$1\$" "${probe_log}" || true
}
[[ "$(probe_count 'blood --version')" -eq 1 ]] \
  || fail "doctor probed host Blood more than once: $(cat "${probe_log}")"
[[ "$(probe_count 'clang --version')" -eq 1 ]] \
  || fail "doctor probed clang more than once: $(cat "${probe_log}")"
[[ "$(grep -c '^pkg-config --variable=includedir ' "${probe_log}" || true)" -eq 2 ]] \
  || fail "doctor probed pkg-config per header instead of once: $(cat "${probe_log}")"
[[ "$(probe_count 'node --version')" -eq 1 ]] \
  || fail "doctor probed node more than once: $(cat "${probe_log}")"
[[ "$(probe_count 'pnpm --version')" -eq 1 ]] \
  || fail "doctor probed pnpm more than once: $(cat "${probe_log}")"
[[ "$(probe_count 'docker info')" -eq 1 ]] \
  || fail "doctor classified Docker more than once: $(cat "${probe_log}")"

user_probe_home="${WORK}/home-probe-user-blood"
make_home "${user_probe_home}"
mkdir -p "${user_probe_home}/.local/share/zerodeck/std-store" \
  "${user_probe_home}/.local/share/zerodeck/bin"
cat > "${user_probe_home}/.local/share/zerodeck/bin/blood" <<'EOF'
#!/bin/sh
printf 'userblood %s\n' "$*" >> "${USER_BLOOD_PROBE_LOG:-/dev/null}"
if [ "${1:-}" = "--version" ]; then echo "blood 0.0.28 (probe)"; exit 0; fi
exit 0
EOF
chmod +x "${user_probe_home}/.local/share/zerodeck/bin/blood"
user_probe_log="${WORK}/probe-user-blood.log"
: > "${user_probe_log}"
run_capture "${out_file}" base_env "${user_probe_home}" "${BASE_PATH}" \
  USER_BLOOD_PROBE_LOG="${user_probe_log}" "${DEV}" --native --home "${user_probe_home}/devhome" \
  --port "$(find_free_port)" doctor
[[ "${RC}" -eq 0 || "${RC}" -eq 1 ]] || fail "user-blood doctor exited ${RC}"
[[ "$(grep -c '^userblood --version$' "${user_probe_log}" || true)" -eq 1 ]] \
  || fail "doctor probed user-space Blood more than once: $(cat "${user_probe_log}")"

# --- xz preflight: doctor and native frontend must fail before any download -------------------
no_xz_bin="${WORK}/no-xz-bin"
make_filtered_bin "${no_xz_bin}" xz xzcat unxz lzma unlzma
[[ ! -e "${no_xz_bin}/xz" ]] || fail "no-xz-bin still contains xz"
xz_doc_home="${WORK}/home-doctor-no-xz"
make_home "${xz_doc_home}"
run_capture "${out_file}" base_env "${xz_doc_home}" "${fake_blood_dir}:${no_xz_bin}" \
  "${DEV}" --native --home "${xz_doc_home}/devhome" --port "$(find_free_port)" doctor
[[ "${RC}" -eq 1 ]] || fail "doctor without xz expected exit 1, got ${RC}"
assert_mentions "[fail] xz:" "fix:" "not found on PATH" "Docker" "Distrobox"
assert_not_mentions "apt install" "pacman" "steamos-readonly"

xz_front_home="${WORK}/home-frontend-no-xz"
make_home "${xz_front_home}"
run_capture "${out_file}" base_env "${xz_front_home}" "${fake_blood_dir}:${no_xz_bin}" \
  "${DEV}" --native --home "${xz_front_home}/devhome" --port "$(find_free_port)" \
  --no-demo-plugin setup
[[ "${RC}" -eq 1 ]] || fail "native frontend without xz expected exit 1, got ${RC}"
assert_mentions "xz is required" "Docker" "Distrobox" "doctor"
assert_not_mentions "downloading pinned Node.js" "apt install" "pacman" "steamos-readonly"
[[ ! -e "${xz_front_home}/.cache/blood/downloads" ]] \
  || fail "native frontend preflight created the downloads directory before checking xz"

# --- Doctor checks free space for DATA_ROOT on a different device -----------------------------
disk_home="${WORK}/home-doctor-disk"
make_home "${disk_home}"
mkdir -p "${disk_home}/.local/share/zerodeck"
disk_stub="${WORK}/disk-stub"
mkdir -p "${disk_stub}"
real_stat="$(command -v stat)"
real_df="$(command -v df)"
cat > "${disk_stub}/stat" <<EOF
#!/bin/sh
if [ "\${1:-}" = "-c" ] && [ "\${2:-}" = "%d" ] && [ "\${3:-}" = "\${FAKE_DEV_PATH:-}" ]; then
  echo 424242
  exit 0
fi
exec "${real_stat}" "\$@"
EOF
cat > "${disk_stub}/df" <<EOF
#!/bin/sh
last=""
for arg in "\$@"; do last="\${arg}"; done
if [ -n "\${FAKE_LOW_PATH:-}" ] && [ "\${last}" = "\${FAKE_LOW_PATH}" ]; then
  printf 'Filesystem 1024-blocks Used Available Capacity Mounted\\n'
  printf 'fake 100000 1 100 1%% /fake\\n'
  exit 0
fi
exec "${real_df}" "\$@"
EOF
chmod +x "${disk_stub}/stat" "${disk_stub}/df"
disk_data_root="${disk_home}/.local/share/zerodeck"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_NODE_TARBALL -u ZERODECK_FRONTEND_IMAGE -u ZERODECK_NODE_TARBALL -u GIT_CONFIG_GLOBAL \
  HOME="${disk_home}" XDG_CACHE_HOME="${disk_home}/.cache" XDG_DATA_HOME="${disk_home}/.local/share" \
  XDG_STATE_HOME="${disk_home}/.local/state" PATH="${fake_blood_dir}:${disk_stub}:${BASE_PATH}" \
  FAKE_DEV_PATH="${disk_data_root}" FAKE_LOW_PATH="${disk_data_root}" \
  "${DEV}" --native --home "${disk_home}/devhome" --port "$(find_free_port)" doctor
[[ "${RC}" -eq 0 ]] || fail "doctor with separate low-space DATA_ROOT expected exit 0, got ${RC}"
assert_mentions "[warn] disk space data:" "0.0 GiB free at ${disk_data_root}"

# --- Default dev home falls back to XDG state when the checkout is not writable --------------
workspace_state_id_for() {
  python3 -c 'import hashlib, os, sys; print(hashlib.sha256(os.path.realpath(sys.argv[1]).encode("utf-8")).hexdigest()[:12])' "$1"
}
if [[ "$(id -u)" -ne 0 ]]; then
  ro_root="${WORK}/readonly-root"
  mkdir -p "${ro_root}/tools/blood"
  cp "${ROOT}/workspace.blood" "${ROOT}/package.json" "${ro_root}/"
  cp "${ROOT}/tools/blood/toolchain.env" "${ro_root}/tools/blood/"
  chmod 0555 "${ro_root}"
  ro_home="${WORK}/home-ro-root"
  make_home "${ro_home}"
  ro_port="$(find_free_port)"
  run_capture "${out_file}" base_env "${ro_home}" "${fake_blood_dir}:${BASE_PATH}" \
    "${DEV}" --native --root "${ro_root}" --port "${ro_port}" --no-frontend --no-demo-plugin setup
  chmod 0755 "${ro_root}"
  [[ "${RC}" -eq 0 ]] || fail "read-only checkout setup expected exit 0, got ${RC}"
  ro_id="$(workspace_state_id_for "${ro_root}")"
  expected_home="${ro_home}/.local/state/zerodeck/workspaces/${ro_id}/dev-home"
  [[ -f "${expected_home}/dev.env" ]] || fail "XDG state dev home was not created at ${expected_home}"
  [[ ! -e "${ro_root}/.dev-home" ]] || fail "setup wrote a dev home into the read-only checkout"

  # A different checkout gets its own per-workspace XDG dev home under the same XDG_STATE_HOME.
  ro_root_b="${WORK}/readonly-root-b"
  mkdir -p "${ro_root_b}/tools/blood"
  cp "${ROOT}/workspace.blood" "${ROOT}/package.json" "${ro_root_b}/"
  cp "${ROOT}/tools/blood/toolchain.env" "${ro_root_b}/tools/blood/"
  chmod 0555 "${ro_root_b}"
  ro_id_b="$(workspace_state_id_for "${ro_root_b}")"
  expected_home_b="${ro_home}/.local/state/zerodeck/workspaces/${ro_id_b}/dev-home"
  [[ "${expected_home_b}" != "${expected_home}" ]] \
    || fail "per-workspace XDG dev homes collided for two checkout roots"
  run_capture "${out_file}" base_env "${ro_home}" "${fake_blood_dir}:${BASE_PATH}" \
    "${DEV}" --native --root "${ro_root_b}" --port "$(find_free_port)" doctor
  chmod 0755 "${ro_root_b}"
  assert_mentions "Dev home:   ${expected_home_b}"

  # Empty HOME plus empty XDG_STATE_HOME on a read-only checkout fails before resolving /.local.
  ro_state_root="${WORK}/readonly-root-state"
  mkdir -p "${ro_state_root}/tools/blood"
  cp "${ROOT}/workspace.blood" "${ROOT}/package.json" "${ro_state_root}/"
  cp "${ROOT}/tools/blood/toolchain.env" "${ro_state_root}/tools/blood/"
  chmod 0555 "${ro_state_root}"
  set +e
  state_out="$(env -u HOME -u XDG_STATE_HOME -u XDG_CACHE_HOME -u ZERODECK_BLOOD_CACHE \
    XDG_DATA_HOME="${WORK}/state-data" PATH="${fake_blood_dir}:${BASE_PATH}" \
    "${DEV}" --native --root "${ro_state_root}" doctor 2>&1)"
  state_rc=$?
  set -e
  chmod 0755 "${ro_state_root}"
  [[ "${state_rc}" -eq 1 ]] || fail "empty HOME/XDG_STATE_HOME expected exit 1, got ${state_rc}"
  [[ "${state_out}" == *"HOME is unset and XDG_STATE_HOME is empty"* ]] \
    || fail "empty HOME/XDG_STATE_HOME lacks actionable error: ${state_out}"
  [[ "${state_out}" != *"/.local/state"* ]] || fail "empty HOME resolved /.local/state: ${state_out}"
fi

# --- Library probe uses the dynamic loader and honours LD_LIBRARY_PATH ------------------------
sodium_src=""
for candidate in /usr/lib/x86_64-linux-gnu/libsodium.so.23 /lib/x86_64-linux-gnu/libsodium.so.23 \
  /usr/lib/aarch64-linux-gnu/libsodium.so.23 /usr/lib64/libsodium.so.23; do
  if [[ -e "${candidate}" ]]; then
    sodium_src="${candidate}"
    break
  fi
done
[[ -n "${sodium_src}" ]] || fail "libsodium.so.23 not found for the LD_LIBRARY_PATH probe test"
lib_test_root="${WORK}/lib-probe"
lib_priv="${lib_test_root}/private-libs"
lib_stub_bin="${lib_test_root}/stub-bin"
lib_no_py_bin="${lib_test_root}/no-py-bin"
mkdir -p "${lib_priv}" "${lib_stub_bin}" "${lib_no_py_bin}"
cp -L "${sodium_src}" "${lib_priv}/libsodium.so.23"
# Hide the old ldconfig/find probes so the only way to report present is the loader check.
printf '#!/bin/sh\nexit 1\n' > "${lib_stub_bin}/find"
printf '#!/bin/sh\nexit 1\n' > "${lib_stub_bin}/ldconfig"
printf '#!/bin/sh\nexit 1\n' > "${lib_no_py_bin}/python3"
chmod +x "${lib_stub_bin}/find" "${lib_stub_bin}/ldconfig" "${lib_no_py_bin}/python3"

loaded_private="$(
  env LD_LIBRARY_PATH="${lib_priv}" python3 - "${lib_priv}" <<'PY'
import ctypes
import sys

ctypes.CDLL("libsodium.so.23")
target = sys.argv[1].rstrip("/") + "/libsodium.so.23"
with open("/proc/self/maps", encoding="utf-8") as maps:
    found = any(target in line for line in maps)
print("private" if found else "system")
PY
)"
[[ "${loaded_private}" == "private" ]] \
  || fail "dynamic loader did not resolve libsodium.so.23 from LD_LIBRARY_PATH (${loaded_private})"

probe_out="$(
  env PATH="${lib_stub_bin}:${BASE_PATH}" LD_LIBRARY_PATH="${lib_priv}" \
    LDCONFIG_BIN_PROBED=1 LDCONFIG_BIN= \
    bash -c 'set -euo pipefail; . "$1/scripts/lib/dev-runtime.sh"; LIBRARY_FALLBACK_DIRS=(/nonexistent); if library_present libsodium.so.23; then printf present; else printf missing; fi' \
    _ "${ROOT}"
)"
[[ "${probe_out}" == "present" ]] \
  || fail "library_present ignored LD_LIBRARY_PATH when old probes were hidden: ${probe_out}"

probe_results="$(
  env PATH="${lib_stub_bin}:${BASE_PATH}" LD_LIBRARY_PATH="${lib_priv}" \
    bash -c 'set -euo pipefail; . "$1/scripts/lib/dev-runtime.sh"; library_probe_python libsodium.so.23 libzerodeck-definitely-missing.so.99' \
    _ "${ROOT}"
)"
grep -qx 'libsodium.so.23=ok' <<<"${probe_results}" \
  || fail "loader probe did not report libsodium.so.23=ok: ${probe_results}"
grep -qx 'libzerodeck-definitely-missing.so.99=missing' <<<"${probe_results}" \
  || fail "loader probe did not report a missing library: ${probe_results}"

missing_out="$(
  env PATH="${lib_stub_bin}:${BASE_PATH}" \
    LDCONFIG_BIN_PROBED=1 LDCONFIG_BIN= \
    bash -c 'set -euo pipefail; . "$1/scripts/lib/dev-runtime.sh"; LIBRARY_FALLBACK_DIRS=(/nonexistent); if library_present libzerodeck-definitely-missing.so.99; then printf present; else printf missing; fi' \
    _ "${ROOT}"
)"
[[ "${missing_out}" == "missing" ]] \
  || fail "library_present reported present for a missing library: ${missing_out}"

fallback_out="$(
  env PATH="${lib_no_py_bin}:${BASE_PATH}" LD_LIBRARY_PATH="${lib_priv}" \
    LDCONFIG_BIN_PROBED=1 LDCONFIG_BIN= \
    bash -c 'set -euo pipefail; . "$1/scripts/lib/dev-runtime.sh"; LIBRARY_FALLBACK_DIRS=(/nonexistent); if library_present libsodium.so.23; then printf present; else printf missing; fi' \
    _ "${ROOT}"
)"
[[ "${fallback_out}" == "missing" ]] \
  || fail "library fallback (no python3) ignored LIBRARY_FALLBACK_DIRS stub: ${fallback_out}"
fallback_present="$(
  env PATH="${lib_no_py_bin}:${BASE_PATH}" \
    LDCONFIG_BIN_PROBED=1 LDCONFIG_BIN= \
    bash -c 'set -euo pipefail; . "$1/scripts/lib/dev-runtime.sh"; LIBRARY_FALLBACK_DIRS=("$2"); if library_present libsodium.so.23; then printf present; else printf missing; fi' \
    _ "${ROOT}" "${lib_priv}"
)"
[[ "${fallback_present}" == "present" ]] \
  || fail "library fallback (no python3) did not find libsodium in LIBRARY_FALLBACK_DIRS: ${fallback_present}"

# --- Frontend staging copies only inputs (excludes build outputs at copy time) ---------------
stage_root="${WORK}/stage-root"
mkdir -p "${stage_root}/frontend/src" "${stage_root}/frontend/node_modules/pkg" \
  "${stage_root}/frontend/dist/assets" "${stage_root}/frontend/.astro" \
  "${stage_root}/frontend/coverage" "${stage_root}/frontend/test-results" \
  "${stage_root}/frontend/playwright-report" "${stage_root}/frontend/.vite"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${stage_root}/package.json"
printf 'packages:\n  - frontend\n' > "${stage_root}/pnpm-workspace.yaml"
printf "lockfileVersion: '9.0'\n" > "${stage_root}/pnpm-lock.yaml"
printf '{}\n' > "${stage_root}/tsconfig.base.json"
printf 'export const a = 1;\n' > "${stage_root}/frontend/src/a.ts"
printf 'export const b = 2;\n' > "${stage_root}/frontend/src/b.ts"
printf 'VITE_X=1\n' > "${stage_root}/frontend/.env.example"
ln -s a.ts "${stage_root}/frontend/src/linked.ts"
printf 'build output\n' > "${stage_root}/frontend/tsconfig.tsbuildinfo"
for i in $(seq 1 250); do
  printf 'module.exports = %s;\n' "${i}" > "${stage_root}/frontend/node_modules/pkg/m${i}.js"
done
for dir in dist/assets .astro coverage test-results playwright-report .vite; do
  printf 'output\n' > "${stage_root}/frontend/${dir}/artifact"
done
chmod -R a-w "${stage_root}"
stage_out="${WORK}/stage-out"
set +e
bash -c 'set -euo pipefail; ROOT="$1"; die() { printf "die: %s\n" "$1" >&2; exit 1; }; . "$2/scripts/lib/dev-build.sh"; stage_frontend_sources "$3"' \
  _ "${stage_root}" "${ROOT}" "${stage_out}" >/dev/null 2>&1
stage_rc=$?
set -e
chmod -R u+w "${stage_root}"
[[ "${stage_rc}" -eq 0 ]] || fail "staging from a read-only checkout failed (rc=${stage_rc})"
stage_entries="$(find "${stage_out}" -mindepth 1 | wc -l | tr -d ' ')"
[[ "${stage_entries}" -eq 10 ]] || fail "staged frontend entries expected 10, got ${stage_entries}"
[[ -f "${stage_out}/frontend/.env.example" ]] || fail "staged frontend dropped a hidden file"
[[ -L "${stage_out}/frontend/src/linked.ts" ]] || fail "staged frontend dropped a symlink"
for gone in node_modules dist dist-e2e .astro .vite coverage test-results playwright-report tsconfig.tsbuildinfo; do
  [[ ! -e "${stage_out}/frontend/${gone}" ]] || fail "staged frontend copied build output ${gone}"
done

# --- Frontend cache manifest invalidates on touched, added and removed inputs ----------------
cache_root="${WORK}/frontend-cache-root"
mkdir -p "${cache_root}/frontend/src" "${cache_root}/tools/blood"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${cache_root}/package.json"
printf 'packages:\n  - frontend\n' > "${cache_root}/pnpm-workspace.yaml"
printf "lockfileVersion: '9.0'\n" > "${cache_root}/pnpm-lock.yaml"
printf '{}\n' > "${cache_root}/tsconfig.base.json"
printf '{}\n' > "${cache_root}/tsconfig.web.json"
printf 'BLOOD_VERSION=0.0.28\n' > "${cache_root}/tools/blood/toolchain.env"
printf 'NODE_VERSION=26.15.1\n' > "${cache_root}/tools/node-toolchain.env"
printf 'export const x = 1;\n' > "${cache_root}/frontend/src/main.ts"
printf 'VITE_X=1\n' > "${cache_root}/frontend/.env.example"
cache_out="${WORK}/frontend-cache-out"
mkdir -p "${cache_out}"
printf 'bundle\n' > "${cache_out}/index.js"
touch -d '2021-01-01 00:00:00' "${cache_out}/index.js"
find "${cache_root}" -exec touch -d '2020-01-01 00:00:00' {} +
bash -c 'set -euo pipefail; ROOT="$1"; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; write_frontend_manifest "$3"; stage_frontend_sources "$4"' \
  _ "${cache_root}" "${ROOT}" "${cache_out}" "${WORK}/frontend-cache-stage"
[[ ! -e "${cache_out}/.zerodeck-frontend-inputs" ]] \
  || fail "frontend manifest is still inside the served directory ${cache_out}"
[[ -f "${cache_out}.inputs" ]] \
  || fail "frontend manifest was not written outside the served directory"
[[ -f "${WORK}/frontend-cache-stage/tools/blood/toolchain.env" ]] \
  || fail "staging did not copy every shared root input"
[[ -f "${WORK}/frontend-cache-stage/tsconfig.web.json" ]] \
  || fail "staging did not copy root tsconfig inputs"
frontend_manifest_paths="$(
  bash -c 'set -euo pipefail; ROOT="$1"; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; printf "%s|%s\n" "$(frontend_manifest_path /a/b/frontend-dist)" "$(frontend_manifest_path /a/b/frontend-dist/)"' \
    _ "${ROOT}" "${ROOT}"
)"
[[ "${frontend_manifest_paths}" == "/a/b/frontend-dist.inputs|/a/b/frontend-dist.inputs" ]] \
  || fail "frontend_manifest_path did not strip a trailing slash: ${frontend_manifest_paths}"
frontend_stale_check_for() {
  local root="$1" out="$2" path="${3:-${PATH}}"
  env PATH="${path}" bash -c 'set -euo pipefail; ROOT="$1"; FORCE_REBUILD=0; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; frontend_stale "$3"' \
    _ "${root}" "${ROOT}" "${out}"
}
frontend_stale_check() {
  frontend_stale_check_for "${cache_root}" "${cache_out}"
}
frontend_write_manifest_for() {
  local root="$1" out="$2"
  bash -c 'set -euo pipefail; ROOT="$1"; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; write_frontend_manifest "$3"' \
    _ "${root}" "${ROOT}" "${out}"
}
if frontend_stale_check; then fail "unchanged frontend inputs were reported stale"; fi
tracked_inputs=(
  package.json pnpm-workspace.yaml pnpm-lock.yaml tsconfig.base.json tsconfig.web.json
  tools/blood/toolchain.env tools/node-toolchain.env
  frontend/src/main.ts frontend/.env.example
)
for input in "${tracked_inputs[@]}"; do
  touch -d '2022-01-01 00:00:00' "${cache_root}/${input}"
  if ! frontend_stale_check; then fail "touched input did not invalidate cache: ${input}"; fi
  touch -d '2020-01-01 00:00:00' "${cache_root}/${input}"
done
if frontend_stale_check; then fail "restored frontend inputs were reported stale"; fi
mv "${cache_root}/frontend/src/main.ts" "${WORK}/frontend-main.ts.bak"
if ! frontend_stale_check; then fail "removed frontend input did not invalidate cache"; fi
mv "${WORK}/frontend-main.ts.bak" "${cache_root}/frontend/src/main.ts"
touch -d '2020-01-01 00:00:00' "${cache_root}/frontend/src/main.ts"
printf 'export const y = 2;\n' > "${cache_root}/frontend/src/added.ts"
touch -d '2020-01-01 00:00:00' "${cache_root}/frontend/src/added.ts"
if ! frontend_stale_check; then fail "added frontend input did not invalidate cache"; fi
rm -f "${cache_root}/frontend/src/added.ts"

# A shared frontend output/manifest must not be reused by another checkout even when the other
# checkout's files are older than the built bundle.
cache_root_b="${WORK}/frontend-cache-root-b"
cp -a "${cache_root}" "${cache_root_b}"
find "${cache_root_b}" -exec touch -d '2019-01-01 00:00:00' {} +
if ! frontend_stale_check_for "${cache_root_b}" "${cache_out}"; then
  fail "frontend cache reused checkout A bundle for checkout B from a shared output dir"
fi
frontend_write_manifest_for "${cache_root_b}" "${cache_out}"
if frontend_stale_check_for "${cache_root_b}" "${cache_out}"; then
  fail "unchanged checkout B frontend inputs were reported stale"
fi
if ! frontend_stale_check; then
  fail "frontend cache reused checkout B bundle for checkout A from a shared output dir"
fi
frontend_write_manifest_for "${cache_root}" "${cache_out}"
if frontend_stale_check; then fail "restored checkout A frontend inputs were reported stale"; fi

# Blood pin content and platform changes invalidate the frontend cache even when older than output.
printf 'BLOOD_VERSION=0.0.27\n' > "${cache_root}/tools/blood/toolchain.env"
touch -d '2019-01-01 00:00:00' "${cache_root}/tools/blood/toolchain.env"
if ! frontend_stale_check; then fail "frontend Blood version identity mismatch did not invalidate cache"; fi
printf 'BLOOD_VERSION=0.0.28\n' > "${cache_root}/tools/blood/toolchain.env"
touch -d '2020-01-01 00:00:00' "${cache_root}/tools/blood/toolchain.env"
if frontend_stale_check; then fail "restored frontend Blood pin was reported stale"; fi
fe_alt_bin="${WORK}/fe-alt-bin"
mkdir -p "${fe_alt_bin}"
cat > "${fe_alt_bin}/uname" <<'EOF'
#!/bin/sh
case "${1:-}" in
  -s) echo Darwin ;;
  -m) echo arm64 ;;
  *) exit 1 ;;
esac
EOF
chmod +x "${fe_alt_bin}/uname"
if ! frontend_stale_check_for "${cache_root}" "${cache_out}" "${fe_alt_bin}:${PATH}"; then
  fail "frontend platform identity mismatch did not invalidate cache"
fi
if frontend_stale_check; then fail "frontend with original platform was reported stale"; fi

# --- Frontend manifest stays out of git status in a writable checkout ---------------------------
git_root="${WORK}/frontend-git-root"
mkdir -p "${git_root}/frontend/src"
cp "${ROOT}/.gitignore" "${git_root}/.gitignore"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${git_root}/package.json"
printf 'packages:\n  - frontend\n' > "${git_root}/pnpm-workspace.yaml"
printf "lockfileVersion: '9.0'\n" > "${git_root}/pnpm-lock.yaml"
printf 'export const main = 1;\n' > "${git_root}/frontend/src/main.ts"
git -C "${git_root}" init -q
git -C "${git_root}" add -A
git -C "${git_root}" -c user.name=ZeroDeck -c user.email=test@example.com -c commit.gpgsign=false commit -q -m init
bash -c 'set -euo pipefail; ROOT="$1"; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; write_frontend_manifest "$3"' \
  _ "${git_root}" "${ROOT}" "${git_root}/frontend/dist"
printf 'bundle\n' > "${git_root}/frontend/dist/index.js"
git_dirty="$(git -C "${git_root}" status --porcelain)"
[[ -z "${git_dirty}" ]] || fail "frontend manifest dirtied git status: ${git_dirty}"

# --- Nested excluded names are staged and tracked; hidden files and symlinks preserved ---------
nested_root="${WORK}/nested-frontend-root"
mkdir -p "${nested_root}/frontend/src" "${nested_root}/frontend/sub/dist" \
  "${nested_root}/frontend/sub/node_modules/nested" \
  "${nested_root}/frontend/dist/top" "${nested_root}/frontend/node_modules/top" \
  "${nested_root}/tools/blood"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${nested_root}/package.json"
printf 'packages:\n  - frontend\n' > "${nested_root}/pnpm-workspace.yaml"
printf "lockfileVersion: '9.0'\n" > "${nested_root}/pnpm-lock.yaml"
printf '{}\n' > "${nested_root}/tsconfig.base.json"
printf 'BLOOD_VERSION=0.0.28\n' > "${nested_root}/tools/blood/toolchain.env"
printf 'NODE_VERSION=26.15.1\n' > "${nested_root}/tools/node-toolchain.env"
printf 'export const main = 1;\n' > "${nested_root}/frontend/src/main.ts"
printf 'VITE_SECRET=1\n' > "${nested_root}/frontend/.env.local"
ln -s main.ts "${nested_root}/frontend/src/linked.ts"
printf 'nested dist\n' > "${nested_root}/frontend/sub/dist/out.js"
printf 'nested module\n' > "${nested_root}/frontend/sub/node_modules/nested/index.js"
printf 'top dist\n' > "${nested_root}/frontend/dist/top/index.js"
printf 'top module\n' > "${nested_root}/frontend/node_modules/top/index.js"
find "${nested_root}" -exec touch -d '2020-01-01 00:00:00' {} +
nested_out="${WORK}/nested-frontend-out"
mkdir -p "${nested_out}"
printf 'bundle\n' > "${nested_out}/index.js"
touch -d '2021-01-01 00:00:00' "${nested_out}/index.js"
nested_stage="${WORK}/nested-frontend-stage"
nested_inputs="${WORK}/nested-frontend-inputs"
bash -c 'set -euo pipefail; ROOT="$1"; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; write_frontend_manifest "$3"; stage_frontend_sources "$4"; frontend_input_files > "$5"' \
  _ "${nested_root}" "${ROOT}" "${nested_out}" "${nested_stage}" "${nested_inputs}"
[[ -f "${nested_stage}/frontend/sub/dist/out.js" ]] \
  || fail "staging dropped nested frontend/sub/dist/out.js"
[[ -f "${nested_stage}/frontend/sub/node_modules/nested/index.js" ]] \
  || fail "staging dropped nested frontend/sub/node_modules file"
[[ -f "${nested_stage}/frontend/.env.local" ]] \
  || fail "staging dropped hidden frontend/.env.local"
[[ -L "${nested_stage}/frontend/src/linked.ts" ]] \
  || fail "staging dropped symlink frontend/src/linked.ts"
[[ ! -e "${nested_stage}/frontend/dist" && ! -e "${nested_stage}/frontend/node_modules" ]] \
  || fail "staging copied a top-level excluded frontend directory"
for tracked in "frontend/sub/dist/out.js" "frontend/sub/node_modules/nested/index.js" \
  "frontend/.env.local" "frontend/src/linked.ts"; do
  grep -qx "${tracked}" "${nested_inputs}" \
    || fail "frontend input manifest omitted ${tracked}: $(cat "${nested_inputs}")"
done
if grep -Eq '^frontend/(dist|node_modules)/' "${nested_inputs}"; then
  fail "frontend input manifest tracked a top-level excluded directory: $(cat "${nested_inputs}")"
fi
[[ ! -e "${nested_out}/.zerodeck-frontend-inputs" && -f "${nested_out}.inputs" ]] \
  || fail "nested frontend manifest was written into the served directory"
nested_stale_check() {
  bash -c 'set -euo pipefail; ROOT="$1"; FORCE_REBUILD=0; die() { exit 1; }; . "$2/scripts/lib/dev-build.sh"; frontend_stale "$3"' \
    _ "${nested_root}" "${ROOT}" "${nested_out}"
}
if nested_stale_check; then fail "unchanged nested frontend tree was reported stale"; fi
touch -d '2022-01-01 00:00:00' "${nested_root}/frontend/sub/dist/out.js"
if ! nested_stale_check; then fail "nested frontend/sub/dist input did not invalidate cache"; fi
touch -d '2020-01-01 00:00:00' "${nested_root}/frontend/sub/dist/out.js"
if nested_stale_check; then fail "restored nested frontend input was reported stale"; fi

# --- Docker frontend build ensures the frontend image (present or built on demand) -------------
fe_node_version="$(sed -n 's/^NODE_VERSION=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
fe_node_amd64="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
fe_node_arm64="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
fe_pnpm_version="$(sed -n 's/.*"packageManager"[[:space:]]*:[[:space:]]*"pnpm@\([^"]*\)".*/\1/p' "${ROOT}/package.json" | head -n 1)"
fe_pnpm_sha="$(sed -n 's/^PNPM_SHA256=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
docker_fe_root="${WORK}/docker-fe-root"
mkdir -p "${docker_fe_root}/frontend/src"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${docker_fe_root}/package.json"
printf 'packages:\n  - frontend\n' > "${docker_fe_root}/pnpm-workspace.yaml"
printf "lockfileVersion: '9.0'\n" > "${docker_fe_root}/pnpm-lock.yaml"
printf 'export const app = 1;\n' > "${docker_fe_root}/frontend/src/main.ts"
docker_fe_bin="${WORK}/docker-fe-bin"
mkdir -p "${docker_fe_bin}"
cat > "${docker_fe_bin}/docker" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "${DOCKER_FE_LOG}"
case "${1:-}" in
  info) exit 0 ;;
  image)
    [ "${2:-}" = "inspect" ] || exit 1
    [ -f "${DOCKER_FE_STATE}/image-present" ] && exit 0
    exit 1
    ;;
  build)
    : > "${DOCKER_FE_STATE}/image-present"
    exit 0
    ;;
  run)
    stage=""
    prev=""
    for arg in "$@"; do
      if [ "${prev}" = "-v" ]; then
        case "${arg}" in
          *:/app) stage="${arg%:/app}" ;;
        esac
      fi
      prev="${arg}"
    done
    [ -n "${stage}" ] || exit 1
    mkdir -p "${stage}/frontend/dist"
    printf 'bundle\n' > "${stage}/frontend/dist/index.js"
    exit 0
    ;;
esac
exit 1
EOF
chmod +x "${docker_fe_bin}/docker"
run_docker_frontend_case() {
  local label="$1" image_present="$2"
  local home="${WORK}/docker-fe-home-${label}"
  local state="${WORK}/docker-fe-state-${label}"
  local log="${WORK}/docker-fe-${label}.log"
  local out="${WORK}/docker-fe-${label}.out"
  mkdir -p "${home}" "${state}"
  : > "${log}"
  if [[ "${image_present}" -eq 1 ]]; then : > "${state}/image-present"; fi
  run_capture "${out}" env \
    -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
    -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
    -u ZERODECK_FRONTEND_IMAGE -u ZERODECK_NODE_TARBALL -u ZERODECK_PNPM_TARBALL -u GIT_CONFIG_GLOBAL \
    HOME="${home}" XDG_CACHE_HOME="${home}/.cache" XDG_DATA_HOME="${home}/.local/share" \
    XDG_STATE_HOME="${home}/.local/state" PATH="${docker_fe_bin}:${BASE_PATH}" \
    DOCKER_FE_LOG="${log}" DOCKER_FE_STATE="${state}" \
    NODE_VERSION="${fe_node_version}" NODE_SHA256_AMD64="${fe_node_amd64}" \
    NODE_SHA256_ARM64="${fe_node_arm64}" PNPM_VERSION="${fe_pnpm_version}" \
    PNPM_SHA256="${fe_pnpm_sha}" \
    bash -c '
set -euo pipefail
ROOT="$1"; HOME_DIR="$2"
RUNTIME=docker; FRONTEND_IMAGE=zerodeck-frontend-build:local
BUILD_FRONTEND=1; FORCE_REBUILD=0; HOME_SET=1; REPO_WRITABLE=1
HOST_NODE_PROBED=1; HOST_NODE_VERSION=""; HOST_PNPM_PROBED=1; HOST_PNPM_VERSION=""
USER_NODE_DIR="${HOME_DIR}/no-user-node"; USER_PNPM_PREFIX="${HOME_DIR}/no-user-pnpm"
die() { printf "die: %s\n" "$1" >&2; exit 1; }
. "$3/scripts/lib/dev-runtime.sh"
. "$3/scripts/lib/dev-build.sh"
prepare_frontend
' _ "${docker_fe_root}" "${home}" "${ROOT}"
  [[ "${RC}" -eq 0 ]] || fail "docker frontend build (${label}) exited ${RC}: ${OUT}"
  assert_mentions "dev: built frontend at ${home}/frontend-dist"
  [[ -f "${home}/frontend-dist/index.js" ]] \
    || fail "docker frontend build (${label}) did not produce index.js"
  [[ ! -e "${home}/frontend-dist/.zerodeck-frontend-inputs" && -f "${home}/frontend-dist.inputs" ]] \
    || fail "docker frontend build (${label}) placed the manifest inside the served directory"
  [[ ! -e "${home}/frontend-src" ]] || fail "docker frontend build (${label}) left frontend-src staged"
  grep -q '^image inspect zerodeck-frontend-build:local$' "${log}" \
    || fail "docker frontend build (${label}) did not inspect the frontend image: $(cat "${log}")"
  if grep -q '^run .*zerodeck-frontend-build:local /usr/local/bin/frontend-build$' "${log}"; then :; else
    fail "docker frontend build (${label}) did not run frontend-build: $(cat "${log}")"
  fi
  if [[ "${image_present}" -eq 1 ]]; then
    if grep -q '^build ' "${log}"; then
      fail "docker frontend build (${label}) rebuilt an existing image: $(cat "${log}")"
    fi
    assert_not_mentions "building lightweight frontend image"
  else
    grep -q '^build .*--target frontend-build -t zerodeck-frontend-build:local ' "${log}" \
      || fail "docker frontend build (${label}) did not build the frontend image: $(cat "${log}")"
    assert_mentions "building lightweight frontend image zerodeck-frontend-build:local"
  fi
}
run_docker_frontend_case missing 0
run_docker_frontend_case present 1

# --- Single binary build plan computes once and skips cached targets --------------------------
plan_root="${WORK}/plan-root"
plan_home="${WORK}/plan-home"
plan_bin="${WORK}/plan-bin"
mkdir -p "${plan_root}/apps/daemon" "${plan_root}/packages/runtime" "${plan_root}/tools/blood" \
  "${plan_home}/bin" "${plan_bin}"
printf 'toolchain: "0.0.28"\n' > "${plan_root}/workspace.blood"
printf 'lock\n' > "${plan_root}/package.lock"
printf '{"packageManager":"pnpm@12.29.0"}\n' > "${plan_root}/package.json"
cp "${ROOT}/tools/blood/toolchain.env" "${plan_root}/tools/blood/toolchain.env"
printf 'fn main() {}\n' > "${plan_root}/apps/daemon/main.blood"
printf 'fn lib() {}\n' > "${plan_root}/packages/runtime/lib.blood"
find "${plan_root}" -exec touch -d '2020-01-01 00:00:00' {} +
for b in zerodeckd zerodeck zerodeckctl; do
  printf '#!/bin/sh\nexit 0\n' > "${plan_home}/bin/${b}"
  chmod +x "${plan_home}/bin/${b}"
done
touch -d '2021-01-01 00:00:00' "${plan_home}/bin/"*
real_find="$(command -v find)"
cat > "${plan_bin}/find" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >> "\${PLAN_FIND_LOG:-/dev/null}"
exec "${real_find}" "\$@"
EOF
cat > "${plan_bin}/blood" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "blood 0.0.28 (fake)"; exit 0; fi
printf '%s\n' "$*" >> "${PLAN_BLOOD_LOG:-/dev/null}"
if [ "${1:-}" = "build" ]; then
  shift
  while [ $# -gt 0 ]; do
    if [ "$1" = "-o" ]; then
      shift
      mkdir -p "$(dirname "$1")"
      printf '#!/bin/sh\nexit 0\n' > "$1"
      chmod +x "$1"
    fi
    shift
  done
fi
exit 0
EOF
chmod +x "${plan_bin}/find" "${plan_bin}/blood"
run_build_plan() {
  local find_log="$1" blood_log="$2" out_file="$3"
  local root="${4:-${plan_root}}" path="${5:-${plan_bin}:${BASE_PATH}}"
  : > "${find_log}"
  : > "${blood_log}"
  env -u BLOOD_VERSION -u BLOOD_IMAGE ROOT="${root}" HOME_DIR="${plan_home}" FORCE_REBUILD=0 RUNTIME=native \
    PATH="${path}" PLAN_FIND_LOG="${find_log}" PLAN_BLOOD_LOG="${blood_log}" \
    bash -c 'set -euo pipefail; die() { printf "die: %s\n" "$1" >&2; exit 1; }; require_cache_writable() { :; }; . "$1/scripts/lib/dev-build.sh"; prepare_binaries' \
    _ "${ROOT}" >"${out_file}" 2>&1
}
write_plan_manifest() {
  local root="$1" path="${2:-${plan_bin}:${BASE_PATH}}"
  env -u BLOOD_VERSION -u BLOOD_IMAGE ROOT="${root}" HOME_DIR="${plan_home}" RUNTIME=native \
    PATH="${path}" \
    bash -c 'set -euo pipefail; die() { printf "die: %s\n" "$1" >&2; exit 1; }; . "$1/scripts/lib/dev-build.sh"; BLOOD_BUILD_INPUTS="$(blood_input_files)"; write_blood_build_manifest' \
    _ "${ROOT}"
}
plan_find_log="${WORK}/plan-find.log"
plan_blood_log="${WORK}/plan-blood.log"
plan_out="${WORK}/plan-out"
write_plan_manifest "${plan_root}"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}"
OUT="$(cat "${plan_out}")"
[[ "$(wc -l < "${plan_find_log}" | tr -d ' ')" -eq 1 ]] \
  || fail "warm build plan ran dependency discovery more than once: $(cat "${plan_find_log}")"
[[ ! -s "${plan_blood_log}" ]] || fail "warm cached build still invoked blood: $(cat "${plan_blood_log}")"
[[ "$(grep -c '^dev: build plan:' "${plan_out}")" -eq 1 ]] || fail "build plan was not printed once"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "warm build plan did not report all targets cached"

rm -f "${plan_home}/bin/zerodeckctl"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}"
[[ "$(wc -l < "${plan_find_log}" | tr -d ' ')" -eq 1 ]] \
  || fail "partial build plan ran dependency discovery more than once"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=rebuild' "${plan_out}" \
  || fail "partial build plan did not report only zerodeckctl=rebuild"
grep -q 'controller.main' "${plan_blood_log}" || fail "partial build did not build controller.main"
if grep -q 'daemon.main\|zerodeck_cli.main' "${plan_blood_log}"; then
  fail "partial build rebuilt cached targets: $(cat "${plan_blood_log}")"
fi
[[ -x "${plan_home}/bin/zerodeckctl" ]] || fail "partial build plan did not create zerodeckctl"

rm -f "${plan_root}/packages/runtime/lib.blood"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}"
[[ "$(wc -l < "${plan_find_log}" | tr -d ' ')" -eq 1 ]] \
  || fail "rebuild after source removal ran dependency discovery more than once"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "removed source input did not mark all targets rebuild"
grep -q 'daemon.main' "${plan_blood_log}" || fail "rebuild after source removal did not build daemon.main"
if grep -qx 'packages/runtime/lib.blood' "${plan_home}/bin/blood-build.inputs"; then
  fail "Blood build manifest retained the removed source input"
fi
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}"
[[ "$(wc -l < "${plan_find_log}" | tr -d ' ')" -eq 1 ]] \
  || fail "warm plan after rebuild ran dependency discovery more than once"
[[ ! -s "${plan_blood_log}" ]] || fail "warm plan after rebuild still invoked blood: $(cat "${plan_blood_log}")"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "warm plan after rebuild did not report all targets cached"

# --- Cache identity: shared dev home cannot reuse another checkout's binaries ----------------
plan_root_b="${WORK}/plan-root-b"
cp -a "${plan_root}" "${plan_root_b}"
printf 'fn main_b() {}\n' > "${plan_root_b}/apps/daemon/main.blood"
find "${plan_root_b}" -exec touch -d '2019-01-01 00:00:00' {} +
touch -d '2022-01-01 00:00:00' "${plan_home}/bin/"*
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root_b}"
[[ "$(wc -l < "${plan_find_log}" | tr -d ' ')" -eq 1 ]] \
  || fail "cross-checkout build plan ran dependency discovery more than once"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "checkout B reused checkout A binaries from a shared dev home: $(cat "${plan_out}")"
grep -q "workspace=$(realpath -m "${plan_root_b}")" "${plan_home}/bin/blood-build.inputs" \
  || fail "Blood manifest did not record checkout B workspace identity"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root_b}"
[[ ! -s "${plan_blood_log}" ]] || fail "unchanged checkout B was not cached: $(cat "${plan_blood_log}")"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "unchanged checkout B did not report all targets cached"

# Switching the shared dev home back to checkout A must rebuild as well.
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "shared dev home reused checkout B binaries for checkout A: $(cat "${plan_out}")"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
[[ ! -s "${plan_blood_log}" ]] || fail "unchanged checkout A was not cached: $(cat "${plan_blood_log}")"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "unchanged checkout A did not report all targets cached"

# A changed Blood pin invalidates even when the pin file is older than the built outputs.
plan_pin="${plan_root}/tools/blood/toolchain.env"
cp "${plan_pin}" "${WORK}/plan-toolchain.env.bak"
sed -i 's/^BLOOD_VERSION=.*/BLOOD_VERSION=0.0.27/' "${plan_pin}"
touch -d '2019-01-01 00:00:00' "${plan_pin}"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "Blood version identity mismatch did not invalidate the cache: $(cat "${plan_out}")"
cp "${WORK}/plan-toolchain.env.bak" "${plan_pin}"
touch -d '2019-01-01 00:00:00' "${plan_pin}"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "restored Blood pin did not invalidate the cache: $(cat "${plan_out}")"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "restored checkout A did not report all targets cached"

# A platform change invalidates the cache even with identical inputs and timestamps.
plan_alt_bin="${WORK}/plan-alt-bin"
mkdir -p "${plan_alt_bin}"
cat > "${plan_alt_bin}/uname" <<'EOF'
#!/bin/sh
case "${1:-}" in
  -s) echo Darwin ;;
  -m) echo arm64 ;;
  *) exit 1 ;;
esac
EOF
chmod +x "${plan_alt_bin}/uname"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}" \
  "${plan_alt_bin}:${plan_bin}:${BASE_PATH}"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "platform identity mismatch did not invalidate the cache: $(cat "${plan_out}")"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild' "${plan_out}" \
  || fail "returning to the original platform did not invalidate the cache: $(cat "${plan_out}")"
run_build_plan "${plan_find_log}" "${plan_blood_log}" "${plan_out}" "${plan_root}"
grep -q 'dev: build plan: zerodeckd=cached zerodeck=cached zerodeckctl=cached' "${plan_out}" \
  || fail "checkout A on the original platform did not report all targets cached"

# --- An explicit shared --home across two checkouts must still rebuild ------------------------
shared_root_a="${WORK}/shared-root-a"
shared_root_b="${WORK}/shared-root-b"
cp -a "${plan_root}" "${shared_root_a}"
cp -a "${plan_root}" "${shared_root_b}"
printf 'fn main_b() {}\n' > "${shared_root_b}/apps/daemon/main.blood"
find "${shared_root_b}" -exec touch -d '2019-01-01 00:00:00' {} +
shared_home="${WORK}/shared-explicit-home"
shared_scratch="${WORK}/home-shared-explicit"
make_home "${shared_scratch}"
run_capture "${out_file}" base_env "${shared_scratch}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --root "${shared_root_a}" --home "${shared_home}" \
  --port "$(find_free_port)" --no-frontend --no-demo-plugin setup
[[ "${RC}" -eq 0 ]] || fail "explicit shared --home setup for checkout A exited ${RC}: ${OUT}"
run_capture "${out_file}" base_env "${shared_scratch}" "${fake_blood_dir}:${BASE_PATH}" \
  "${DEV}" --native --root "${shared_root_b}" --home "${shared_home}" \
  --port "$(find_free_port)" --no-frontend --no-demo-plugin setup
[[ "${RC}" -eq 0 ]] || fail "explicit shared --home setup for checkout B exited ${RC}: ${OUT}"
assert_mentions "dev: build plan: zerodeckd=rebuild zerodeck=rebuild zerodeckctl=rebuild"
grep -q "workspace=$(realpath -m "${shared_root_b}")" "${shared_home}/bin/blood-build.inputs" \
  || fail "explicit shared --home manifest did not switch to checkout B identity"

# --- Bootstrap: honest missing-compiler failure, checksum fail-closed, user-space install -----
restricted_bin="${WORK}/restricted-bin"
make_filtered_bin "${restricted_bin}" clang clang-\* ld.lld lld lld-\* llvm-\* docker blood
boot_fail_home="${WORK}/home-boot-fail"
make_home "${boot_fail_home}"
run_capture "${out_file}" base_env "${boot_fail_home}" "${restricted_bin}" \
  "${DEV}" --native --home "${boot_fail_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "bootstrap without compiler expected exit 1, got ${RC}"
assert_mentions "ZeroDeck bootstrap" "Workspace:" "Data:" "Cache:" "Logs:" \
  "cannot bootstrap natively on this host" "clang >= 16" "lld" \
  "Docker" "Distrobox" "prebuilt Blood-era release archive" "next:"
assert_not_mentions "pacman" "steamos-readonly" "apt install" "apt-get install"
[[ ! -e "${boot_fail_home}/.local/share/zerodeck/bin/blood" ]] || fail "failed bootstrap installed Blood"

pin_sha="$(sed -n 's/^BLOOD_SHA256_AMD64=//p' "${ROOT}/tools/blood/toolchain.env" | head -n 1)"
if [[ "$(uname -m)" != "x86_64" && "$(uname -m)" != "amd64" ]]; then
  pin_sha="$(sed -n 's/^BLOOD_SHA256_ARM64=//p' "${ROOT}/tools/blood/toolchain.env" | head -n 1)"
fi

checksum_home="${WORK}/home-boot-checksum"
make_home "${checksum_home}"
bad_tarball="${WORK}/bad-blood.tar.gz"
printf 'not a real Blood archive\n' > "${bad_tarball}"
bad_out="${WORK}/out-bad-checksum"
rm -f "${bad_out}"
set +e
env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${checksum_home}" XDG_CACHE_HOME="${checksum_home}/.cache" XDG_DATA_HOME="${checksum_home}/.local/share" \
  XDG_STATE_HOME="${checksum_home}/.local/state" PATH="${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${bad_tarball}" \
  "${DEV}" --native --home "${checksum_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only >"${bad_out}" 2>&1
RC=$?
set -e
OUT="$(cat "${bad_out}")"
[[ "${RC}" -eq 1 ]] || fail "tampered Blood tarball expected exit 1, got ${RC}"
assert_mentions "SHA-256 verification failed" "refusing to install unverified Blood"
[[ ! -e "${checksum_home}/.local/share/zerodeck/bin/blood" ]] || fail "tampered tarball installed Blood"

good_home="${WORK}/home-boot-good"
make_home "${good_home}"
tar_root="${WORK}/tar-root"
mkdir -p "${tar_root}/blood-0.0.28/std-store/v1"
write_fake_blood "${tar_root}/blood-0.0.28/blood"
printf 'store\n' > "${tar_root}/blood-0.0.28/std-store/v1/marker"
good_tarball="${WORK}/good-blood.tar.gz"
tar -czf "${good_tarball}" -C "${tar_root}" .
stub_bin="${WORK}/sha-stub"
mkdir -p "${stub_bin}"
cat > "${stub_bin}/sha256sum" <<EOF
#!/bin/sh
echo "${pin_sha}  \${1:-}"
EOF
chmod +x "${stub_bin}/sha256sum"
boot_log="${WORK}/boot-blood.log"
good_port="$(find_free_port)"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${good_home}" XDG_CACHE_HOME="${good_home}/.cache" XDG_DATA_HOME="${good_home}/.local/share" \
  XDG_STATE_HOME="${good_home}/.local/state" PATH="${stub_bin}:${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${good_tarball}" FAKE_BLOOD_LOG="${boot_log}" \
  "${DEV}" --native --home "${good_home}/devhome" --port "${good_port}" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 0 ]] || fail "user-space bootstrap expected exit 0, got ${RC}"
assert_mentions "installed Blood 0.0.28" "build-only"
data_root="${good_home}/.local/share/zerodeck"
[[ -x "${data_root}/bin/blood" ]] || fail "bootstrap did not install ${data_root}/bin/blood"
[[ -d "${data_root}/std-store" && -f "${data_root}/std-store/v1/marker" ]] || fail "bootstrap did not install std-store"
grep -q "pkg ${data_root}/std-store" "${boot_log}" || fail "BLOOD_STD_STORE was not exported to Blood (log: $(cat "${boot_log}"))"
grep -q '^export ZERODECK_READY_URL=' "${good_home}/devhome/dev.env" || fail "bootstrap dev.env missing ZERODECK_READY_URL"
grep -q "http://127.0.0.1:${good_port}" "${good_home}/devhome/dev.env" || fail "bootstrap dev.env READY_URL has wrong port"
grep -q '^export ZERODECK_PYTHON_BIN=' "${good_home}/devhome/dev.env" || fail "bootstrap dev.env missing ZERODECK_PYTHON_BIN"
if grep -q 'ZERODECK_DEV_PORT' "${good_home}/devhome/dev.env"; then fail "bootstrap dev.env still exports ZERODECK_DEV_PORT"; fi
[[ ! -e "${good_home}/devhome/homebrew" ]] || fail "bootstrap created unused homebrew directory"

# A later user_blood_ok probe in the same process sees Blood installed by bootstrap.
memo_home="${WORK}/home-user-blood-memo"
mkdir -p "${memo_home}"
memo_out="${WORK}/out-user-blood-memo"
set +e
env -u BLOOD_STD_STORE \
  HOME="${memo_home}" PATH="${stub_bin}:${BASE_PATH}" \
  bash -c '
set -euo pipefail
ROOT="$1"; DEST="$2"; TARBALL="$3"; PIN="$4"
die() { printf "die: %s\n" "$1" >&2; exit 1; }
bootstrap_die() { printf "bootstrap: error: %s\n" "$1" >&2; exit 1; }
track_temp_dir() { :; }
untrack_temp_dir() { :; }
. "${ROOT}/scripts/lib/dev-runtime.sh"
. "${ROOT}/scripts/lib/dev-bootstrap.sh"
. "${ROOT}/scripts/lib/dev-build.sh"
BLOOD_VERSION=0.0.28
BLOOD_SHA256_AMD64="${PIN}"
BLOOD_SHA256_ARM64="${PIN}"
DATA_ROOT="${DEST}"
USER_BLOOD_BIN="${DATA_ROOT}/bin/blood"
USER_BLOOD_STORE="${DATA_ROOT}/std-store"
ZERODECK_BLOOD_TARBALL="${TARBALL}"
if user_blood_ok; then printf "before_ok\n"; exit 1; fi
bootstrap_install_user_blood >/dev/null
if user_blood_ok; then printf "after_ok\n"; else printf "after_fail\n"; exit 1; fi
' _ "${ROOT}" "${memo_home}/data" "${good_tarball}" "${pin_sha}" \
  >"${memo_out}" 2>&1
RC=$?
set -e
OUT="$(cat "${memo_out}")"
[[ "${RC}" -eq 0 ]] || fail "user_blood_ok memo was not reset after bootstrap install: ${OUT}"
assert_mentions "after_ok"

# A successful bootstrap clears std-store.new from TEMP_DIRS so later paths are not deleted on exit.
clear_root="${WORK}/clear-root"
mkdir -p "${clear_root}/blood-0.0.28/std-store/v1"
printf 'store\n' > "${clear_root}/blood-0.0.28/std-store/v1/marker"
cat > "${clear_root}/blood-0.0.28/blood" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "blood 0.0.28 (fake)"; exit 0; fi
if [ "${1:-}" = "pkg" ]; then
  mkdir -p "${XDG_DATA_HOME}/zerodeck/std-store.new"
  printf 'keep\n' > "${XDG_DATA_HOME}/zerodeck/std-store.new/sentinel"
  exit 0
fi
if [ "${1:-}" = "build" ]; then
  shift
  while [ $# -gt 0 ]; do
    if [ "$1" = "-o" ]; then
      shift
      mkdir -p "$(dirname "$1")"
      printf '#!/bin/sh\nexit 0\n' > "$1"
      chmod +x "$1"
    fi
    shift
  done
  exit 0
fi
exit 0
EOF
chmod 0755 "${clear_root}/blood-0.0.28/blood"
clear_tarball="${WORK}/clear-blood.tar.gz"
tar -czf "${clear_tarball}" -C "${clear_root}" .
clear_home="${WORK}/home-boot-clear"
make_home "${clear_home}"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${clear_home}" XDG_CACHE_HOME="${clear_home}/.cache" XDG_DATA_HOME="${clear_home}/.local/share" \
  XDG_STATE_HOME="${clear_home}/.local/state" PATH="${stub_bin}:${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${clear_tarball}" \
  "${DEV}" --native --home "${clear_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 0 ]] || fail "bootstrap with recreated std-store.new expected exit 0, got ${RC}"
[[ -f "${clear_home}/.local/share/zerodeck/std-store.new/sentinel" ]] \
  || fail "successful bootstrap deleted a later std-store.new directory left untracked by rotate"

# A Blood archive with a symlink escaping the extraction tree is rejected as defense-in-depth.
link_blood_root="${WORK}/blood-link-root"
cp -a "${tar_root}" "${link_blood_root}"
ln -s "../../outside" "${link_blood_root}/blood-0.0.28/escape"
link_blood_tarball="${WORK}/link-blood.tar.gz"
tar -czf "${link_blood_tarball}" -C "${link_blood_root}" .
link_blood_home="${WORK}/home-boot-link"
make_home "${link_blood_home}"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${link_blood_home}" XDG_CACHE_HOME="${link_blood_home}/.cache" XDG_DATA_HOME="${link_blood_home}/.local/share" \
  XDG_STATE_HOME="${link_blood_home}/.local/state" PATH="${stub_bin}:${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${link_blood_tarball}" \
  "${DEV}" --native --home "${link_blood_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "Blood symlink escape tarball expected exit 1, got ${RC}"
assert_mentions "refusing Blood tarball with unsafe link targets"
[[ ! -e "${link_blood_home}/.local/share/zerodeck/bin/blood" ]] \
  || fail "Blood symlink escape tarball installed Blood"

# A failed std-store swap restores the previous std-store and removes staged/partial files.
rot_home="${WORK}/home-boot-rotate"
make_home "${rot_home}"
mkdir -p "${rot_home}/.local/share/zerodeck/std-store/v1"
printf 'old-store\n' > "${rot_home}/.local/share/zerodeck/std-store/v1/marker"
real_mv="$(command -v mv)"
rot_bin="${WORK}/rotate-bin"
mkdir -p "${rot_bin}"
cat > "${rot_bin}/mv" <<EOF
#!/bin/bash
prev=""
last=""
for arg in "\$@"; do prev="\${last}"; last="\${arg}"; done
case "\${last}" in
  */std-store) case "\${prev}" in */std-store.new) echo "injected mv failure" >&2; exit 1 ;; esac ;;
esac
exec "${real_mv}" "\$@"
EOF
chmod 0755 "${rot_bin}/mv"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${rot_home}" XDG_CACHE_HOME="${rot_home}/.cache" XDG_DATA_HOME="${rot_home}/.local/share" \
  XDG_STATE_HOME="${rot_home}/.local/state" PATH="${rot_bin}:${stub_bin}:${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${good_tarball}" \
  "${DEV}" --native --home "${rot_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "std-store rotation failure expected exit 1, got ${RC}"
assert_mentions "cannot replace" "std-store atomically"
[[ -f "${rot_home}/.local/share/zerodeck/std-store/v1/marker" ]] \
  || fail "failed std-store rotation did not restore the previous std-store"
[[ ! -e "${rot_home}/.local/share/zerodeck/std-store.old" ]] \
  || fail "failed std-store rotation left std-store.old behind"
[[ ! -e "${rot_home}/.local/share/zerodeck/std-store.new" ]] \
  || fail "failed std-store rotation left std-store.new behind"
[[ ! -e "${rot_home}/.local/share/zerodeck/bin/blood" && ! -e "${rot_home}/.local/share/zerodeck/bin/blood.new" ]] \
  || fail "failed std-store rotation left a partial Blood binary"

# Interrupted extraction and staging clean up registered temp dirs with signal-specific exits.
real_tar="$(command -v tar)"
sig_bin="${WORK}/sig-bin"
mkdir -p "${sig_bin}"
cat > "${sig_bin}/tar" <<EOF
#!/bin/bash
if [ "\${1:-}" = "-xzf" ]; then
  shift
  shift
  dest=""
  while [ \$# -gt 0 ]; do
    if [ "\${1:-}" = "-C" ]; then dest="\${2:-}"; shift; fi
    shift
  done
  : > "\${dest}/partial"
  kill -"\${SIGNAL:-TERM}" "\$PPID" 2>/dev/null || true
  exit 0
fi
exec "${real_tar}" "\$@"
EOF
cat > "${sig_bin}/sha256sum" <<EOF
#!/bin/sh
echo "${pin_sha}  \${1:-}"
EOF
chmod 0755 "${sig_bin}/tar" "${sig_bin}/sha256sum"
for spec in TERM:143 INT:130 HUP:129; do
  sig="${spec%%:*}"
  want="${spec##*:}"
  sig_home="${WORK}/home-boot-sig-${sig}"
  make_home "${sig_home}"
  run_capture "${out_file}" env \
    -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
    -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
    HOME="${sig_home}" XDG_CACHE_HOME="${sig_home}/.cache" XDG_DATA_HOME="${sig_home}/.local/share" \
    XDG_STATE_HOME="${sig_home}/.local/state" PATH="${sig_bin}:${BASE_PATH}" \
    SIGNAL="${sig}" ZERODECK_BLOOD_TARBALL="${good_tarball}" \
    "${DEV}" --native --home "${sig_home}/devhome" --port "$(find_free_port)" \
    --no-frontend --no-demo-plugin bootstrap --yes --build-only
  [[ "${RC}" -eq "${want}" ]] || fail "interrupted bootstrap (${sig}) expected exit ${want}, got ${RC}"
  if find "${sig_home}/.local/share/zerodeck" -maxdepth 1 -name '.blood-extract.*' -print -quit 2>/dev/null | grep -q .; then
    fail "interrupted bootstrap (${sig}) left extraction temp directories behind"
  fi
  [[ ! -e "${sig_home}/.local/share/zerodeck/bin/blood" ]] \
    || fail "interrupted bootstrap (${sig}) installed Blood"
done

# An interrupted std-store staging copy removes std-store.new via TEMP_DIRS.
new_sig_home="${WORK}/home-boot-new-sig"
make_home "${new_sig_home}"
real_cp="$(command -v cp)"
cp_sig_bin="${WORK}/cp-sig-bin"
mkdir -p "${cp_sig_bin}"
cat > "${cp_sig_bin}/cp" <<EOF
#!/bin/bash
last=""
for arg in "\$@"; do last="\${arg}"; done
case "\${last}" in
  */std-store.new)
    mkdir -p "\${last}"
    : > "\${last}/partial"
    kill -TERM "\$PPID" 2>/dev/null || true
    exit 0
    ;;
esac
exec "${real_cp}" "\$@"
EOF
chmod 0755 "${cp_sig_bin}/cp"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE -u ZERODECK_DEV_PORT -u SERVER_PORT \
  -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL -u GIT_CONFIG_GLOBAL \
  HOME="${new_sig_home}" XDG_CACHE_HOME="${new_sig_home}/.cache" XDG_DATA_HOME="${new_sig_home}/.local/share" \
  XDG_STATE_HOME="${new_sig_home}/.local/state" PATH="${cp_sig_bin}:${stub_bin}:${BASE_PATH}" \
  ZERODECK_BLOOD_TARBALL="${good_tarball}" \
  "${DEV}" --native --home "${new_sig_home}/devhome" --port "$(find_free_port)" \
  --no-frontend --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 143 ]] || fail "interrupted std-store staging expected exit 143, got ${RC}"
[[ ! -e "${new_sig_home}/.local/share/zerodeck/std-store.new" ]] \
  || fail "interrupted bootstrap left std-store.new staging directory behind"
if find "${new_sig_home}/.local/share/zerodeck" -maxdepth 1 -name '.blood-extract.*' -print -quit 2>/dev/null | grep -q .; then
  fail "interrupted std-store staging left extraction temp directories behind"
fi

# --- User-space Node.js + pnpm download (checksum-verified) ----------------------------------
node_version="$(sed -n 's/^NODE_VERSION=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
node_pin_sha="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
if [[ "$(uname -m)" != "x86_64" && "$(uname -m)" != "amd64" ]]; then
  node_pin_sha="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
fi
node_root="${WORK}/node-tar-root"
mkdir -p "${node_root}/node-v${node_version}/bin"
cat > "${node_root}/node-v${node_version}/bin/node" <<EOF
#!/bin/sh
if [ "\${1:-}" = "--version" ]; then echo "v${node_version}"; exit 0; fi
exit 0
EOF
cat > "${node_root}/node-v${node_version}/bin/npm" <<'EOF'
#!/bin/sh
log="${FAKE_NPM_LOG:-/dev/null}"
printf '%s\n' "$*" >> "${log}"
prefix=""
for arg in "$@"; do
  if [ "${arg}" = "--prefix" ]; then
    prefix="next"
    continue
  fi
  if [ "${prefix}" = "next" ]; then
    prefix="${arg}"
    break
  fi
done
if [ -z "${prefix}" ]; then exit 1; fi
mkdir -p "${prefix}/bin"
cat > "${prefix}/bin/pnpm" <<'PNPM'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "@@PNPM_VERSION@@"; exit 0; fi
if [ "${1:-}" = "--dir" ]; then
  mkdir -p frontend/dist
  printf 'console.log("stub");\n' > frontend/dist/index.js
fi
exit 0
PNPM
chmod 0755 "${prefix}/bin/pnpm"
if [ -n "${NODE_NEW_PROBE:-}" ]; then
  mkdir -p "$(dirname "${NODE_NEW_PROBE}")"
  printf 'keep\n' > "${NODE_NEW_PROBE}"
fi
exit 0
EOF
chmod 0755 "${node_root}/node-v${node_version}/bin/node" "${node_root}/node-v${node_version}/bin/npm"
node_pnpm_version="$(sed -n 's/.*"packageManager"[[:space:]]*:[[:space:]]*"pnpm@\([^"]*\)".*/\1/p' "${ROOT}/package.json" | head -n 1)"
pnpm_pin_sha="$(sed -n 's/^PNPM_SHA256=//p' "${ROOT}/tools/node-toolchain.env" | head -n 1)"
sed -i "s/@@PNPM_VERSION@@/${node_pnpm_version}/" "${node_root}/node-v${node_version}/bin/npm"
node_tarball="${WORK}/node-v${node_version}.tar.xz"
tar -cJf "${node_tarball}" -C "${node_root}" "node-v${node_version}"
pnpm_tarball="${WORK}/pnpm-${node_pnpm_version}.tgz"
printf 'fake pnpm archive\n' > "${pnpm_tarball}"
real_sha256sum="$(command -v sha256sum)"
node_sha_bin="${WORK}/node-sha-bin"
mkdir -p "${node_sha_bin}"
cat > "${node_sha_bin}/sha256sum" <<EOF
#!/bin/sh
case "\${1:-}" in
  *pnpm-*.tgz) echo "${pnpm_pin_sha}  \${1:-}" ;;
  *) echo "${node_pin_sha}  \${1:-}" ;;
esac
EOF
chmod 0755 "${node_sha_bin}/sha256sum"

# An interrupted Node.js staging copy removes node-v*.new via TEMP_DIRS.
node_new_home="${WORK}/home-node-new-sig"
make_home "${node_new_home}"
mkdir -p "${node_new_home}/.local/share/zerodeck/bin" "${node_new_home}/.local/share/zerodeck/std-store"
write_fake_blood "${node_new_home}/.local/share/zerodeck/bin/blood"
node_new_cp_bin="${WORK}/cp-node-sig-bin"
mkdir -p "${node_new_cp_bin}"
cat > "${node_new_cp_bin}/cp" <<EOF
#!/bin/bash
last=""
for arg in "\$@"; do last="\${arg}"; done
case "\${last}" in
  */node-v*.new)
    mkdir -p "\${last}"
    : > "\${last}/partial"
    kill -TERM "\$PPID" 2>/dev/null || true
    exit 0
    ;;
esac
exec "${real_cp}" "\$@"
EOF
chmod 0755 "${node_new_cp_bin}/cp"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL -u ZERODECK_PNPM_TARBALL \
  HOME="${node_new_home}" XDG_CACHE_HOME="${node_new_home}/.cache" XDG_DATA_HOME="${node_new_home}/.local/share" \
  XDG_STATE_HOME="${node_new_home}/.local/state" PATH="${node_new_cp_bin}:${node_sha_bin}:${BASE_PATH}" \
  ZERODECK_NODE_TARBALL="${node_tarball}" ZERODECK_PNPM_TARBALL="${pnpm_tarball}" \
  "${DEV}" --native --home "${node_new_home}/devhome" --port "$(find_free_port)" \
  --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 143 ]] || fail "interrupted Node.js staging expected exit 143, got ${RC}"
[[ ! -e "${node_new_home}/.local/share/zerodeck/node/node-v${node_version}.new" ]] \
  || fail "interrupted Node.js bootstrap left node-v*.new staging directory behind"
if find "${node_new_home}/.local/share/zerodeck" -maxdepth 2 -name '.node-extract.*' -print -quit 2>/dev/null | grep -q .; then
  fail "interrupted Node.js staging left extraction temp directories behind"
fi
[[ ! -e "${node_new_home}/.local/share/zerodeck/node/node-v${node_version}" ]] \
  || fail "interrupted Node.js bootstrap installed Node.js"

node_npm_log="${WORK}/node-npm.log"
node_port="$(find_free_port)"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL -u ZERODECK_PNPM_TARBALL \
  HOME="${good_home}" XDG_CACHE_HOME="${good_home}/.cache" XDG_DATA_HOME="${good_home}/.local/share" \
  XDG_STATE_HOME="${good_home}/.local/state" PATH="${node_sha_bin}:${BASE_PATH}" \
  ZERODECK_NODE_TARBALL="${node_tarball}" ZERODECK_PNPM_TARBALL="${pnpm_tarball}" \
  FAKE_NPM_LOG="${node_npm_log}" \
  NODE_NEW_PROBE="${good_home}/.local/share/zerodeck/node/node-v${node_version}.new/sentinel" \
  "${DEV}" --native --home "${good_home}/devhome" --port "${node_port}" \
  --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 0 ]] || fail "user-space Node/pnpm bootstrap expected exit 0, got ${RC}"
assert_mentions "installed pinned Node.js ${node_version}" "installed pnpm ${node_pnpm_version}"
[[ -x "${good_home}/.local/share/zerodeck/node/node-v${node_version}/bin/node" ]] \
  || fail "bootstrap did not install the pinned Node.js"
[[ -x "${good_home}/.local/share/zerodeck/pnpm/bin/pnpm" ]] \
  || fail "bootstrap did not install pnpm into user space"
[[ -f "${good_home}/devhome/frontend-dist/index.js" ]] \
  || fail "user-space frontend build did not produce frontend-dist/index.js"
grep -q "${pnpm_tarball}" "${node_npm_log}" \
  || fail "pinned Node.js npm did not install from the verified pnpm tarball: $(cat "${node_npm_log}")"
if grep -q "pnpm@" "${node_npm_log}"; then
  fail "pinned Node.js npm still installed pnpm from an unpinned registry spec: $(cat "${node_npm_log}")"
fi
if find "${good_home}/.local/share/zerodeck" -maxdepth 2 \( -name '.node-extract.*' -o -name '.blood-extract.*' \) -print -quit | grep -q .; then
  fail "extraction temp directories were left behind"
fi
[[ -f "${good_home}/.local/share/zerodeck/node/node-v${node_version}.new/sentinel" ]] \
  || fail "successful Node install deleted a later node-v*.new directory left untracked by rotate"

# A missing user-space Blood can also be built from scratch when Node is fetched; here we only
# verify the tampered Node archive fails closed.
bad_node_home="${WORK}/home-bad-node"
make_home "${bad_node_home}"
mkdir -p "${bad_node_home}/.local/share/zerodeck/bin" "${bad_node_home}/.local/share/zerodeck/std-store"
write_fake_blood "${bad_node_home}/.local/share/zerodeck/bin/blood"
printf 'not a real Node archive\n' > "${WORK}/bad-node.tar.xz"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL -u ZERODECK_PNPM_TARBALL \
  HOME="${bad_node_home}" XDG_CACHE_HOME="${bad_node_home}/.cache" XDG_DATA_HOME="${bad_node_home}/.local/share" \
  XDG_STATE_HOME="${bad_node_home}/.local/state" PATH="${BASE_PATH}" \
  ZERODECK_NODE_TARBALL="${WORK}/bad-node.tar.xz" \
  "${DEV}" --native --home "${bad_node_home}/devhome" --port "$(find_free_port)" \
  --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "tampered Node tarball expected exit 1, got ${RC}"
assert_mentions "SHA-256 verification failed for Node.js" "refusing to install unverified Node.js"
[[ ! -e "${bad_node_home}/.local/share/zerodeck/node/node-v${node_version}" ]] \
  || fail "tampered Node tarball installed Node.js"
[[ ! -e "${bad_node_home}/devhome/frontend-dist/index.js" ]] \
  || fail "tampered Node tarball produced a frontend bundle"

# A tampered pnpm tarball fails closed after the verified Node.js install.
bad_pnpm_home="${WORK}/home-bad-pnpm"
make_home "${bad_pnpm_home}"
mkdir -p "${bad_pnpm_home}/.local/share/zerodeck/bin" "${bad_pnpm_home}/.local/share/zerodeck/std-store"
write_fake_blood "${bad_pnpm_home}/.local/share/zerodeck/bin/blood"
printf 'tampered pnpm archive\n' > "${WORK}/bad-pnpm.tgz"
node_sha_real="${WORK}/node-sha-real"
mkdir -p "${node_sha_real}"
cat > "${node_sha_real}/sha256sum" <<EOF
#!/bin/sh
case "\${1:-}" in
  *node-v*) echo "${node_pin_sha}  \${1:-}" ;;
  *) exec "${real_sha256sum}" "\$@" ;;
esac
EOF
chmod 0755 "${node_sha_real}/sha256sum"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL -u ZERODECK_PNPM_TARBALL \
  HOME="${bad_pnpm_home}" XDG_CACHE_HOME="${bad_pnpm_home}/.cache" XDG_DATA_HOME="${bad_pnpm_home}/.local/share" \
  XDG_STATE_HOME="${bad_pnpm_home}/.local/state" PATH="${node_sha_real}:${BASE_PATH}" \
  ZERODECK_NODE_TARBALL="${node_tarball}" ZERODECK_PNPM_TARBALL="${WORK}/bad-pnpm.tgz" \
  "${DEV}" --native --home "${bad_pnpm_home}/devhome" --port "$(find_free_port)" \
  --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "tampered pnpm tarball expected exit 1, got ${RC}"
assert_mentions "SHA-256 verification failed for pnpm" "refusing to install unverified pnpm"
[[ ! -e "${bad_pnpm_home}/.local/share/zerodeck/pnpm/bin/pnpm" ]] \
  || fail "tampered pnpm tarball installed pnpm"
if find "${bad_pnpm_home}/.local/share/zerodeck" -maxdepth 2 -name '.node-extract.*' -print -quit | grep -q .; then
  fail "tampered pnpm run left Node extraction temp directories behind"
fi

# A Node archive containing a symlink escaping the extraction tree is rejected.
node_link_root="${WORK}/node-link-root"
cp -a "${node_root}" "${node_link_root}"
ln -s "../../outside" "${node_link_root}/node-v${node_version}/escape"
node_link_tarball="${WORK}/node-link.tar.xz"
tar -cJf "${node_link_tarball}" -C "${node_link_root}" "node-v${node_version}"
link_node_home="${WORK}/home-node-link"
make_home "${link_node_home}"
mkdir -p "${link_node_home}/.local/share/zerodeck/bin" "${link_node_home}/.local/share/zerodeck/std-store"
write_fake_blood "${link_node_home}/.local/share/zerodeck/bin/blood"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL -u ZERODECK_PNPM_TARBALL \
  HOME="${link_node_home}" XDG_CACHE_HOME="${link_node_home}/.cache" XDG_DATA_HOME="${link_node_home}/.local/share" \
  XDG_STATE_HOME="${link_node_home}/.local/state" PATH="${node_sha_bin}:${BASE_PATH}" \
  ZERODECK_NODE_TARBALL="${node_link_tarball}" ZERODECK_PNPM_TARBALL="${pnpm_tarball}" \
  "${DEV}" --native --home "${link_node_home}/devhome" --port "$(find_free_port)" \
  --no-demo-plugin bootstrap --yes --build-only
[[ "${RC}" -eq 1 ]] || fail "Node symlink escape tarball expected exit 1, got ${RC}"
assert_mentions "refusing Node.js tarball with unsafe link targets"
[[ ! -e "${link_node_home}/.local/share/zerodeck/node/node-v${node_version}" ]] \
  || fail "Node symlink escape tarball installed Node.js"

# An already installed user-space toolchain is reused by a fresh dev home without downloading.
reuse_home="${WORK}/home-reuse-node"
make_home "${reuse_home}"
reuse_port="$(find_free_port)"
reuse_marker="${WORK}/reuse-docker-marker"
run_capture "${out_file}" env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u ZERODECK_NODE_TARBALL -u ZERODECK_PNPM_TARBALL -u ZERODECK_FRONTEND_IMAGE -u GIT_CONFIG_GLOBAL \
  HOME="${reuse_home}" XDG_CACHE_HOME="${good_home}/.cache" XDG_DATA_HOME="${good_home}/.local/share" \
  XDG_STATE_HOME="${reuse_home}/.local/state" PATH="${poison_dir}:${BASE_PATH}" \
  DOCKER_MARKER="${reuse_marker}" FAKE_BLOOD_LOG="${fake_log}" \
  "${DEV}" --native --home "${reuse_home}/devhome" --port "${reuse_port}" \
  --no-demo-plugin setup
[[ "${RC}" -eq 0 ]] || fail "reuse of user-space Node/pnpm expected exit 0, got ${RC}"
assert_mentions "using user-space Node.js ${node_version} and pnpm ${node_pnpm_version}"
[[ -f "${reuse_home}/devhome/frontend-dist/index.js" ]] \
  || fail "reuse of user-space toolchain did not build frontend-dist/index.js"
[[ ! -e "${reuse_marker}" ]] || fail "user-space frontend build invoked docker"

# --- Readiness without curl/wget and worker-failure reporting --------------------------------
http_bin="${WORK}/http-bin"
make_filtered_bin "${http_bin}" curl wget docker blood
[[ ! -e "${http_bin}/curl" && ! -e "${http_bin}/wget" ]] || fail "restricted bin still has curl/wget"
run_home="${WORK}/home-run"
make_home "${run_home}"
mkdir -p "${run_home}/devhome/bin"
cat > "${run_home}/devhome/bin/zerodeckd" <<'PY'
#!/usr/bin/env python3
import http.server
import signal
import sys

if "--healthcheck" in sys.argv:
    sys.exit(1)
port = 1337
args = sys.argv[1:]
for index, value in enumerate(args):
    if value == "--port" and index + 1 < len(args):
        port = int(args[index + 1])

print("zerodeckd worker failed plugin=CI Echo error=boom", file=sys.stderr, flush=True)

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        paths = {
            "/healthz": (200, b"ok"),
            "/auth/token": (200, b"test-token"),
            "/readyz": (200, b'{"python_host_ready":true,"frontend_ready":true}'),
        }
        code, body = paths.get(self.path, (404, b""))
        self.send_response(code)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        return

def stop(*_args):
    sys.exit(0)

signal.signal(signal.SIGTERM, stop)
http.server.HTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY
for b in zerodeck zerodeckctl; do
  printf '#!/bin/sh\nexit 0\n' > "${run_home}/devhome/bin/${b}"
done
chmod +x "${run_home}/devhome/bin/zerodeckd" "${run_home}/devhome/bin/zerodeck" "${run_home}/devhome/bin/zerodeckctl"
touch -d "+1 hour" "${run_home}/devhome/bin/zerodeckd" "${run_home}/devhome/bin/zerodeck" "${run_home}/devhome/bin/zerodeckctl"
env -u BLOOD_VERSION -u BLOOD_IMAGE ROOT="${ROOT}" HOME_DIR="${run_home}/devhome" RUNTIME=native \
  bash -c 'set -euo pipefail; die() { exit 1; }; . "$1/scripts/lib/dev-build.sh"; BLOOD_BUILD_INPUTS="$(blood_input_files)"; write_blood_build_manifest' \
  _ "${ROOT}"
run_port="$(find_free_port)"
run_out="${WORK}/run-out.log"
env \
  -u ZERODECK_BLOOD_CACHE -u ZERODECK_BLOOD_TARBALL -u ZERODECK_DEV_RUNTIME -u ZERODECK_DEV_IMAGE \
  -u ZERODECK_DEV_PORT -u SERVER_PORT -u BLOOD_STD_STORE -u ZERODECK_PYTHON_BIN -u ZERODECK_READY_URL \
  -u GIT_CONFIG_GLOBAL \
  HOME="${run_home}" XDG_CACHE_HOME="${run_home}/.cache" XDG_DATA_HOME="${run_home}/.local/share" \
  XDG_STATE_HOME="${run_home}/.local/state" PATH="${fake_blood_dir}:${http_bin}" \
  "${DEV}" --native --home "${run_home}/devhome" --port "${run_port}" \
  --no-frontend --no-demo-plugin --no-cef-check run >"${run_out}" 2>&1 &
dev_pid=$!
PIDS+=("${dev_pid}")
ready_seen=0
for _ in $(seq 1 100); do
  if ! kill -0 "${dev_pid}" 2>/dev/null; then
    OUT="$(cat "${run_out}")"
    fail "run exited before reporting readiness"
  fi
  if grep -q 'ZeroDeck is reachable' "${run_out}" 2>/dev/null; then
    ready_seen=1
    break
  fi
  sleep 0.1
done
OUT="$(cat "${run_out}")"
[[ "${ready_seen}" -eq 1 ]] || fail "dev run did not report reachable readiness without curl/wget"
assert_mentions "plugin worker failed during startup" "ZeroDeck is reachable, but plugin workers failed" "worker failed plugin=CI Echo"
assert_not_mentions "ZeroDeck is ready"
kill -TERM "${dev_pid}" 2>/dev/null || true
set +e
wait "${dev_pid}"
run_rc=$?
set -e
[[ "${run_rc}" -eq 0 ]] || fail "dev run after SIGTERM exited ${run_rc}"
grep -q 'worker failed plugin=CI Echo' "${run_home}/devhome/logs/daemon.log" || fail "daemon.log missing worker failed line"

printf 'dev-bootstrap: PASS\n'
