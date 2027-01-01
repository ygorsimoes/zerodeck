#!/usr/bin/env bash
# Minimal ZeroDeck install entry point (POSIX sh compatible syntax).
#
# Downloads and verifies the pinned Blood `zerodeck-install` helper (apps/installer), then hands
# every install decision to it. Channel installs (`--channel`, `--version`, `--pr`, `--beta`,
# `--full`) verify signed metadata and download bounded, hashed archives; local verified archive
# installs pass `--package`/`--generation` and their SHA-256 digests directly.
set -eu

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
CONVERT=0
METADATA_URL=""
YES=0
NO_SUDO=0
JSON=0
VERBOSE=0
NO_COLOR=0
ONLINE_ARGS_Q=""

usage() {
    cat <<EOF
Install ZeroDeck on this Steam Deck from the signed release channel or local verified archives.

usage: ${PROGRAM} [options] [--channel stable|beta|testing | --version vX.Y.Z | --pr N [--full]]

Online channel mode (default without local archive flags):
  --channel stable|beta|testing   Signed channel to install (default: stable)
  --version vX.Y.Z                Install one exact signed release descriptor
  --pr N                          Install the official baseline, then switch to PR N
  --full                          Require the PR preview to be full scope
  --metadata-url URL              Signed channel directory
  --targets-url URL               Release asset directory (also used to download the helper)
  --trusted-root PATH             Use another pinned keys file (default: embedded keys)
  --allow-http                    Allow plain HTTP (local tests only)

Local verified archive mode:
  --package PATH                  Manual release archive (local, verified by SHA-256)
  --sha256 HEX                    Expected SHA-256 of the manual archive
  --generation PATH               Managed generation archive (local, verified by SHA-256)
  --generation-sha256 HEX         Expected SHA-256 of the managed archive
  --manifest PATH                 Optional signed install manifest verified before installation
  --signature PATH                Detached signature for --manifest
  --expected-version VER          Expected release version from the signed descriptor
  --expected-build-id ID          Expected build identity from the signed descriptor
  --force-reinstall               Reinstall over the current installation

Common options:
  --root PATH                     Update root (default: /home/.zerodeck)
  --controller-root PATH          Controller root (default: update root)
  --systemd-dir PATH              systemd unit directory
  --config-dir PATH               Configuration directory
  --keep-list-dir PATH            atomic-update keep-list directory
  --data-dir PATH                 Plugin/data directory
  --ready-url URL                 Loopback readiness endpoint
  --systemctl PATH                systemctl binary
  --check, --dry-run              Verify signed metadata and print the plan; change nothing
  --json                          Print a machine-readable check plan
  --yes                           Skip the confirmation prompt
  --quiet                         Suppress plan and progress with --yes
  --verbose                       Print download details
  --no-color                      Use plain output
  --no-sudo                       Do not request elevation
  -h, --help                      Show this message
EOF
    exit 0
}

