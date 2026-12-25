#!/usr/bin/env bash
# Minimal ZeroDeck install entry point.
#
# Downloads and verifies the pinned Blood `zerodeck-install` helper (apps/installer), then hands
# every install decision to it. This build supports local verified archives through
# `zerodeck-install host`; network channel selection is rejected explicitly.
set -euo pipefail

PROGRAM="install.sh"
TARGETS_URL="https://github.com/ygorsimoes/zerodeck/releases/download"
TAG="__ZERODECK_TAG__"
HELPER_SHA256="__ZERODECK_INSTALLER_SHA256__"
EMBEDDED_KEYS="__ZERODECK_TRUSTED_KEYS__"
TRUSTED_ROOT=""
ALLOW_HTTP=0
CHECK_ONLY=0
QUIET=0
LOCAL_MODE=0
ONLINE_SELECTOR=0
CHANNEL="stable"
PACKAGE=""
PACKAGE_SHA256=""
GENERATION=""
GENERATION_SHA256=""
MANIFEST=""
SIGNATURE=""
EXPECTED_VERSION=""
EXPECTED_BUILD_ID=""
ROOT=""
CONTROLLER_ROOT=""
SYSTEMD_DIR=""
CONFIG_DIR=""
KEEP_LIST_DIR=""
DATA_DIR=""
READY_URL=""
SYSTEMCTL=""
START=0
CONVERT=0
FORCE_REINSTALL=0

