#!/usr/bin/env bash
# Developer shortcut for a checkout. The canonical release installer template lives in
# deploy/update/install.sh; release packaging renders it into the published `install.sh` asset.
# This wrapper only forwards arguments, so `./scripts/install.sh --dry-run` works from the repo.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "${here}/../deploy/update/install.sh" "$@"
