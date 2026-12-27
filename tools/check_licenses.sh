#!/usr/bin/env bash
# Compatibility entry point for the legacy check_licenses.sh spelling; same fail-closed policy as check-license.sh.
set -euo pipefail
script_dir="$(cd "$(dirname "$0")" && pwd)"
exec bash "${script_dir}/check-license.sh" "$@"