die() {
    printf '%s: error: %s\n' "${PROGRAM}" "$1" >&2
    if [ $# -ge 2 ] && [ -n "$2" ]; then
        printf '  next: %s\n' "$2" >&2
    fi
    exit 1
}

announce() {
    [ "${QUIET}" -eq 1 ] || printf '%s\n' "$*" >&2
}

need_value() {
    if [ $# -lt 2 ] || [ -z "$2" ]; then
        die "$1 requires a value" "run ${PROGRAM} --help to see options"
    fi
}

quote_arg() {
    quoted="$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
    printf "'%s'" "${quoted}"
}

add_online_arg() {
    ONLINE_ARGS_Q="${ONLINE_ARGS_Q} $(quote_arg "$1")"
}

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --package) need_value "$@"; PACKAGE="$2"; LOCAL_MODE=1; shift 2 ;;
            --sha256) need_value "$@"; PACKAGE_SHA256="$2"; LOCAL_MODE=1; shift 2 ;;
            --generation) need_value "$@"; GENERATION="$2"; LOCAL_MODE=1; shift 2 ;;
            --generation-sha256) need_value "$@"; GENERATION_SHA256="$2"; LOCAL_MODE=1; shift 2 ;;
            --manifest) need_value "$@"; MANIFEST="$2"; LOCAL_MODE=1; shift 2 ;;
            --signature) need_value "$@"; SIGNATURE="$2"; LOCAL_MODE=1; shift 2 ;;
            --expected-version) need_value "$@"; EXPECTED_VERSION="$2"; LOCAL_MODE=1; shift 2 ;;
            --expected-build-id) need_value "$@"; EXPECTED_BUILD_ID="$2"; LOCAL_MODE=1; shift 2 ;;
            --root) need_value "$@"; ROOT="$2"; add_online_arg --root; add_online_arg "$2"; shift 2 ;;
            --controller-root) need_value "$@"; CONTROLLER_ROOT="$2"; add_online_arg --controller-root; add_online_arg "$2"; shift 2 ;;
            --systemd-dir) need_value "$@"; SYSTEMD_DIR="$2"; add_online_arg --systemd-dir; add_online_arg "$2"; shift 2 ;;
            --config-dir) need_value "$@"; CONFIG_DIR="$2"; add_online_arg --config-dir; add_online_arg "$2"; shift 2 ;;
            --keep-list-dir) need_value "$@"; KEEP_LIST_DIR="$2"; add_online_arg --keep-list-dir; add_online_arg "$2"; shift 2 ;;
            --data-dir) need_value "$@"; DATA_DIR="$2"; add_online_arg --data-dir; add_online_arg "$2"; shift 2 ;;
            --ready-url) need_value "$@"; READY_URL="$2"; add_online_arg --ready-url; add_online_arg "$2"; shift 2 ;;
            --systemctl) need_value "$@"; SYSTEMCTL="$2"; add_online_arg --systemctl; add_online_arg "$2"; shift 2 ;;
            --channel) need_value "$@"; CHANNEL="$2"; add_online_arg --channel; add_online_arg "$2"; shift 2 ;;
            --version|--pr) need_value "$@"; ONLINE_SELECTOR=1; add_online_arg "$1"; add_online_arg "$2"; shift 2 ;;
            --beta|--full) ONLINE_SELECTOR=1; add_online_arg "$1"; shift ;;
            --metadata-url) need_value "$@"; METADATA_URL="$2"; add_online_arg --metadata-url; add_online_arg "$2"; shift 2 ;;
            --targets-url) need_value "$@"; TARGETS_URL="$2"; add_online_arg --targets-url; add_online_arg "$2"; shift 2 ;;
            --check|--dry-run) CHECK_ONLY=1; add_online_arg "$1"; shift ;;
            --quiet) QUIET=1; add_online_arg --quiet; shift ;;
            --verbose) VERBOSE=1; add_online_arg --verbose; shift ;;
            --no-color) NO_COLOR=1; add_online_arg --no-color; shift ;;
            --json) JSON=1; add_online_arg --json; shift ;;
            --yes) YES=1; add_online_arg --yes; shift ;;
            --no-sudo) NO_SUDO=1; add_online_arg --no-sudo; shift ;;
            --force-reinstall) CONVERT=1; add_online_arg --force-reinstall; shift ;;
            --allow-http) ALLOW_HTTP=1; add_online_arg --allow-http; shift ;;
            --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
            --help|-h) usage ;;
            --uninstall)
                die "--uninstall is handled by uninstall.sh, not the installer helper" \
                    "run uninstall.sh from the release, or \`zerodeck uninstall\` once installed" ;;
            *) die "unknown argument: $1" "run ${PROGRAM} --help to see supported options" ;;
        esac
    done
}
parse_args "$@"

if [ "${LOCAL_MODE}" -eq 1 ] && [ "${ONLINE_SELECTOR}" -eq 1 ]; then
    die "online selection flags (--version/--pr/--beta/--full) are not supported with local archives" \
        "remove the online selector flags and pass --package/--generation with their SHA-256 digests"
