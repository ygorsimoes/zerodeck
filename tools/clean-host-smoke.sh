#!/usr/bin/env bash
# Clean-host diagnostics smoke for the documented developer entrypoint.
#
# Runs inside a bare non-root Debian container with PATH=/usr/bin:/bin, a scratch HOME and no
# Blood or Docker installed. It exercises only the diagnostic paths with stub binaries; it never
# builds images, compiles code or reaches the network.
set -euo pipefail

REPO="${REPO:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
DEV="${REPO}/scripts/dev"
MODE="${1:-smoke}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-clean-host.XXXXXX")"
EXTRA_ENV=()
cleanup() {
  chmod -R u+w "${WORK}" 2>/dev/null || true
  rm -rf "${WORK}"
}
trap cleanup EXIT

fail() {
  printf 'clean-host-smoke: FAIL: %s\n' "$1" >&2
  if [[ -n "${LAST_OUT:-}" ]]; then
    printf -- '--- output (exit %s) ---\n%s\n--- end output ---\n' "${LAST_RC:-?}" "${LAST_OUT}" >&2
  fi
  exit 1
}
pass() {
  printf 'clean-host-smoke: ok: %s\n' "$1"
}

BLOOD_VERSION="$(sed -n 's/^BLOOD_VERSION=//p' "${REPO}/tools/blood/toolchain.env" | head -n 1)"
[[ -n "${BLOOD_VERSION}" ]] || fail "tools/blood/toolchain.env does not define BLOOD_VERSION"
BLOOD_VERSION_RE="${BLOOD_VERSION//./\\.}"

write_stub() {
  local path="$1"
  local content="$2"
  printf '%s\n' "${content}" > "${path}"
  chmod 0755 "${path}"
}

if [[ ! -x "${DEV}" ]]; then
  fail "documented entrypoint is missing or not executable: ${DEV}"
fi

mkdir -p \
  "${WORK}/bin-docker-down" \
  "${WORK}/bin-docker-denied" \
  "${WORK}/bin-blood-old"

# Docker CLI present but the daemon socket is unreachable.
# shellcheck disable=SC2016 # Stub body expands variables when executed, not when written.
write_stub "${WORK}/bin-docker-down/docker" '#!/bin/sh
case "${1:-}" in
  info)
    echo "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?" >&2
    exit 1
    ;;
  --version|version)
    echo "Docker version 29.0.0, build stub"
    exit 0
    ;;
  *)
    echo "docker stub: $*" >&2
    exit 1
    ;;
esac'

# Docker CLI present but the current user cannot access the daemon socket.
# shellcheck disable=SC2016 # Stub body expands variables when executed, not when written.
write_stub "${WORK}/bin-docker-denied/docker" '#!/bin/sh
case "${1:-}" in
  info)
    echo "permission denied while trying to connect to the Docker daemon socket at unix:///var/run/docker.sock" >&2
    exit 1
    ;;
  --version|version)
    echo "Docker version 29.0.0, build stub"
    exit 0
    ;;
  *)
    echo "docker stub: $*" >&2
    exit 1
    ;;
esac'

# Host Blood present, but never the pinned version from tools/blood/toolchain.env.
# shellcheck disable=SC2016 # Stub body expands variables when executed, not when written.
write_stub "${WORK}/bin-blood-old/blood" '#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "blood 0.0.0-old (fixture)"
  exit 0
fi
echo "blood stub: $*" >&2
exit 1'

