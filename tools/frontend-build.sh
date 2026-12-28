#!/bin/sh
# Build @zerodeck/frontend in the mounted workspace (/app) inside the `frontend-build` image.
# The persistent pnpm store is mounted at /pnpm-store so repeated builds reuse downloaded packages.
set -eu
export PNPM_CONFIG_STORE_DIR="${PNPM_CONFIG_STORE_DIR:-/pnpm-store}"
pnpm install --frozen-lockfile --filter @zerodeck/frontend... \
    --config.confirmModulesPurge=false
exec pnpm --dir frontend build
