#!/usr/bin/env bash
# Check of the declared version: VERSION is the single source.
#
# Checks the Blood workspace, Python and frontend:
# all package.blood files, `packages/contracts/version.blood` and the generated constant in
# `apps/recover` must derive from VERSION via `tools/gen-version.sh --check`.
#
# Usage: tools/check-version.sh [workspace-root]

set -euo pipefail
script_dir="$(cd "$(dirname "$0")" && pwd)"
ROOT="${1:-$(cd "$script_dir/.." && pwd)}"
cd "$ROOT"

if [ ! -f VERSION ]; then
  echo "check-version: VERSION is missing" >&2
  exit 1
fi
v="$(tr -d ' \r\n' < VERSION)"
if ! printf '%s' "$v" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$'; then
  echo "check-version: invalid VERSION: '$v'" >&2
  exit 1
fi

fail=0
say() { echo "check-version: $*" >&2; fail=1; }

# Blood: package.blood versions, generated contracts/version.blood and recover constant.
if ! bash "$script_dir/gen-version.sh" --check "$ROOT"; then
  say "Generated/declared Blood version diverges from VERSION ($v)"
fi

# Every app must consume a generated constant and never read VERSION or keep a literal/constant.
if grep -RInE 'VERSION_TEXT|DEFAULT_VERSION|INSTALLER_VERSION|read_text\("(\.\./\.\./)?VERSION"\)' \
    apps --include='*.blood' --exclude='*_tests.blood' >/dev/null 2>&1; then
  say "an app reads VERSION from the cwd or keeps its own constant/version"
fi
apps_checked=0
for app_dir in apps/*; do
  [ -d "$app_dir" ] || continue
  app="$(basename "$app_dir")"
  apps_checked=$((apps_checked + 1))
  if [ "$app" = "recover" ]; then
    if [ ! -f "$app_dir/version.blood" ] || ! grep -q 'DECLARED_VERSION' "$app_dir/version.blood"; then
      say "apps/recover/version.blood does not declare the generated DECLARED_VERSION constant"
    fi
    if ! grep -q 'DECLARED_VERSION' "$app_dir/cli.blood" 2>/dev/null; then
      say "apps/recover/cli.blood does not use the generated DECLARED_VERSION constant"
    fi
  elif ! grep -RIn 'contracts\.version\.DECLARED_VERSION' "$app_dir" \
      --include='*.blood' --exclude='*_tests.blood' >/dev/null 2>&1; then
    say "apps/$app does not consume contracts.version.DECLARED_VERSION"
  fi
done
if [ "$apps_checked" -eq 0 ]; then
  say "no app found in apps/"
fi

# Python host
if [ -f hosts/python/pyproject.toml ]; then
  py_v="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' hosts/python/pyproject.toml | head -1)"
  [ "$py_v" = "$v" ] || say "hosts/python/pyproject.toml says $py_v, VERSION says $v"
fi

# Frontend package.json
if [ -f frontend/package.json ]; then
  fe_v="$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' frontend/package.json | head -1)"
  [ "$fe_v" = "$v" ] || say "frontend/package.json says $fe_v, VERSION says $v"
fi

if [ "$fail" -ne 0 ]; then
  echo "check-version: version mismatch(es)" >&2
  exit 1
fi
echo "check-version: ok ($v)"