# Runs ./scripts/dev from the repository root with a fresh scratch HOME/XDG dirs and a minimal
# PATH: only the selected stub directory is prepended to /usr/bin:/bin.
run_dev() {
  local label="$1"
  local stub_dir="$2"
  shift 2
  local home="${WORK}/home-${label}"
  mkdir -p "${home}"
  local path="/usr/bin:/bin"
  if [[ -n "${stub_dir}" ]]; then
    path="${stub_dir}:${path}"
  fi
  set +e
  LAST_OUT="$(cd "${REPO}" && env -i \
    HOME="${home}" \
    PATH="${path}" \
    XDG_CACHE_HOME="${home}/.cache" \
    XDG_DATA_HOME="${home}/.local/share" \
    XDG_STATE_HOME="${home}/.local/state" \
    TMPDIR="${WORK}" \
    ZERODECK_BLOOD_CACHE="${home}/.cache/blood" \
    "${EXTRA_ENV[@]}" \
    ./scripts/dev "$@" 2>&1)"
  LAST_RC=$?
  set -e
}

expect_rc() {
  local want="$1"
  local what="$2"
  if [[ "${LAST_RC}" -eq "${want}" ]]; then
    pass "${what}"
  else
    fail "${what}: expected exit ${want}, got ${LAST_RC}"
  fi
}

expect_nonzero() {
  local what="$1"
  if [[ "${LAST_RC}" -ne 0 ]]; then
    pass "${what}"
  else
    fail "${what}: expected a non-zero exit"
  fi
}

expect_contains() {
  local needle="$1"
  local what="$2"
  case "${LAST_OUT}" in
    *"${needle}"*) pass "${what}" ;;
    *) fail "${what}: output is missing '${needle}'" ;;
  esac
}

expect_ci_contains() {
  local pattern="$1"
  local what="$2"
  if grep -Eiq -- "${pattern}" <<<"${LAST_OUT}"; then
    pass "${what}"
  else
    fail "${what}: output does not match /${pattern}/i"
  fi
}

expect_absent() {
  local needle="$1"
  local what="$2"
  case "${LAST_OUT}" in
    *"${needle}"*) fail "${what}: output unexpectedly contains '${needle}'" ;;
    *) pass "${what}" ;;
  esac
}

write_bootstrap_stubs() {
  local dir="$1" with_blood="$2" with_xz="$3"
  mkdir -p "${dir}"
  # shellcheck disable=SC2016 # Stub body expands variables when executed, not when written.
  write_stub "${dir}/clang" '#!/bin/sh
if [ "${1:-}" = "--version" ]; then echo "clang version 18.0.0"; exit 0; fi
exit 0'
  write_stub "${dir}/ld.lld" '#!/bin/sh
echo "LLD 18.0.0"
exit 0'
  # shellcheck disable=SC2016 # Stub body expands variables when executed, not when written.
  write_stub "${dir}/python3" '#!/bin/sh
case "${1:-}" in
  --version) echo "Python 3.11.0" ;;
  -c) exit 0 ;;
  *) exit 1 ;;
esac'
  write_stub "${dir}/git" '#!/bin/sh
exit 0'
  if [[ "${with_blood}" == "1" ]]; then
    write_stub "${dir}/blood" "#!/bin/sh
