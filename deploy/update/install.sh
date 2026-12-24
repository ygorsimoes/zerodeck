#!/usr/bin/env bash
# Minimal ZeroDeck install entry point.
#
# Downloads and verifies the pinned Blood `zerodeck-install` helper (apps/installer), then hands
# every install decision to it. Manifest verification, archive downloads, space checks, extraction
# and the host transaction live in the helper; it also handles elevation, authorization and
# confirmation. Removal is handled by `uninstall.sh` / `zerodeck uninstall`, not this helper.
set -euo pipefail

PROGRAM="install.sh"
TARGETS_URL="https://github.com/ygorsimoes/zerodeck/releases/download"
TAG="__ZERODECK_TAG__"
HELPER_SHA256="__ZERODECK_INSTALLER_SHA256__"
EMBEDDED_KEYS="__ZERODECK_TRUSTED_KEYS__"
TRUSTED_ROOT=""
args=()
ALLOW_HTTP=0
CHECK_ONLY=0
QUIET=0

usage() {
    cat <<EOF
Install ZeroDeck on this Steam Deck with one command.

usage: ${PROGRAM} [options]

  --channel stable|beta|testing   Signed channel (default: stable)
  --beta                          Alias for --channel beta
  --version vX.Y.Z                Install one exact signed release descriptor
  --pr N                          Install the official baseline, then switch to PR N
  --full                          Require the PR preview to be full scope (with --pr)
  --check, --dry-run              Verify the signed manifest and print the plan; change nothing
  --json                          Machine-readable check plan (with --check)
  --yes                           Skip the confirmation prompt
  --quiet                         Suppress plan and progress (with --yes)
  --verbose                       Print preflight and download details
  --no-color                      Use plain output
  --force-reinstall               Run the host transaction for the same version
  --trusted-root PATH             Use another pinned keys file (default: embedded keys)
  --metadata-url URL              Signed channel directory
  --targets-url URL               Release asset directory
  --allow-http                    Allow plain HTTP (local tests only)
  -h, --help                      Show this message

After installing, run \`zerodeck doctor\` to verify the service.
To remove ZeroDeck later, run uninstall.sh (or \`zerodeck uninstall\` once installed).
EOF
    exit 0
}

die() {
    printf '%s: error: %s\n' "${PROGRAM}" "$1" >&2
    if [[ $# -ge 2 && -n "$2" ]]; then
        printf '  next: %s\n' "$2" >&2
    fi
    exit 1
}

announce() {
    [[ "${QUIET}" -eq 1 ]] || printf '%s\n' "$*" >&2
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value" "run ${PROGRAM} --help to see options"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --channel|--version|--pr|--metadata-url) need_value "$@"; args+=("$1" "$2"); shift 2 ;;
        --targets-url) need_value "$@"; TARGETS_URL="$2"; args+=("$1" "$2"); shift 2 ;;
        --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
        --check|--dry-run) CHECK_ONLY=1; args+=("$1"); shift ;;
        --quiet) QUIET=1; args+=("$1"); shift ;;
        --yes|--beta|--full|--force-reinstall|--verbose|--no-color|--json) args+=("$1"); shift ;;
        --allow-http) ALLOW_HTTP=1; args+=("$1"); shift ;;
        --help|-h) usage ;;
        --uninstall)
            die "--uninstall is handled by uninstall.sh, not the installer helper" \
                "run uninstall.sh from the release, or \`zerodeck uninstall\` once installed" ;;
        *) die "unknown argument: $1" "run ${PROGRAM} --help to see supported options" ;;
    esac
done

[[ "${TAG}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || \
    die "installer tag is not embedded" "download install.sh from a GitHub release; this file is the source template"
[[ "${HELPER_SHA256}" =~ ^[0-9a-f]{64}$ ]] || \
    die "installer digest is not embedded" "download install.sh from a GitHub release; this file is the source template"
[[ "${EMBEDDED_KEYS}" =~ ^[0-9a-f]{64}([[:space:]]+[0-9a-f]{64})*$ ]] || \
    die "embedded signing keys are invalid" "download install.sh from a GitHub release; this file is the source template"
TARGETS_URL="${TARGETS_URL%/}"
if [[ "${ALLOW_HTTP}" -eq 0 ]]; then
    [[ "${TARGETS_URL}" == https://* ]] || \
        die "HTTPS is required unless --allow-http is passed for a local test" \
            "use an https:// --targets-url or omit the override"
fi

command -v curl >/dev/null 2>&1 || die "curl is required" "install curl and rerun"
work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-installer.XXXXXX")"
trap 'rm -rf "${work}"' EXIT

if [[ -n "${TRUSTED_ROOT}" ]]; then
    [[ -f "${TRUSTED_ROOT}" ]] || \
        die "trusted root not found: ${TRUSTED_ROOT}" "pass a valid --trusted-root path or omit the flag"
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
announce "Downloading the ZeroDeck installer ${TAG}..."
curl --proto "$protocols" --proto-redir "$protocols" --retry 2 --connect-timeout 10 --max-time 600 --fail --silent --show-error --location \
    "${TARGETS_URL}/${TAG}/zerodeck-install-linux-x86_64" -o "${helper}" || \
    die "cannot download the signed installer for ${TAG}" "check your network connection and rerun"

announce "Verifying the installer SHA-256..."
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "${helper}" | cut -d' ' -f1)"
else
    actual="$(shasum -a 256 "${helper}" | cut -d' ' -f1)"
fi
[[ "${actual}" == "${HELPER_SHA256}" ]] || \
    die "the downloaded installer does not match install.sh; nothing was run" \
        "download install.sh again from the same release and retry"
chmod 0755 "${helper}"

# `curl ... | bash` leaves stdin attached to the script pipe. If a terminal is available, give the
# helper the terminal for plan confirmation and sudo prompts while bash keeps reading the pipe.
if [[ "${CHECK_ONLY}" -eq 1 ]]; then
    announce "Checking the signed install plan..."
else
    announce "Installing ZeroDeck ${TAG}..."
fi
if [[ ! -t 0 ]] && { : </dev/tty; } 2>/dev/null && { : >/dev/tty; } 2>/dev/null; then
    "$helper" install --keys "$keys" "${args[@]}" </dev/tty
else
    "$helper" install --keys "$keys" "${args[@]}"
fi

if [[ "${CHECK_ONLY}" -eq 0 && "${QUIET}" -eq 0 ]]; then
    printf '\nZeroDeck installed. Run `zerodeck doctor` to verify the service.\n'
fi
