#!/usr/bin/env bash
# Developer shortcut for a checkout.
#
# The canonical release installer template lives in deploy/update/install.sh; release packaging
# renders its `__ZERODECK_*__` placeholders into the published `install.sh` asset. This wrapper
# forwards arguments so `./scripts/install.sh --help` works from the repo; a real install uses the
# published script from a GitHub release (see docs/guides/developer-quickstart.md).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "${here}/../deploy/update/install.sh" "$@"