if [ \"\${1:-}\" = \"--version\" ]; then echo \"blood ${BLOOD_VERSION} (fixture)\"; exit 0; fi
if [ \"\${1:-}\" = \"pkg\" ]; then exit 0; fi
if [ \"\${1:-}\" = \"build\" ]; then
  shift
  while [ \$# -gt 0 ]; do
    if [ \"\$1\" = \"-o\" ]; then
      shift
      mkdir -p \"\$(dirname \"\$1\")\"
      printf \"#!/bin/sh\\\\nexit 0\\\\n\" > \"\$1\"
      chmod 0755 \"\$1\"
    fi
    shift
  done
  exit 0
fi
exit 0"
  fi
  if [[ "${with_xz}" == "1" ]]; then
    write_stub "${dir}/xz" '#!/bin/sh
exit 0'
  fi
}

if [[ "${MODE}" == "bootstrap" ]]; then
  # Fixture runs with bind-mounted fake compiler headers/runtime libs and stub tools, used to
  # exercise the bootstrap downloader's fail-closed verification and prerequisites offline.
  node_version="$(sed -n 's/^NODE_VERSION=//p' "${REPO}/tools/node-toolchain.env" | head -n 1)"
  pnpm_version="$(sed -n 's/^PNPM_VERSION=//p' "${REPO}/tools/node-toolchain.env" | head -n 1)"
  node_pin_sha="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${REPO}/tools/node-toolchain.env" | head -n 1)"
  if [[ "$(uname -m)" != "x86_64" && "$(uname -m)" != "amd64" ]]; then
    node_pin_sha="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${REPO}/tools/node-toolchain.env" | head -n 1)"
  fi
  write_bootstrap_stubs "${WORK}/bin-stub" 0 0
  printf 'not the pinned Blood archive\n' > "${WORK}/corrupt-blood.tar.gz"
  EXTRA_ENV=("ZERODECK_BLOOD_TARBALL=${WORK}/corrupt-blood.tar.gz")
  run_dev bootstrap-fixture "${WORK}/bin-stub" \
    bootstrap --native --build-only --yes --no-frontend --no-demo-plugin \
    --home "${WORK}/home-bootstrap-fixture/dev-home" --port 19337
  expect_nonzero "corrupted Blood tarball fails closed"
  expect_contains "SHA-256 verification failed" "corrupted Blood tarball reports the digest mismatch"
  expect_contains "refusing to install unverified Blood" "corrupted Blood tarball refuses installation"
  expect_absent "bootstrap: installed Blood" "corrupted Blood tarball is not installed"
  if [[ -e "${WORK}/home-bootstrap-fixture/.local/share/zerodeck/bin/blood" ]]; then
    fail "corrupted Blood tarball still populated the user-space install"
  fi
  pass "corrupted Blood tarball left the user-space install empty"

  # Corrupted Node.js archive fails closed once a valid host Blood is available.
  write_bootstrap_stubs "${WORK}/bin-host-xz" 1 1
  printf 'not the pinned Node archive\n' > "${WORK}/corrupt-node.tar.xz"
  EXTRA_ENV=("ZERODECK_NODE_TARBALL=${WORK}/corrupt-node.tar.xz")
  run_dev bootstrap-node-fixture "${WORK}/bin-host-xz" \
    bootstrap --native --build-only --yes --no-demo-plugin \
    --home "${WORK}/home-bootstrap-node-fixture/dev-home" --port 19337
  expect_nonzero "corrupted Node.js tarball fails closed"
  expect_contains "SHA-256 verification failed for Node.js" "corrupted Node.js tarball reports the digest mismatch"
  expect_contains "refusing to install unverified Node.js" "corrupted Node.js tarball refuses installation"
  expect_absent "installed pinned Node.js" "corrupted Node.js tarball is not installed"
  if [[ -e "${WORK}/home-bootstrap-node-fixture/.local/share/zerodeck/node" ]]; then
    fail "corrupted Node.js tarball populated the user-space install"
  fi
  pass "corrupted Node.js tarball left the user-space install empty"

  # Missing host Blood with corrupted Blood and Node tarballs: bootstrap must fail closed on the
  # Blood digest before the corrupted Node.js tarball or any /downloads permission error.
  write_bootstrap_stubs "${WORK}/bin-no-blood" 0 1
  EXTRA_ENV=(
    "ZERODECK_BLOOD_TARBALL=${WORK}/corrupt-blood.tar.gz"
    "ZERODECK_NODE_TARBALL=${WORK}/corrupt-node.tar.xz"
  )
  run_dev bootstrap-missing-blood-digest "${WORK}/bin-no-blood" \
    bootstrap --native --build-only --yes --no-demo-plugin \
    --home "${WORK}/home-bootstrap-missing-blood-digest/dev-home" --port 19337
  expect_nonzero "missing host Blood with corrupted tarballs fails closed"
  expect_contains "SHA-256 verification failed for Blood" "missing host Blood reports the Blood digest mismatch first"
  expect_absent "SHA-256 verification failed for Node.js" "missing host Blood fails before the corrupted Node.js tarball"
  expect_absent "cannot create download directory /downloads" "missing host Blood never falls back to /downloads"
  expect_absent "Permission denied" "missing host Blood reports no raw permission error"
  pass "missing host Blood failed on the Blood digest before the Node tarball"

  # Without a local Blood tarball and with no network, the download fails after creating the
  # downloads directory under the resolved user cache (never /downloads).
  EXTRA_ENV=("ZERODECK_NODE_TARBALL=${WORK}/corrupt-node.tar.xz")
  run_dev bootstrap-missing-blood-download "${WORK}/bin-no-blood" \
    bootstrap --native --build-only --yes --no-demo-plugin \
    --home "${WORK}/home-bootstrap-missing-blood-download/dev-home" --port 19337
  expect_nonzero "missing host Blood without network fails closed"
  expect_absent "cannot create download directory /downloads" "missing host Blood download never targets /downloads"
  expect_absent "Permission denied" "missing host Blood download reports no raw permission error"
  expect_contains "failed to download" "missing host Blood reports the failed pinned download"
  if [[ ! -d "${WORK}/home-bootstrap-missing-blood-download/.cache/blood/downloads" ]]; then
    fail "missing host Blood did not create downloads under the resolved Blood cache"
  fi
  pass "missing host Blood resolved CACHE_HOST for the downloads directory"

  # Missing xz is preflighted before any Node.js download or checksum work.
  write_bootstrap_stubs "${WORK}/bin-host-no-xz" 1 0
  no_xz_path="${WORK}/path-no-xz"
  mkdir -p "${no_xz_path}"
  for f in /usr/bin/* /bin/*; do
    [[ -e "${f}" ]] || continue
    base="${f##*/}"
    case "${base}" in
      xz|xzcat|unxz|lzma|unlzma|lzmadec) continue ;;
    esac
    [[ -e "${no_xz_path}/${base}" ]] || ln -s "${f}" "${no_xz_path}/${base}" 2>/dev/null || true
  done
  printf 'not the pinned Node archive\n' > "${WORK}/dummy-node.tar.xz"
  EXTRA_ENV=(
    "PATH=${WORK}/bin-host-no-xz:${no_xz_path}"
    "ZERODECK_NODE_TARBALL=${WORK}/dummy-node.tar.xz"
  )
  run_dev bootstrap-no-xz "${WORK}/bin-host-no-xz" \
    bootstrap --native --build-only --yes --no-demo-plugin \
    --home "${WORK}/home-bootstrap-no-xz/dev-home" --port 19337
  expect_nonzero "missing xz fails before Node.js download"
  expect_contains "xz is required" "missing xz names the extraction requirement"
  expect_contains "--docker" "missing xz names the Docker alternative"
  expect_contains "Distrobox" "missing xz names the Distrobox alternative"
  expect_absent "SHA-256 verification failed" "missing xz fails before checksum verification"
  expect_absent "installed pinned Node.js" "missing xz does not install Node.js"
  if [[ -e "${WORK}/home-bootstrap-no-xz/.local/share/zerodeck/node" ]]; then
    fail "missing xz still populated the user-space Node install"
  fi
  pass "missing xz failed closed before downloading"

  # pnpm tarball checksum mismatch fails closed after the verified Node.js extraction.
  pnpm_bin="${WORK}/bin-pnpm"
  write_bootstrap_stubs "${pnpm_bin}" 1 1
  cat > "${pnpm_bin}/tar" <<EOF
