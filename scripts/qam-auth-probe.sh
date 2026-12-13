#!/usr/bin/env bash
# Read-only development probe for the QAM administrative authorization path.
#
# It never asks for a password, never runs a privileged command and never writes outside stdout.
# Run it as the desktop user in Gaming Mode and record the single result word in qam-qa.md.
set -euo pipefail

if [[ "$(id -u)" -eq 0 ]]; then
    echo "run this probe as the desktop user, not root" >&2
    exit 2
fi

if ! command -v pkexec >/dev/null 2>&1; then
    echo "unavailable"
    exit 0
fi

if ! pkexec --version >/dev/null 2>&1; then
    echo "unavailable"
    exit 0
fi

if [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    echo "cli-only"
    exit 0
fi

# A session bus is necessary but not sufficient: the actual prompt must be observed with a
# controlled, harmless action before Phase 4B is enabled. This probe intentionally does not ask
# for or exercise that authorization.
echo "polkit"
