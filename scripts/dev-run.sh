#!/usr/bin/env bash
# Legacy compatibility shim: forwards to the canonical scripts/dev entrypoint.
# All arguments and subcommands are accepted identically; see ./scripts/dev --help.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/dev" "$@"
