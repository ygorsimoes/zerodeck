#!/usr/bin/env bash
# Minimal ZeroDeck removal entry point.
#
# Delegates to the installed public command so uninstall keeps the existing confirmation,
# journal, user-integration cleanup and personal-data preservation semantics.
set -euo pipefail

PROGRAM="uninstall.sh"
ASSUME_YES=0
CLI="${ZERODECK_CLI:-}"

usage() {
    cat >&2 <<EOF
usage: ${PROGRAM} [--yes]

  --yes               Skip the interactive uninstall confirmation
  --help              Show this message
  ZERODECK_CLI=PATH   Use this installed zerodeck binary when it is not in the default paths
EOF
    exit 0
}

die() {
    echo "${PROGRAM}: error: $*" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --yes|-y) ASSUME_YES=1; shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

if [[ -z "${CLI}" ]]; then
    for candidate in \
        "/home/.zerodeck/bin/zerodeck" \
        "${HOME:-}/.local/bin/zerodeck"; do
        if [[ -n "${candidate}" && -x "${candidate}" ]]; then
            CLI="${candidate}"
            break
        fi
    done
fi
if [[ -z "${CLI}" ]] && command -v zerodeck >/dev/null 2>&1; then
    CLI="$(command -v zerodeck)"
fi
if [[ -z "${CLI}" || ! -x "${CLI}" ]]; then
    die "ZeroDeck is not installed or its CLI was not found; set ZERODECK_CLI to the installed zerodeck binary"
fi

stdin_source=""
if [[ "${ASSUME_YES}" -eq 0 && ! -t 0 ]]; then
    if { : </dev/tty; } 2>/dev/null && { : >/dev/tty; } 2>/dev/null; then
        stdin_source="/dev/tty"
    else
        die "uninstall requires a terminal for confirmation; rerun in a terminal or pass --yes"
    fi
fi

args=(uninstall)
if [[ "${ASSUME_YES}" -eq 1 ]]; then
    args=(--yes uninstall)
fi
if [[ "$(id -u)" -eq 0 ]]; then
    if [[ -n "${stdin_source}" ]]; then
        exec "${CLI}" "${args[@]}" <"${stdin_source}"
    fi
    exec "${CLI}" "${args[@]}"
fi
if [[ -n "${stdin_source}" ]]; then
    exec sudo -- "${CLI}" "${args[@]}" <"${stdin_source}"
fi
exec sudo -- "${CLI}" "${args[@]}"
