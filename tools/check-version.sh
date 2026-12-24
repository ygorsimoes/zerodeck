#!/usr/bin/env bash
# Conferencia da versao declarada: VERSION e a fonte unica para o Blood.
#
# Ele continua conferindo os marcadores rust/ml/host ate o PR de remocao do Rust, depois
# passa a conferir apenas VERSION e Python. Sai 1 em qualquer divergencia.
#
# Uso: tools/check-version.sh [workspace-root]

set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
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
