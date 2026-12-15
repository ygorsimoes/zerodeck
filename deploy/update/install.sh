#!/usr/bin/env bash
# Minimal ZeroDeck install entry point.
#
# This script only downloads and verifies the pinned Rust installer, then hands every decision to
# it. Manifest verification, archive downloads, space checks, extraction and the host transaction
# live in `zerodeck-install`; the Rust helper handles authorization and confirmation.
set -euo pipefail

PROGRAM="install.sh"
TARGETS_URL="https://github.com/ygorsimoes/zerodeck/releases/download"
TAG="__ZERODECK_TAG__"
HELPER_SHA256="__ZERODECK_INSTALLER_SHA256__"
EMBEDDED_KEYS="__ZERODECK_TRUSTED_KEYS__"
TRUSTED_ROOT=""
args=()
ALLOW_HTTP=0
usage() {
    cat >&2 <<EOF
usage: ${PROGRAM} [options]

  --channel stable|beta|testing   Signed channel (default: stable)
  --beta                          Alias for --channel beta
  --version vX.Y.Z                Install one exact signed release descriptor
  --pr N                          Install the official baseline, then switch to PR N
  --full                          Require the PR preview to be full scope
  --check                         Verify the signed manifest and print the plan
  --quiet                         Suppress plan and progress with --yes
  --verbose                       Print preflight and download details
  --no-color                      Use plain output
  --json                          Print a machine-readable check plan
  --yes                           Skip the confirmation prompt
  --force-reinstall               Run the host transaction for the same version
  --trusted-root PATH             Use another pinned keys file (default: embedded keys)
  --metadata-url URL              Signed channel directory
  --targets-url URL               Release asset directory
  --allow-http                    Allow plain HTTP (local tests only)
  --help                          Show this message
EOF
    exit 0
}

die() {
    echo "${PROGRAM}: error: $*" >&2
    exit 1
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --channel|--version|--pr|--metadata-url) need_value "$@"; args+=("$1" "$2"); shift 2 ;;
        --targets-url) need_value "$@"; TARGETS_URL="$2"; args+=("$1" "$2"); shift 2 ;;
        --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
        --check|--dry-run|--yes|--beta|--full|--force-reinstall|--quiet|--verbose|--no-color|--json) args+=("$1"); shift ;;
        --allow-http) ALLOW_HTTP=1; args+=("$1"); shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ "${TAG}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || die "installer tag is not embedded"
[[ "${HELPER_SHA256}" =~ ^[0-9a-f]{64}$ ]] || die "installer digest is not embedded"
[[ "${EMBEDDED_KEYS}" =~ ^[0-9a-f]{64}([[:space:]]+[0-9a-f]{64})*$ ]] || die "embedded keys are invalid"
TARGETS_URL="${TARGETS_URL%/}"
if [[ "${ALLOW_HTTP}" -eq 0 ]]; then
    [[ "${TARGETS_URL}" == https://* ]] || \
        die "HTTPS is required unless --allow-http is passed for a local test"
fi

command -v curl >/dev/null 2>&1 || die "curl is required"
work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-installer.XXXXXX")"
trap 'rm -rf "${work}"' EXIT

if [[ -n "${TRUSTED_ROOT}" ]]; then
    [[ -f "${TRUSTED_ROOT}" ]] || die "trusted root not found: ${TRUSTED_ROOT}"
    keys="${TRUSTED_ROOT}"
else
    keys="${work}/trusted-root.json"
    # The embedded keys are space-separated hex; write the exact pinned document the controller uses.
    printf '{\n  "keys": [' >"${keys}"
    first=1
    for key in ${EMBEDDED_KEYS}; do
        if [[ "${first}" -eq 0 ]]; then printf ', ' >>"${keys}"; fi
        printf '"%s"' "${key}" >>"${keys}"
        first=0
    done
    printf ']\n}\n' >>"${keys}"
fi

helper="${work}/zerodeck-install"
protocols="=https"
[[ "${ALLOW_HTTP}" -eq 1 ]] && protocols="=http,https"
curl --proto "$protocols" --proto-redir "$protocols" --retry 2 --connect-timeout 10 --max-time 600 --fail --silent --show-error --location \
    "${TARGETS_URL}/${TAG}/zerodeck-install-linux-x86_64" -o "${helper}" || \
    die "cannot download the pinned installer"
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "${helper}" | cut -d' ' -f1)"
else
    actual="$(shasum -a 256 "${helper}" | cut -d' ' -f1)"
fi
[[ "${actual}" == "${HELPER_SHA256}" ]] || die "the installer digest does not match install.sh"
chmod 0755 "${helper}"

# `curl ... | bash` leaves stdin attached to the script pipe. If a terminal is available, give the
# Rust helper the terminal for plan confirmation and sudo prompts while bash keeps reading the pipe.
if [[ ! -t 0 ]] && { : </dev/tty; } 2>/dev/null && { : >/dev/tty; } 2>/dev/null; then
    "$helper" install --keys "$keys" "${args[@]}" </dev/tty
else
    "$helper" install --keys "$keys" "${args[@]}"
fi