#!/bin/sh
case "\${1:-}" in
  -tJf|-tJvf)
    printf 'node-v${node_version}/bin/node\\nnode-v${node_version}/bin/npm\\n'
    exit 0
    ;;
  -xJf)
    shift
    dest=""
    while [ \$# -gt 0 ]; do
      if [ "\${1:-}" = "-C" ]; then dest="\${2:-}"; shift; fi
      shift
    done
    mkdir -p "\${dest}/node-v${node_version}/bin"
    printf '#!/bin/sh\\nif [ "\${1:-}" = "--version" ]; then echo "v${node_version}"; exit 0; fi\\nexit 0\\n' > "\${dest}/node-v${node_version}/bin/node"
    printf '#!/bin/sh\\nexit 0\\n' > "\${dest}/node-v${node_version}/bin/npm"
    chmod 0755 "\${dest}/node-v${node_version}/bin/node" "\${dest}/node-v${node_version}/bin/npm"
    exit 0
    ;;
esac
exit 1
EOF
  cat > "${pnpm_bin}/sha256sum" <<EOF
#!/bin/sh
case "\${1:-}" in
  *node-v*) echo "${node_pin_sha}  \${1:-}" ;;
  *) exec /usr/bin/sha256sum "\$@" ;;
esac
EOF
  chmod 0755 "${pnpm_bin}/tar" "${pnpm_bin}/sha256sum"
  printf 'stub node archive\n' > "${WORK}/node-v${node_version}-linux-x64.tar.xz"
  printf 'not the pinned pnpm archive\n' > "${WORK}/bad-pnpm.tgz"
  EXTRA_ENV=(
    "ZERODECK_NODE_TARBALL=${WORK}/node-v${node_version}-linux-x64.tar.xz"
    "ZERODECK_PNPM_TARBALL=${WORK}/bad-pnpm.tgz"
  )
  run_dev bootstrap-pnpm-fixture "${pnpm_bin}" \
    bootstrap --native --build-only --yes --no-demo-plugin \
    --home "${WORK}/home-bootstrap-pnpm-fixture/dev-home" --port 19337
  expect_nonzero "corrupted pnpm tarball fails closed"
  expect_contains "SHA-256 verification failed for pnpm" "corrupted pnpm tarball reports the digest mismatch"
  expect_contains "refusing to install unverified pnpm" "corrupted pnpm tarball refuses installation"
  expect_absent "installed pnpm ${pnpm_version}" "corrupted pnpm tarball is not installed"
  if [[ -e "${WORK}/home-bootstrap-pnpm-fixture/.local/share/zerodeck/pnpm/bin/pnpm" ]]; then
    fail "corrupted pnpm tarball still populated the user-space pnpm prefix"
  fi
  pass "corrupted pnpm tarball left the user-space prefix empty"
  printf 'clean-host-smoke: bootstrap fixtures failed closed\n'
  exit 0
