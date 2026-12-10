#!/usr/bin/env bash
# Minimal ZeroDeck install entry point.
#
# This script only downloads and verifies the pinned Rust installer, then hands every decision to
# it. Manifest verification, archive downloads, space checks, extraction and the host transaction
# live in `zerodeck-install`; sudo is requested by that binary only for the host transaction.
set -euo pipefail

PROGRAM="install.sh"
CHANNEL="stable"
METADATA_URL="https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels"
TARGETS_URL="https://github.com/ygorsimoes/zerodeck/releases/download"
TAG="__ZERODECK_TAG__"
HELPER_SHA256="__ZERODECK_INSTALLER_SHA256__"
EMBEDDED_KEYS="__ZERODECK_TRUSTED_KEYS__"
TRUSTED_ROOT=""
CHECK_ONLY=0
ASSUME_YES=0
FORCE_REINSTALL=0
ALLOW_HTTP=0
VERSION=""
PREVIEW_PR=""
FULL_PREVIEW=0

usage() {
    cat >&2 <<EOF
usage: ${PROGRAM} [options]

  --channel stable|beta|testing   Signed channel (default: stable)
  --beta                          Alias for --channel beta
  --version vX.Y.Z                Install one exact signed release descriptor
  --pr N                          Install the official baseline, then switch to PR N
  --full                          Require the PR preview to be full scope
  --check                         Verify the signed manifest and print the plan
  --yes                           Skip the confirmation prompt
  --force-reinstall               Run the host transaction for the same version
  --trusted-root PATH             Use another pinned keys file (default: embedded keys)
  --metadata-url URL              Signed channel directory
  --targets-url URL               Release asset directory
  --allow-http                    Allow plain HTTP (local tests only)
  --help                          Show this message
EOF
    exit 2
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
        --channel) need_value "$@"; CHANNEL="$2"; shift 2 ;;
        --beta) CHANNEL="beta"; shift ;;
        --version) need_value "$@"; VERSION="$2"; shift 2 ;;
        --pr) need_value "$@"; PREVIEW_PR="$2"; shift 2 ;;
        --full) FULL_PREVIEW=1; shift ;;
        --metadata-url) need_value "$@"; METADATA_URL="$2"; shift 2 ;;
        --targets-url) need_value "$@"; TARGETS_URL="$2"; shift 2 ;;
        --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
        --check|--dry-run) CHECK_ONLY=1; shift ;;
        --yes) ASSUME_YES=1; shift ;;
        --force-reinstall) FORCE_REINSTALL=1; shift ;;
        --allow-http) ALLOW_HTTP=1; shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ "${CHANNEL}" == "stable" || "${CHANNEL}" == "beta" || "${CHANNEL}" == "testing" ]] || \
    die "--channel must be stable, beta or testing"
[[ -z "${VERSION}" || "${VERSION}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || \
    die "--version must be v<SemVer>"
[[ -z "${PREVIEW_PR}" || "${PREVIEW_PR}" =~ ^[1-9][0-9]*$ ]] || \
    die "--pr must be a positive pull request number"
[[ "${FULL_PREVIEW}" -eq 0 || -n "${PREVIEW_PR}" ]] || die "--full requires --pr"
[[ -z "${VERSION}" || -z "${PREVIEW_PR}" ]] || die "choose --version or --pr, not both"
[[ "${TAG}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || die "installer tag is not embedded"
[[ "${HELPER_SHA256}" =~ ^[0-9a-f]{64}$ ]] || die "installer digest is not embedded"
[[ "${EMBEDDED_KEYS}" =~ ^[0-9a-f]{64}([[:space:]]+[0-9a-f]{64})*$ ]] || die "embedded keys are invalid"
METADATA_URL="${METADATA_URL%/}"
TARGETS_URL="${TARGETS_URL%/}"
if [[ "${ALLOW_HTTP}" -eq 0 ]]; then
    [[ "${METADATA_URL}" == https://* && "${TARGETS_URL}" == https://* ]] || \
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
    printf '{"keys": [' >"${keys}"
    first=1
    for key in ${EMBEDDED_KEYS}; do
        if [[ "${first}" -eq 0 ]]; then printf ', ' >>"${keys}"; fi
        printf '"%s"' "${key}" >>"${keys}"
        first=0
    done
    printf ']}\n' >>"${keys}"
fi

helper="${work}/zerodeck-install"
curl --fail --silent --show-error --location \
    "${TARGETS_URL}/${TAG}/zerodeck-install-linux-x86_64" -o "${helper}" || \
    die "cannot download the pinned installer"
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "${helper}" | cut -d' ' -f1)"
else
    actual="$(shasum -a 256 "${helper}" | cut -d' ' -f1)"
fi
[[ "${actual}" == "${HELPER_SHA256}" ]] || die "the installer digest does not match install.sh"
chmod 0755 "${helper}"

args=(install --channel "${CHANNEL}" --metadata-url "${METADATA_URL}" \
    --targets-url "${TARGETS_URL}" --keys "${keys}")
[[ "${CHECK_ONLY}" -eq 1 ]] && args+=(--check)
[[ "${ASSUME_YES}" -eq 1 ]] && args+=(--yes)
[[ "${FORCE_REINSTALL}" -eq 1 ]] && args+=(--force-reinstall)
[[ "${ALLOW_HTTP}" -eq 1 ]] && args+=(--allow-http)
[[ -z "${VERSION}" ]] || args+=(--version "${VERSION}")
[[ -z "${PREVIEW_PR}" ]] || args+=(--pr "${PREVIEW_PR}")
[[ "${FULL_PREVIEW}" -eq 0 ]] || args+=(--full)

# Show the verified plan before asking for the desktop password. The Rust installer performs the
# authoritative plan; this entry point only adds the human confirmation and then passes --yes.
if [[ "${CHECK_ONLY}" -eq 0 && "${ASSUME_YES}" -eq 0 ]]; then
    if [[ -t 0 && -t 1 ]]; then
        "${helper}" "${args[@]}" --check || die "the installer rejected the verified plan"
        read -r -p "${PROGRAM}: install this verified plan now? [y/N] " answer || die "cancelled"
        [[ "${answer}" =~ ^[Yy]$ ]] || die "cancelled"
        args+=(--yes)
    else
        die "rerun with --yes in a noninteractive environment"
    fi
fi

if [[ -e /home/.zerodeck/state/trust.json && "$(id -u)" -ne 0 ]]; then
    # The sequence floor is root-owned 0600 state. Reading it before sudo would silently disable
    # replay protection, so an existing installation runs the verifier with authorization.
    exec sudo -- "${helper}" "${args[@]}"
fi
exec "${helper}" "${args[@]}"
