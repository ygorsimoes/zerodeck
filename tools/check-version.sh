#!/usr/bin/env bash
# Conferencia da versao declarada: VERSION e a fonte unica.
#
# Confere o workspace Blood, Python e frontend:
# todos os package.blood, `packages/contracts/version.blood` e a constante gerada do
# `apps/recover` devem derivar de VERSION via `tools/gen-version.sh --check`.
#
# Uso: tools/check-version.sh [workspace-root]

set -euo pipefail
script_dir="$(cd "$(dirname "$0")" && pwd)"
ROOT="${1:-$(cd "$script_dir/.." && pwd)}"
cd "$ROOT"

if [ ! -f VERSION ]; then
  echo "check-version: VERSION ausente" >&2
  exit 1
fi
v="$(tr -d ' \r\n' < VERSION)"
if ! printf '%s' "$v" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$'; then
  echo "check-version: VERSION invalida: '$v'" >&2
  exit 1
fi

fail=0
say() { echo "check-version: $*" >&2; fail=1; }

# Blood: package.blood versions, generated contracts/version.blood and recover constant.
if ! bash "$script_dir/gen-version.sh" --check "$ROOT"; then
  say "Blood gerado/declarado diverge de VERSION ($v)"
fi

# Every app must consume a generated constant and never read VERSION or keep a literal/constant.
if grep -RInE 'VERSION_TEXT|DEFAULT_VERSION|INSTALLER_VERSION|read_text\("(\.\./\.\./)?VERSION"\)' \
    apps --include='*.blood' --exclude='*_tests.blood' >/dev/null 2>&1; then
  say "um app le VERSION do cwd ou mantem constante/versao propria"
fi
apps_checked=0
for app_dir in apps/*; do
  [ -d "$app_dir" ] || continue
  app="$(basename "$app_dir")"
  apps_checked=$((apps_checked + 1))
  if [ "$app" = "recover" ]; then
    if [ ! -f "$app_dir/version.blood" ] || ! grep -q 'DECLARED_VERSION' "$app_dir/version.blood"; then
      say "apps/recover/version.blood nao declara a constante gerada DECLARED_VERSION"
    fi
    if ! grep -q 'DECLARED_VERSION' "$app_dir/cli.blood" 2>/dev/null; then
      say "apps/recover/cli.blood nao usa a constante gerada DECLARED_VERSION"
    fi
  elif ! grep -RIn 'contracts\.version\.DECLARED_VERSION' "$app_dir" \
      --include='*.blood' --exclude='*_tests.blood' >/dev/null 2>&1; then
    say "apps/$app nao consome contracts.version.DECLARED_VERSION"
  fi
done
if [ "$apps_checked" -eq 0 ]; then
  say "nenhum app encontrado em apps/"
fi

# Python host
if [ -f hosts/python/pyproject.toml ]; then
  py_v="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' hosts/python/pyproject.toml | head -1)"
  [ "$py_v" = "$v" ] || say "hosts/python/pyproject.toml diz $py_v, VERSION diz $v"
fi

# Package.json do frontend
if [ -f frontend/package.json ]; then
  fe_v="$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' frontend/package.json | head -1)"
  [ "$fe_v" = "$v" ] || say "frontend/package.json diz $fe_v, VERSION diz $v"
fi

# Blood badge on the website must match workspace.blood.
if [ -f website/scripts/generate-badge.mjs ]; then
  if ! node website/scripts/generate-badge.mjs --check >/dev/null; then
    say "docs/assets/badge-blood.svg diverge do toolchain em workspace.blood"
  fi
fi

if [ "$fail" -ne 0 ]; then
  echo "check-version: divergencia(s) de versao" >&2
  exit 1
fi
echo "check-version: ok ($v)"