fi

if [[ "${MODE}" != "smoke" ]]; then
  fail "unknown clean-host-smoke mode: ${MODE}"
fi

# 1. Documented help works without any runtime or side effects.
run_dev help "" --help
expect_rc 0 "./scripts/dev --help exits 0"
expect_contains "Usage" "./scripts/dev --help prints usage"
expect_contains "bootstrap" "./scripts/dev --help lists bootstrap"

run_dev help-sh "" --help
expect_rc 0 "./scripts/dev.sh --help exits 0"

# 2. Missing runtime diagnostics (auto, --native, --docker) are specific and actionable.
run_dev auto "" --home "${WORK}/home-auto/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "auto mode fails without Blood or Docker"
expect_ci_contains 'blood' "auto mode names Blood"
expect_ci_contains 'docker' "auto mode names Docker"
expect_contains "next:" "auto mode prints a next step"
expect_absent "cannot create dev home" "preflight runs before dev-home creation"
expect_absent "Permission denied" "no raw permission error before the runtime check"

run_dev native "" --native --home "${WORK}/home-native/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "--native fails without host Blood"
expect_ci_contains "blood( |/)${BLOOD_VERSION_RE}|blood .*${BLOOD_VERSION_RE}" "--native error names Blood ${BLOOD_VERSION}"
expect_ci_contains 'not found' "--native error explains Blood is absent"
expect_contains "next:" "--native error prints a next step"

run_dev docker-missing "" --docker --home "${WORK}/home-docker/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "--docker fails without a docker CLI"
expect_ci_contains 'docker' "--docker error names Docker"
expect_ci_contains 'cli|not found|missing|unavailable|requires docker|command' "--docker error distinguishes a missing CLI"
expect_contains "next:" "--docker missing CLI prints a next step"