fi
if [ "${LOCAL_MODE}" -eq 1 ]; then
    if [ -z "${PACKAGE}" ] || [ ! -f "${PACKAGE}" ]; then
        die "manual archive not found: ${PACKAGE:-<missing>}" "pass --package <manual.tar.gz> from the verified release"
    fi
    if [ -z "${GENERATION}" ] || [ ! -f "${GENERATION}" ]; then
        die "managed generation archive not found: ${GENERATION:-<missing>}" "pass --generation <managed.tar.gz> from the verified release"
    fi
    if { [ -n "${MANIFEST}" ] && [ -z "${SIGNATURE}" ]; } || { [ -z "${MANIFEST}" ] && [ -n "${SIGNATURE}" ]; }; then
        die "--manifest and --signature must be provided together" "pass both files from the signed release metadata"
    fi
    if [ -z "${PACKAGE_SHA256}" ] || [ -z "${GENERATION_SHA256}" ]; then
        [ -n "${MANIFEST}" ] || die "explicit --sha256 and --generation-sha256 are required without --manifest" "read both digests from the release SHA256SUMS.txt or pass the signed manifest"
    fi
fi
printf '%s' "${TAG}" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$' || \
    die "installer tag is not embedded" "download install.sh from a GitHub release; this file is the source template"
printf '%s' "${HELPER_SHA256}" | grep -Eq '^[0-9a-f]{64}$' || \
    die "installer digest is not embedded" "download install.sh from a GitHub release; this file is the source template"
printf '%s' "${EMBEDDED_KEYS}" | grep -Eq '^[0-9a-f]{64}([[:space:]]+[0-9a-f]{64})*$' || \
    die "embedded signing keys are invalid" "download install.sh from a GitHub release; this file is the source template"
TARGETS_URL="${TARGETS_URL%/}"
if [ "${ALLOW_HTTP}" -eq 0 ]; then
    case "${TARGETS_URL}" in
        https://*) ;;
        *) die "HTTPS is required unless --allow-http is passed for a local test" \
            "use an https:// --targets-url or omit the override" ;;
    esac
fi

command -v curl >/dev/null 2>&1 || die "curl is required" "install curl and rerun"
work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-installer.XXXXXX")"
trap 'rm -rf "${work}"' EXIT

if [ -n "${TRUSTED_ROOT}" ]; then
    [ -f "${TRUSTED_ROOT}" ] || \
        die "trusted root not found: ${TRUSTED_ROOT}" "pass a valid --trusted-root path or omit the flag"
    keys="${TRUSTED_ROOT}"
else
    keys="${work}/trusted-root.json"
    # The embedded keys are space-separated hex; write the exact pinned document the controller uses.
    printf '{\n  "keys": [' >"${keys}"
    first=1
    for key in ${EMBEDDED_KEYS}; do
        if [ "${first}" -eq 0 ]; then printf ', ' >>"${keys}"; fi
        printf '"%s"' "${key}" >>"${keys}"
        first=0
    done
    printf ']\n}\n' >>"${keys}"
fi

helper="${work}/zerodeck-install"
protocols="=https"
[ "${ALLOW_HTTP}" -eq 1 ] && protocols="=http,https"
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
[ "${actual}" = "${HELPER_SHA256}" ] || \
    die "the downloaded installer does not match install.sh; nothing was run" \
        "download install.sh again from the same release and retry"
chmod 0755 "${helper}"

run_installer() {
    helper_rc=0
    # `curl ... | bash` leaves stdin attached to the script pipe. If a terminal is available,
    # give the helper the terminal for confirmation while bash keeps reading the pipe.
    if [ ! -t 0 ] && ( : </dev/tty ) 2>/dev/null && ( : >/dev/tty ) 2>/dev/null; then
        "${helper}" "$@" </dev/tty || helper_rc=$?
    else
        "${helper}" "$@" || helper_rc=$?
    fi
    if [ "${helper_rc}" -ne 0 ]; then
        return "${helper_rc}"
    fi
    if [ "${CHECK_ONLY}" -eq 0 ] && [ "${QUIET}" -eq 0 ] && [ "${JSON}" -eq 0 ]; then
        # shellcheck disable=SC2016 # Backticks are literal in the user-facing message.
        printf '\nZeroDeck installed. Run `zerodeck doctor` to verify the service.\n' >&2
    fi
    return 0
}

if [ "${LOCAL_MODE}" -eq 0 ]; then
    if [ -z "${TRUSTED_ROOT}" ]; then
        run_installer install --keys "${keys}" "$@"
    else
        eval "set -- install --keys $(quote_arg "${keys}")${ONLINE_ARGS_Q}"
        run_installer "$@"
    fi
    exit 0
