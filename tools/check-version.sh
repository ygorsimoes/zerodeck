#!/usr/bin/env bash
# Conferencia da versao declarada: VERSION e a fonte unica.
#
# Confere o workspace Rust/Python/frontend (enquanto existirem) e o workspace Blood:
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

# CLI and recover must consume the generated constants, never cwd VERSION or literals.
if grep -RInE 'VERSION_TEXT|read_text\("(\.\./\.\./)?VERSION"\)' \
    apps/cli apps/recover --include='*.blood' >/dev/null 2>&1; then
  say "apps/cli ou apps/recover leem VERSION do cwd ou mantem constante literal"
fi
if ! grep -q 'contracts.version.DECLARED_VERSION' apps/cli/main.blood 2>/dev/null; then
  say "apps/cli/main.blood nao usa contracts.version.DECLARED_VERSION"
fi
if ! grep -q 'DECLARED_VERSION' apps/recover/cli.blood 2>/dev/null; then
  say "apps/recover/cli.blood nao usa a constante gerada DECLARED_VERSION"
fi

# Rust workspace (fica ate o commit de remocao do Rust)
if [ -f Cargo.toml ]; then
  cargo_v="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -1)"
  [ "$cargo_v" = "$v" ] || say "Cargo.toml diz $cargo_v, VERSION diz $v"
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

if [ "$fail" -ne 0 ]; then
  echo "check-version: divergencia(s) de versao" >&2
  exit 1
fi
echo "check-version: ok ($v)"
