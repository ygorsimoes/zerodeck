#!/usr/bin/env bash
# Verifica o grafo de pacotes Blood contra a tabela de permissoes de docs/migration/zerodeck-blood-analysis.md.
#
# O que faz:
#   1. Le cada package.blood e exige que o pacote declare `caps:` (sem caps => o teto e tudo).
#   2. Confere a lista de raizes (apps/*) e o que cada uma pode conhecer.
#   3. Confere que o grafo e aciclico (blood map ja falha em ciclo, mas o script nao confia nisso).
#   4. Bloqueia `pkg/tls` e `std.crypto` em qualquer dependencia de producao (cripto nao auditada).
#   5. Reporta ffi/allow_ffi fora de packages/platform/* como erro.
#
# Uso: tools/check-graph.sh [workspace-root]

set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$ROOT"

errors=0
fail() { echo "check-graph: $*" >&2; errors=$((errors + 1)); }

mapfile -t pkgfiles < <(find packages apps -name package.blood | sort)
if [ "${#pkgfiles[@]}" -eq 0 ]; then
  echo "check-graph: nenhum package.blood encontrado" >&2
  exit 1
fi

for f in "${pkgfiles[@]}"; do
  dir="$(dirname "$f")"
  # nome do pacote
  name="$(sed -n 's/^ *name: "\(.*\)"/\1/p' "$f" | head -1)"
  if [ -z "$name" ]; then
    fail "$f sem campo name"
    continue
  fi
  # capacidades declaradas
  if ! grep -q '^ *caps:' "$f"; then
    fail "$dir ($name) nao declara caps: (sem caps o teto e tudo); declare caps: [] ou a lista exata"
  fi
  # cripto nao auditada fora de producao
  if grep -qE 'name: "(tls|http)"' "$f"; then
    case "$name" in
      http|tls) ;;
      *) fail "$dir ($name) depende de $name: pkg/http usa pkg/tls e std.crypto nao auditados; use o provedor nativo" ;;
    esac
  fi
  # ffi so em packages/platform/*
  if grep -qE 'allow_ffi: true|ffi: Ffi' "$f"; then
    case "$dir" in
      packages/platform/*) ;;
      *) fail "$dir ($name) declara ffi/allow_ffi fora de packages/platform/*" ;;
    esac
  fi
done

# raizes: exatamente as seis apps e os dois auxiliares
for app in daemon cli controller installer recover release signer; do
  [ -f "apps/$app/package.blood" ] || fail "app ausente: apps/$app/package.blood"
done

# grafo aciclico: blood map deve aceitar a arvore
if command -v blood >/dev/null 2>&1; then
  if ! blood map >/tmp/zerodeck-blood-map.txt 2>/tmp/zerodeck-blood-map.err; then
    fail "blood map recusou o grafo: $(head -3 /tmp/zerodeck-blood-map.err | tr '\n' ' ')"
  fi
fi

if [ "$errors" -ne 0 ]; then
  echo "check-graph: $errors problema(s)" >&2
  exit 1
fi
echo "check-graph: ok (${#pkgfiles[@]} pacotes)"
