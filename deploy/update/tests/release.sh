#!/usr/bin/env bash
# Validate the exact release archive passed to publication and exercise the packaging failure modes.
#
#   bash deploy/update/tests/release.sh dist/zerodeck-v0.1.0-linux-x86_64.tar.gz
#   ZERODECK_EXPECTED_VERSION=0.1.0 ZERODECK_EXPECTED_BUILD_ID=v0.1.0-abc \
#     bash deploy/update/tests/release.sh dist/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz
#
# `ZERODECK_RELEASE_SKIP_SIMULATIONS=1` validates one archive and skips the publish/signing simulations.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
python="${PYTHON:-python3}"

release_tool() {
    local bin="${ZERODECK_RELEASE_BIN:-${repo_root}/.blood/bin/zerodeck-release}"
    if [[ ! -x "${bin}" ]]; then
        just --justfile "${repo_root}/justfile" _blood-build-release >&2
    fi
    "${bin}" "$@"
}

usage() {
    echo "usage: $0 [--validate-only|--self-test] <archive>" >&2
    exit 2
}

# A regular file listing avoids a SIGPIPE race under `pipefail`: `grep -q` exits on the first
# match, which can kill a large `tar -tzf` producer and turn the condition false.
archive_has_current_docs() {
    local archive="$1" listing="$2"
    tar -tzf "${archive}" > "${listing}"
    grep -q '/docs/README\.md$' "${listing}"
}