usage() {
    cat <<EOF
Install ZeroDeck on this Steam Deck with local verified release archives.

usage: ${PROGRAM} [options] --package <manual.tar.gz> --sha256 <sha> --generation <managed.tar.gz> --generation-sha256 <sha>

  --package PATH                 Manual release archive (local, verified by SHA-256)
  --sha256 HEX                   Expected SHA-256 of the manual archive
  --generation PATH              Managed generation archive (local, verified by SHA-256)
  --generation-sha256 HEX        Expected SHA-256 of the managed archive
  --manifest PATH                Optional signed install manifest verified before installation
  --signature PATH               Detached signature for --manifest
  --expected-version VER         Expected release version from the signed descriptor
  --expected-build-id ID         Expected build identity from the signed descriptor
  --trusted-root PATH            Use another pinned keys file (default: embedded keys)
  --root PATH                    Update root (default: /home/.zerodeck)
  --controller-root PATH         Controller root (default: update root)
  --systemd-dir PATH             systemd unit directory
  --config-dir PATH              Configuration directory
  --keep-list-dir PATH           atomic-update keep-list directory
  --data-dir PATH                Plugin/data directory
  --ready-url URL                Loopback readiness endpoint
  --systemctl PATH               systemctl binary
  --start                        Start and verify the managed service
  --convert-existing-zerodeck    Convert an existing installation
  --check, --dry-run             Verify the signed manifest and archives; change nothing
  --no-color                     Use plain output
  --force-reinstall              Reinstall over the current installation
  --targets-url URL              Release asset directory used to download the helper
  --allow-http                   Allow plain HTTP (local tests only)
  -h, --help                     Show this message

Online channel mode (--channel/--version/--pr/--beta/--full) is not supported in this build and
is rejected explicitly. Use local archives from the release page or the packaged helper directly.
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
        --package) need_value "$@"; PACKAGE="$2"; LOCAL_MODE=1; shift 2 ;;
        --sha256) need_value "$@"; PACKAGE_SHA256="$2"; LOCAL_MODE=1; shift 2 ;;
        --generation) need_value "$@"; GENERATION="$2"; LOCAL_MODE=1; shift 2 ;;
        --generation-sha256) need_value "$@"; GENERATION_SHA256="$2"; LOCAL_MODE=1; shift 2 ;;
        --manifest) need_value "$@"; MANIFEST="$2"; LOCAL_MODE=1; shift 2 ;;
        --signature) need_value "$@"; SIGNATURE="$2"; LOCAL_MODE=1; shift 2 ;;
        --expected-version) need_value "$@"; EXPECTED_VERSION="$2"; LOCAL_MODE=1; shift 2 ;;
        --expected-build-id) need_value "$@"; EXPECTED_BUILD_ID="$2"; LOCAL_MODE=1; shift 2 ;;
        --root) need_value "$@"; ROOT="$2"; LOCAL_MODE=1; shift 2 ;;
        --controller-root) need_value "$@"; CONTROLLER_ROOT="$2"; LOCAL_MODE=1; shift 2 ;;
        --systemd-dir) need_value "$@"; SYSTEMD_DIR="$2"; LOCAL_MODE=1; shift 2 ;;
        --config-dir) need_value "$@"; CONFIG_DIR="$2"; LOCAL_MODE=1; shift 2 ;;
        --keep-list-dir) need_value "$@"; KEEP_LIST_DIR="$2"; LOCAL_MODE=1; shift 2 ;;
        --data-dir) need_value "$@"; DATA_DIR="$2"; LOCAL_MODE=1; shift 2 ;;
        --ready-url) need_value "$@"; READY_URL="$2"; LOCAL_MODE=1; shift 2 ;;
        --systemctl) need_value "$@"; SYSTEMCTL="$2"; LOCAL_MODE=1; shift 2 ;;
        --channel) need_value "$@"; CHANNEL="$2"; shift 2 ;;
        --version|--pr) need_value "$@"; ONLINE_SELECTOR=1; shift 2 ;;
        --targets-url) need_value "$@"; TARGETS_URL="$2"; shift 2 ;;
        --metadata-url) need_value "$@"; shift 2 ;;
        --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
        --start) START=1; LOCAL_MODE=1; shift ;;
        --convert-existing-zerodeck) CONVERT=1; LOCAL_MODE=1; shift ;;
        --force-reinstall) FORCE_REINSTALL=1; shift ;;
        --beta|--full) ONLINE_SELECTOR=1; shift ;;
        --check|--dry-run) CHECK_ONLY=1; shift ;;
        --quiet) QUIET=1; shift ;;
        --yes|--verbose|--no-color|--no-sudo) shift ;;
        --allow-http) ALLOW_HTTP=1; shift ;;
        --help|-h) usage ;;
        --uninstall)
            die "--uninstall is handled by uninstall.sh, not the installer helper" \
                "run uninstall.sh from the release, or \`zerodeck uninstall\` once installed" ;;
        *) die "unknown argument: $1" "run ${PROGRAM} --help to see supported options" ;;
    esac
done

if [[ "${LOCAL_MODE}" -eq 0 ]]; then
    die "online channel installation is not supported in this build" \
        "pass local signed archives with --package <manual.tar.gz> --sha256 <sha> --generation <managed.tar.gz> --generation-sha256 <sha> (or use \`zerodeck-install host\`)"
fi
if [[ "${ONLINE_SELECTOR}" -eq 1 ]]; then
    die "online selection flags (--channel/--version/--pr/--beta/--full) are not supported with local archives" \
        "remove the online selector flags and pass --package/--generation with their SHA-256 digests"
fi
[[ -n "${PACKAGE}" && -f "${PACKAGE}" ]] || die "manual archive not found: ${PACKAGE:-<missing>}" "pass --package <manual.tar.gz> from the verified release"
[[ -n "${GENERATION}" && -f "${GENERATION}" ]] || die "managed generation archive not found: ${GENERATION:-<missing>}" "pass --generation <managed.tar.gz> from the verified release"
if [[ -n "${MANIFEST}" && -z "${SIGNATURE}" ]] || [[ -z "${MANIFEST}" && -n "${SIGNATURE}" ]]; then
    die "--manifest and --signature must be provided together" "pass both files from the signed release metadata"
