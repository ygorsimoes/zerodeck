#!/usr/bin/env bash
# Compatibility shim: legacy dev-run.sh entrypoint now forwards to scripts/dev.sh.
# Existing flags (--home, --root, --port, --build-only, --check, --docker, --native)
# remain accepted; see ./scripts/dev.sh --help for the unified interface.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/dev.sh" run "$@"