fi

# Local verified archive installs go through `zerodeck-install install` so the verified signed
# manifest is bound to the explicit digests, confirmation and elevation are handled by the helper,
# and no loose hash is forwarded around the manifest check.
announce "Verifying the signed local install manifest..."
if [ "${CHECK_ONLY}" -eq 1 ]; then
    announce "Checking the signed local install plan..."
else
    announce "Installing ZeroDeck from local verified archives..."
fi
if [ -z "${TRUSTED_ROOT}" ]; then
    # Forward the caller's original arguments unchanged; the helper owns product validation.
    run_installer install --keys "${keys}" "$@"
else
    # --trusted-root is bootstrap-only; replace it with the helper's required --keys argument.
    add_local_arg() {
        LOCAL_ARGS_Q="${LOCAL_ARGS_Q} $(quote_arg "$1")"
    }
    LOCAL_ARGS_Q=""
    add_local_arg install
    add_local_arg --keys
    add_local_arg "${keys}"
    add_local_arg --channel
    add_local_arg "${CHANNEL}"
    [ -n "${METADATA_URL}" ] && add_local_arg --metadata-url && add_local_arg "${METADATA_URL}"
    add_local_arg --targets-url
    add_local_arg "${TARGETS_URL}"
    add_local_arg --package
    add_local_arg "${PACKAGE}"
    [ -n "${PACKAGE_SHA256}" ] && add_local_arg --sha256 && add_local_arg "${PACKAGE_SHA256}"
    add_local_arg --generation
    add_local_arg "${GENERATION}"
    [ -n "${GENERATION_SHA256}" ] && add_local_arg --generation-sha256 && add_local_arg "${GENERATION_SHA256}"
    [ -n "${MANIFEST}" ] && add_local_arg --manifest && add_local_arg "${MANIFEST}"
    [ -n "${SIGNATURE}" ] && add_local_arg --signature && add_local_arg "${SIGNATURE}"
    [ -n "${EXPECTED_VERSION}" ] && add_local_arg --expected-version && add_local_arg "${EXPECTED_VERSION}"
    [ -n "${EXPECTED_BUILD_ID}" ] && add_local_arg --expected-build-id && add_local_arg "${EXPECTED_BUILD_ID}"
    [ -n "${ROOT}" ] && add_local_arg --root && add_local_arg "${ROOT}"
    [ -n "${CONTROLLER_ROOT}" ] && add_local_arg --controller-root && add_local_arg "${CONTROLLER_ROOT}"
    [ -n "${SYSTEMD_DIR}" ] && add_local_arg --systemd-dir && add_local_arg "${SYSTEMD_DIR}"
    [ -n "${CONFIG_DIR}" ] && add_local_arg --config-dir && add_local_arg "${CONFIG_DIR}"
    [ -n "${KEEP_LIST_DIR}" ] && add_local_arg --keep-list-dir && add_local_arg "${KEEP_LIST_DIR}"
    [ -n "${DATA_DIR}" ] && add_local_arg --data-dir && add_local_arg "${DATA_DIR}"
    [ -n "${READY_URL}" ] && add_local_arg --ready-url && add_local_arg "${READY_URL}"
    [ -n "${SYSTEMCTL}" ] && add_local_arg --systemctl && add_local_arg "${SYSTEMCTL}"
    [ "${QUIET}" -eq 1 ] && add_local_arg --quiet
    [ "${VERBOSE}" -eq 1 ] && add_local_arg --verbose
    [ "${NO_COLOR}" -eq 1 ] && add_local_arg --no-color
    [ "${JSON}" -eq 1 ] && add_local_arg --json
    [ "${YES}" -eq 1 ] && add_local_arg --yes
    [ "${NO_SUDO}" -eq 1 ] && add_local_arg --no-sudo
    [ "${ALLOW_HTTP}" -eq 1 ] && add_local_arg --allow-http
    [ "${CONVERT}" -eq 1 ] && add_local_arg --force-reinstall
    if [ "${CHECK_ONLY}" -eq 1 ]; then
        add_local_arg --check
    fi
    eval "set -- ${LOCAL_ARGS_Q}"
    run_installer "$@"
fi