# 3. Host Blood wrong version is distinguished from no Blood.
run_dev wrong-blood "${WORK}/bin-blood-old" --native --home "${WORK}/home-wrong/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "wrong host Blood version fails"
expect_ci_contains '0\.0\.0-old|version' "wrong Blood diagnostic names the version"
expect_ci_contains "${BLOOD_VERSION_RE}" "wrong Blood diagnostic names the pinned version"
expect_contains "next:" "wrong Blood diagnostic prints a next step"

# 4. Docker CLI present but runtime states are distinguished.
run_dev docker-down "${WORK}/bin-docker-down" --docker --home "${WORK}/home-down/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "docker daemon down fails"
expect_ci_contains 'daemon' "docker daemon down names the daemon"
expect_ci_contains 'not running|not reachable|unreachable|stopped|cannot connect|connect' "docker daemon down explains the socket state"
expect_contains "next:" "docker daemon down prints a next step"

run_dev docker-denied "${WORK}/bin-docker-denied" --docker --home "${WORK}/home-denied/dev-home" --no-frontend --no-demo-plugin --port 19337
expect_nonzero "docker permission denied fails"
expect_ci_contains 'permission denied' "docker permission denied names permission denied"
expect_contains "next:" "docker permission denied prints a next step"

# 5. doctor reports grouped [fail] lines with fixes and a non-zero exit on a bare host.
run_dev doctor "" doctor --home "${WORK}/home-doctor/dev-home"
expect_nonzero "doctor exits non-zero on a bare host"
expect_contains "[fail]" "doctor reports failing checks with [fail]"
expect_contains "fix:" "doctor prints fix commands for failures"
expect_ci_contains 'doctor: [0-9]+ ok' "doctor prints the summary line"
expect_ci_contains 'warn' "doctor summary lists warn count"
expect_ci_contains 'fail' "doctor summary lists fail count"
expect_contains "[fail] libsodium.so.23:" "doctor reports missing libsodium.so.23"
expect_contains "provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside the container image / a Distrobox (stock SteamOS may not ship it)" "doctor libsodium fix is honest and actionable"
expect_absent "SteamOS ships libsodium23" "doctor does not claim stock SteamOS ships libsodium23"
expect_contains "[warn] host toolchain:" "doctor reports missing host frontend toolchain"
expect_absent "install Node >= 26 and pnpm@" "doctor does not duplicate the bootstrap-installed toolchain clause"

# 6. Header detection also probes multiarch/pkg-config include directories.
mkdir -p "${WORK}/stub-include/openssl" "${WORK}/pkgconfig-bin"
: > "${WORK}/stub-include/openssl/ssl.h"
: > "${WORK}/stub-include/sodium.h"
cat > "${WORK}/pkgconfig-bin/pkg-config" <<EOF
#!/bin/sh
case "\${1:-}" in
  --variable=includedir) echo "${WORK}/stub-include" ;;
  *) exit 1 ;;
esac
EOF
chmod 0755 "${WORK}/pkgconfig-bin/pkg-config"
run_dev doctor-pkgconfig "${WORK}/pkgconfig-bin" doctor --home "${WORK}/home-doctor-pkgconfig/dev-home"
expect_nonzero "doctor on a bare host still reports failing runtime checks"
expect_contains "[ok]   libssl-dev" "doctor finds OpenSSL headers via pkg-config include dir"
expect_contains "[ok]   libsodium-dev" "doctor finds libsodium headers via pkg-config include dir"

# 7. The repo checkout was never modified (the CI mount is read-only anyway).
for side_effect in ".dev-home" "dev-home" "frontend-src"; do
  if [[ -e "${REPO}/${side_effect}" ]]; then
    fail "diagnostics created unexpected path in the checkout: ${side_effect}"
  fi
done
pass "diagnostics left the checkout untouched"

printf 'clean-host-smoke: all checks passed\n'
