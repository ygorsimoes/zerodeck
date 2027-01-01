#!/usr/bin/env bash
# Resolve the pinned Pagefind binary and run it with all arguments.
#
# Order of preference:
#   1. `pagefind` on PATH (installed by the Dockerfile `toolchain` stage), verified to report the
#      pinned PAGEFIND_VERSION.
#   2. A cached copy in `.blood/tools/pagefind/<version>/pagefind`; when missing, download the
#      pinned release tarball, verify its SHA-256 against tools/website-assets/pagefind.env, and
#      install it into the cache (fail closed on digest or version mismatch).
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/../.." && pwd)"
env_file="${repo_root}/tools/website-assets/pagefind.env"

read_pin() {
    sed -n "s/^$1=//p" "${env_file}" | head -n 1
}

version="$(read_pin PAGEFIND_VERSION)"
sha_amd64="$(read_pin PAGEFIND_SHA256_AMD64)"
sha_arm64="$(read_pin PAGEFIND_SHA256_ARM64)"
if [[ -z "${version}" || -z "${sha_amd64}" || -z "${sha_arm64}" ]]; then
    echo "error: ${env_file} must declare PAGEFIND_VERSION, PAGEFIND_SHA256_AMD64 and PAGEFIND_SHA256_ARM64" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64 | amd64)
        triple="x86_64-unknown-linux-musl"
        sha="${sha_amd64}"
        ;;
    aarch64 | arm64)
        triple="aarch64-unknown-linux-musl"
        sha="${sha_arm64}"
        ;;
    *)
        echo "error: unsupported architecture for Pagefind ${version}: $(uname -m)" >&2
        exit 1
        ;;
esac

if [[ ! "${sha}" =~ ^[0-9a-f]{64}$ ]]; then
    echo "error: invalid Pagefind SHA-256 digest for ${triple}: ${sha}" >&2
    exit 1
fi

reports_version() {
    [[ -x "$1" ]] && [[ "$("$1" --version 2>/dev/null || true)" == "pagefind ${version}" ]]
}

if command -v pagefind >/dev/null 2>&1; then
    installed="$(command -v pagefind)"
    if ! reports_version "${installed}"; then
        echo "error: pagefind on PATH is not the pinned ${version} release" >&2
        exit 1
    fi
    exec "${installed}" "$@"
fi

cache_dir="${ZERODECK_PAGEFIND_CACHE:-${repo_root}/.blood/tools/pagefind/${version}}"
cached="${cache_dir}/pagefind"
if ! reports_version "${cached}"; then
    mkdir -p "${cache_dir}"
    tmp="$(mktemp -d "${cache_dir}/download.XXXXXX")"
    trap 'rm -rf "${tmp}"' EXIT
    url="https://github.com/Pagefind/pagefind/releases/download/v${version}/pagefind-v${version}-${triple}.tar.gz"
    curl -fsSL -o "${tmp}/pagefind.tar.gz" "${url}"
    echo "${sha}  ${tmp}/pagefind.tar.gz" | sha256sum -c -
    tar -xzf "${tmp}/pagefind.tar.gz" -C "${tmp}" pagefind
    install -m 0755 "${tmp}/pagefind" "${cached}"
fi

if ! reports_version "${cached}"; then
    echo "error: cached pagefind at ${cached} is not the pinned ${version} release" >&2
    exit 1
fi

exec "${cached}" "$@"