if [[ "${1:-}" == "--self-test" ]]; then
    [[ $# -eq 1 ]] || usage
    tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-release-self-test.XXXXXX")"
    trap 'rm -rf "${tmp}"' EXIT
    "${python}" - "${tmp}/large.tar.gz" "${tmp}/nodocs.tar.gz" <<'PY'
import io
import sys
import tarfile

with tarfile.open(sys.argv[1], "w:gz") as tf:
    for name in ["wrapper/docs/README.md"] + [f"wrapper/filler/file{i:05d}.txt" for i in range(20000)]:
        data = b"x"
        info = tarfile.TarInfo(name)
        info.size = len(data)
        info.mode = 0o644
        tf.addfile(info, io.BytesIO(data))
with tarfile.open(sys.argv[2], "w:gz") as tf:
    for i in range(200):
        data = b"x"
        info = tarfile.TarInfo(f"wrapper/filler/file{i:05d}.txt")
        info.size = len(data)
        info.mode = 0o644
        tf.addfile(info, io.BytesIO(data))
PY
    if ! archive_has_current_docs "${tmp}/large.tar.gz" "${tmp}/large.entries"; then
        echo "error: current-doc detection missed docs/README.md in a large archive" >&2
        exit 1
    fi
    if archive_has_current_docs "${tmp}/nodocs.tar.gz" "${tmp}/nodocs.entries"; then
        echo "error: current-doc detection matched an archive without docs/README.md" >&2
        exit 1
    fi
    echo "release archive current-docs detection self-test passed"
    exit 0
fi

validate_only=0
if [[ "${1:-}" == "--validate-only" ]]; then
    validate_only=1
    shift
fi
[[ $# -eq 1 ]] || usage
archive="$1"
[[ -f "${archive}" ]] || { echo "release archive not found: ${archive}" >&2; exit 1; }
archive="$(cd "$(dirname "${archive}")" && pwd)/$(basename "${archive}")"
name="$(basename "${archive}")"

case "${name}" in
    *.managed.tar.gz) mode=managed ;;
    *.tar.gz) mode=manual ;;
    *) echo "unsupported release asset name: ${name}" >&2; exit 1 ;;
esac

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-release-test.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

write_checksums() {
    "${python}" - "$1" <<'PY'
import hashlib
import sys
from pathlib import Path

archive = Path(sys.argv[1])
digest = hashlib.sha256(archive.read_bytes()).hexdigest()
(archive.parent / "SHA256SUMS.txt").write_text(f"{digest}  {archive.name}\n", encoding="utf-8")
PY
}

validate() {
    release_tool archive validate "$@"
}

identity_output="$(release_tool archive identity "${archive}" "${mode}")" || {
    echo "release archive identity is unreadable: ${archive}" >&2
    exit 1
}
expected_version="$(printf '%s\n' "${identity_output}" | sed -n '1p')"
expected_build_id="$(printf '%s\n' "${identity_output}" | sed -n '2p')"
expected_version="${ZERODECK_EXPECTED_VERSION:-${expected_version}}"
expected_build_id="${ZERODECK_EXPECTED_BUILD_ID:-${expected_build_id}}"
export ZERODECK_EXPECTED_VERSION="${expected_version}"
export ZERODECK_EXPECTED_BUILD_ID="${expected_build_id}"

# The exact bytes that would be published (or were published) must match their checksum manifest.
# New manual archives carry the user guide and documentation map; a historical archive that predates
# them remains valid and is reported as legacy instead of silently passing the current checks.
current_docs=0
if [[ "${mode}" == "manual" ]] && archive_has_current_docs "${archive}" "${tmp}/entries.txt"; then
    current_docs=1
    validate "${archive}" "${mode}" --current
else
    validate "${archive}" "${mode}"
fi

if [[ "${mode}" == "manual" && "${current_docs}" -eq 1 ]]; then
    extract="${tmp}/docs-extract"
    mkdir -p "${extract}"
    tar -xzf "${archive}" -C "${extract}"
    wrapper="$(find "${extract}" -mindepth 1 -maxdepth 1 -type d -print -quit)"
    release_tool docs-links check "${wrapper}" \
        --require README.md --require LICENSE --require install.sh --require uninstall.sh \
        --require ZeroDeck-Install.desktop \
        --require docs/README.md --require docs/RELEASE.md --require docs/PERFORMANCE.md \
        --require docs/guides/steamdeck.md --require docs/guides/quickstart.md \
        --require docs/guides/troubleshooting.md --require docs/guides/development.md \
        --require docs/architecture/compatibility-matrix.md \
        --require docs/architecture/threat-model.md \
        --require docs/architecture/wire-protocol.md \
        --require docs/architecture/adr/0022-qam-admin-authorization.md \
        --require docs/architecture/qam-probe.md --require docs/architecture/qam-qa.md \
        --require SECURITY.md --require deploy/update/RELEASE.md \
        --require deploy/update/uninstall.sh --require tools/blood/README.md \
        --require tools/blood/Dockerfile --require tools/blood/toolchain.env \
        --require frontend/src/protocol/README.md
fi

# A manual archive built before the hardware checklist was removed still validates: unknown docs
# are allowed, only the documented required set is enforced.
if [[ "${mode}" == "manual" ]]; then
    legacy_dir="${tmp}/legacy-docs"
    mkdir -p "${legacy_dir}"
    legacy_archive="${legacy_dir}/${name}"
    release_tool archive mutate "${archive}" "${legacy_archive}" legacy-docs manual
    write_checksums "${legacy_archive}"
    if ! validate "${legacy_archive}" manual >"${tmp}/legacy-docs.log" 2>&1; then
        echo "error: an older manual archive with legacy docs was rejected" >&2
        cat "${tmp}/legacy-docs.log" >&2
        exit 1
    fi
    echo "release archive valid with legacy docs: ${name}"
fi

if [[ "${validate_only}" -eq 1 ]]; then
    exit 0
fi

# ── Deliberately broken archives must fail closed ───────────────────────────────────────────────
negative_dir="${tmp}/negative"
mkdir -p "${negative_dir}"
case "${mode}" in
    managed) mutations=(missing-release missing-component mixed-wrapper build-id-mismatch link device duplicate parent) ;;
    manual) mutations=(missing-release missing-controller missing-component build-id-mismatch link device duplicate parent) ;;
esac

for mutation in "${mutations[@]}"; do
    destination="${negative_dir}/${mutation}/${name}"
    mkdir -p "$(dirname "${destination}")"
    release_tool archive mutate "${archive}" "${destination}" "${mutation}" "${mode}"
    write_checksums "${destination}"
    if validate "${destination}" "${mode}" >"${tmp}/${mutation}.log" 2>&1; then
        echo "error: ${mutation} archive unexpectedly passed validation" >&2
        exit 1
    fi
    printf 'release archive rejected (%s): %s\n' "${mutation}" "$(tail -n 1 "${tmp}/${mutation}.log")"
done

echo "release package test passed: ${name} (${mode}, version ${expected_version}, build ${expected_build_id})"
