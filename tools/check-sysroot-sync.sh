#!/usr/bin/env bash
# Guard the duplicated glibc-sysroot build stage and sysroot copy/rewrite block.
#
# Dockerfile and tools/blood/Dockerfile use different build contexts (repository root vs
# tools/blood), so the only allowed difference is the `glibc-sysroot-clang` COPY source path.
# Everything else must stay identical so both link sysroots move together.
#
# Usage: tools/check-sysroot-sync.sh [workspace-root]

set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="${1:-$(cd "${script_dir}/.." && pwd)}"
MAIN="${ROOT}/Dockerfile"
BLOOD="${ROOT}/tools/blood/Dockerfile"

for file in "${MAIN}" "${BLOOD}"; do
  if [[ ! -f "${file}" ]]; then
    echo "check-sysroot-sync: missing ${file}" >&2
    exit 1
  fi
done

extract_stage() {
  local file="$1" stage="$2"
  awk -v stage="${stage}" '
    $0 ~ ("^FROM[[:space:]].*[[:space:]]AS[[:space:]]" stage "[[:space:]]*$") {
      found = 1
      print
      next
    }
    found && /^FROM[[:space:]]/ { exit }
    found { print }
  ' "${file}"
}

extract_sysroot_block() {
  local file="$1"
  awk '
    /^COPY --from=glibc-sysroot[[:space:]]/ { found = 1 }
    found { print }
    found && /chmod -R a[+]rX \/opt\/glibc-sysroot[[:space:]]*$/ { done = 1; exit }
    END { if (!found || !done) exit 2 }
  ' "${file}"
}

tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

extract_stage "${MAIN}" glibc-sysroot > "${tmp}/main-stage"
extract_stage "${BLOOD}" glibc-sysroot > "${tmp}/blood-stage"
if [[ ! -s "${tmp}/main-stage" ]]; then
  echo "check-sysroot-sync: Dockerfile has no glibc-sysroot stage" >&2
  exit 1
fi
if [[ ! -s "${tmp}/blood-stage" ]]; then
  echo "check-sysroot-sync: tools/blood/Dockerfile has no glibc-sysroot stage" >&2
  exit 1
fi

if ! extract_sysroot_block "${MAIN}" > "${tmp}/main-block"; then
  echo "check-sysroot-sync: Dockerfile has no complete /opt/glibc-sysroot copy/rewrite block" >&2
  exit 1
fi
if ! extract_sysroot_block "${BLOOD}" > "${tmp}/blood-block"; then
  echo "check-sysroot-sync: tools/blood/Dockerfile has no complete /opt/glibc-sysroot copy/rewrite block" >&2
  exit 1
fi
sed 's|^COPY tools/blood/glibc-sysroot-clang /opt/glibc-sysroot/bin/clang$|COPY glibc-sysroot-clang /opt/glibc-sysroot/bin/clang|' \
  "${tmp}/main-block" > "${tmp}/main-block-normalized"

fail=0
if ! diff -u --label Dockerfile:glibc-sysroot --label tools/blood/Dockerfile:glibc-sysroot \
  "${tmp}/main-stage" "${tmp}/blood-stage"; then
  fail=1
fi
if ! diff -u --label Dockerfile:sysroot-block --label tools/blood/Dockerfile:sysroot-block \
  "${tmp}/main-block-normalized" "${tmp}/blood-block"; then
  fail=1
fi

if [[ "${fail}" -ne 0 ]]; then
  echo "check-sysroot-sync: Dockerfile and tools/blood/Dockerfile glibc-sysroot setup diverged" >&2
  exit 1
fi
echo "check-sysroot-sync: ok (glibc-sysroot stage and sysroot block in sync)"