fi
if [[ -z "${PACKAGE_SHA256}" || -z "${GENERATION_SHA256}" ]]; then
    [[ -n "${MANIFEST}" ]] || die "explicit --sha256 and --generation-sha256 are required without --manifest" "read both digests from the release SHA256SUMS.txt or pass the signed manifest"
fi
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

if [[ -n "${MANIFEST}" ]]; then
    announce "Verifying the signed local install manifest..."
    if [[ -z "${PACKAGE_SHA256}" || -z "${GENERATION_SHA256}" ]]; then
        manifest_json="$("${helper}" verify --json --manifest "${MANIFEST}" --signature "${SIGNATURE}" --keys "${keys}" --channel "${CHANNEL}")"
        command -v python3 >/dev/null 2>&1 || die "python3 is required to extract digests from --manifest" "pass --sha256 and --generation-sha256 explicitly"
        PACKAGE_SHA256="$(printf '%s' "${manifest_json}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["manual"]["digest"])')" || \
            die "cannot read the manual digest from the signed manifest" "pass --sha256 explicitly"
        GENERATION_SHA256="$(printf '%s' "${manifest_json}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["managed"]["digest"])')" || \
            die "cannot read the managed digest from the signed manifest" "pass --generation-sha256 explicitly"
    else
        "${helper}" verify --manifest "${MANIFEST}" --signature "${SIGNATURE}" --keys "${keys}" --channel "${CHANNEL}"
    fi
fi

host_args=(host --package "${PACKAGE}" --sha256 "${PACKAGE_SHA256}" --generation "${GENERATION}" --generation-sha256 "${GENERATION_SHA256}")
[[ -n "${EXPECTED_VERSION}" ]] && host_args+=(--expected-version "${EXPECTED_VERSION}")
[[ -n "${EXPECTED_BUILD_ID}" ]] && host_args+=(--expected-build-id "${EXPECTED_BUILD_ID}")
[[ -n "${ROOT}" ]] && host_args+=(--root "${ROOT}")
[[ -n "${CONTROLLER_ROOT}" ]] && host_args+=(--controller-root "${CONTROLLER_ROOT}")
[[ -n "${SYSTEMD_DIR}" ]] && host_args+=(--systemd-dir "${SYSTEMD_DIR}")
[[ -n "${CONFIG_DIR}" ]] && host_args+=(--config-dir "${CONFIG_DIR}")
[[ -n "${KEEP_LIST_DIR}" ]] && host_args+=(--keep-list-dir "${KEEP_LIST_DIR}")
[[ -n "${DATA_DIR}" ]] && host_args+=(--data-dir "${DATA_DIR}")
[[ -n "${READY_URL}" ]] && host_args+=(--ready-url "${READY_URL}")
[[ -n "${SYSTEMCTL}" ]] && host_args+=(--systemctl "${SYSTEMCTL}")
if [[ "${FORCE_REINSTALL}" -eq 1 ]]; then CONVERT=1; fi
[[ "${CONVERT}" -eq 1 ]] && host_args+=(--convert-existing-zerodeck)
if [[ "${START}" -eq 1 && "${CHECK_ONLY}" -eq 0 ]]; then
    host_args+=(--start)
fi
if [[ "${CHECK_ONLY}" -eq 1 ]]; then
    host_args+=(--check)
    announce "Checking the signed local install plan..."
else
    host_args+=(--start)
    announce "Installing ZeroDeck from local verified archives..."
fi

# `curl ... | bash` leaves stdin attached to the script pipe. If a terminal is available, give the
# helper the terminal for confirmation while bash keeps reading the pipe.
if [[ ! -t 0 ]] && { : </dev/tty; } 2>/dev/null && { : >/dev/tty; } 2>/dev/null; then
    "${helper}" "${host_args[@]}" </dev/tty
else
    "${helper}" "${host_args[@]}"
fi

if [[ "${CHECK_ONLY}" -eq 0 && "${QUIET}" -eq 0 ]]; then
    printf '\nZeroDeck installed. Run `zerodeck doctor` to verify the service.\n'
fi
