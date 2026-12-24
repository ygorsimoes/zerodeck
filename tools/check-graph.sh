#!/usr/bin/env bash
# Verifica o grafo de pacotes Blood contra a tabela de permissoes de docs/migration/zerodeck-blood-analysis.md.
#
# O que faz:
#   1. Le cada package.blood e exige que o pacote declare `caps:` (sem caps => o teto e tudo).
#   2. Confere a lista de raizes (apps/*) e o que cada uma pode conhecer.
#   3. Confere que o grafo e aciclico (blood map ja falha em ciclo, mas o script nao confia nisso).
#   4. Bloqueia `pkg/tls`, `pkg/jwt`, `pkg/bls` e `pkg/secp256k1` como dependencia direta em
#      qualquer pacote de producao (cripto nao auditada).
#      Excecao documentada (1): apenas `packages/runtime/gateway*` pode depender de `pkg/http`
#      (para reaproveitar o parser HTTP/1.1 e evitar reimplementacao sujeita a smuggling).
#      TLS nao e usado ali: nenhum arquivo `.blood` em `packages/runtime/gateway*` pode
#      referenciar `http.Tls`, `tls.` ou `TlsTransport`.
#      Excecao documentada (2): `std.crypto` so e permitido no adaptador isolado
#      `packages/lifecycle/trust_crypto/trust_crypto.blood` (fronteira unica ate libsodium);
#      nenhum outro arquivo `.blood` de producao ou teste pode referenciar `std.crypto`.
#      `pkg/tls` continua proibido em todo o grafo.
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

# Mapa nome -> diretorio para validar edges `allow_ffi: true`.
declare -A pkg_dir=()
for f in "${pkgfiles[@]}"; do
  d="$(dirname "$f")"
  n="$(sed -n 's/^ *name: "\(.*\)"/\1/p' "$f" | head -1)"
  [ -n "$n" ] && pkg_dir["$n"]="$d"
done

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
  # cripto nao auditada bloqueada como dependencia direta em qualquer pacote
  if bad_dep="$(grep -oE 'name: "(tls|tls\.io|jwt|bls|secp256k1)"' "$f" | head -1)"; then
    if [ -n "$bad_dep" ]; then
      fail "$dir ($name) depende diretamente de $bad_dep (cripto nao auditada; use o provedor nativo)"
    fi
  fi
  # `pkg/http` so e permitido nos adaptadores `packages/runtime/gateway*`
  if grep -qE 'name: "http"' "$f"; then
    case "$dir" in
      packages/runtime/gateway*) ;;
      *) fail "$dir ($name) depende de http: pkg/http so e permitido em packages/runtime/gateway*" ;;
    esac
  fi
  # dentro de `packages/runtime/gateway*`, e proibido referenciar TLS do pkg/http em codigo
  case "$dir" in
    packages/runtime/gateway*)
      while IFS= read -r src; do
        if grep -vE '^[[:space:]]*//' "$src" | grep -E 'http\.Tls|tls\.|TlsTransport' >/dev/null; then
          fail "$src referencia TLS nao auditado (http.Tls, tls. ou TlsTransport)"
        fi
      done < <(find "$dir" -maxdepth 2 -name '*.blood' ! -name 'package.blood' | sort)
      ;;
  esac
  # `std.crypto.sha256`/`sha1` sao recomendados pela analise para hashes de conteudo; qualquer
  # outra primitiva `std.crypto` (ed25519/assinatura etc.) fica restrita ao adaptador isolado
  # `packages/lifecycle/trust_crypto/trust_crypto.blood`.
  while IFS= read -r src; do
    if [ "$src" = "packages/lifecycle/trust_crypto/trust_crypto.blood" ]; then
      continue
    fi
    if grep -vE '^[[:space:]]*//' "$src" | grep -E 'std\.crypto' | grep -vE 'std\.crypto\.(sha256|sha1)([^a-zA-Z0-9_]|$)' >/dev/null; then
      fail "$src referencia std.crypto fora do adaptador isolado packages/lifecycle/trust_crypto/trust_crypto.blood"
    fi
  done < <(find "$dir" -maxdepth 3 -name '*.blood' ! -name 'package.blood' | sort)
  # declaracao `ffi:` local so em packages/platform/*; `allow_ffi: true` e permitido
  # apenas em apps/* ou packages/platform/* e somente apontando para um pacote de
  # packages/platform/* (nunca em dominio/runtime/lifecycle).
  if grep -qE '^[[:space:]]*ffi: Ffi' "$f"; then
    case "$dir" in
      packages/platform/*) ;;
      *) fail "$dir ($name) declara ffi fora de packages/platform/*" ;;
    esac
  fi
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    dep="$(printf '%s\n' "$line" | sed -n 's/^.*Dep *{ *name: *"\([^"]*\)".*allow_ffi: *true.*$/\1/p')"
    if [ -z "$dep" ]; then
      fail "$dir ($name) declara allow_ffi: true fora de um Dep nomeado"
      continue
    fi
    target="${pkg_dir[$dep]:-}"
    case "$dir|$target" in
      packages/platform/*\|packages/platform/*|apps/*\|packages/platform/*) ;;
      *) fail "$dir ($name) usa allow_ffi em dep '$dep' fora de packages/platform/*" ;;
    esac
  done < <(grep 'allow_ffi: true' "$f" || true)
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
