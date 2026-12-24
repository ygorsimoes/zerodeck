#!/usr/bin/env bash
# Verifica o grafo de pacotes Blood contra a matriz de permissoes do §5.2 de
# docs/migration/zerodeck-blood-analysis.md.
#
# Regras verificadas (falha fechado):
#   1. Todo package.blood declara `caps:`; capacidades declaradas sao subconjunto do teto
#      do seu papel; pacotes de dominio/neutros exigem exatamente `caps: []`.
#   2. Dependencias diretas permitidas por app/pacote (tabela abaixo), incluindo test_deps.
#   3. Arestas de grants/dep caps nao excedem as capacidades do pacote alvo.
#   4. `pkg/http` so pode ser dependencia direta de `packages/runtime/gateway*`, com
#      `allow_ffi: false`; nenhum codigo pode referenciar TLS (`http.Tls`, `tls.`,
#      `TlsTransport`).
#   5. Bloqueio transitivo de cripto nao auditada (`tls`, `tls.io`, `jwt`, `bls`,
#      `secp256k1`), inclusive quando alcancada via `pkg/http` fora da excecao dos gateways.
#   6. `apps/recover` e independente: so pode depender de `recover_reader`, sem nenhuma
#      dependencia transitiva interna adicional, rede ou cripto.
#   7. `std.crypto` so pode aparecer no arquivo unico
#      `packages/lifecycle/trust_crypto/trust_crypto.blood` (excecao unica, sem excecoes
#      adicionais).
#   8. `ffi` so em packages/platform/notify e packages/platform/processes; `allow_ffi`
#      apenas de apps/platform para esses provedores.
#   9. O grafo e aciclico (DFS local + `blood map` quando disponivel).
#
# Uso: tools/check-graph.sh [workspace-root]

set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$ROOT"

python3 - "$ROOT" <<'PY'
from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1]).resolve()
errors: list[str] = []


def fail(message: str) -> None:
    errors.append(message)


def strip_comment(line: str) -> str:
    in_string = False
    escaped = False
    i = 0
    while i < len(line):
        ch = line[i]
        if ch == '"' and not escaped:
            in_string = not in_string
        if not in_string and ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
            return line[:i]
        escaped = (ch == "\\") and not escaped
        i += 1
    return line


def strip_comments(text: str) -> str:
    return "\n".join(strip_comment(line) for line in text.splitlines())


def parse_caps_list(raw: str) -> list[str]:
    return re.findall(r"\.([A-Za-z][A-Za-z0-9]*)", raw)


def parse_dep_block(body: str) -> dict[str, object]:
    dep: dict[str, object] = {"name": "", "caps": None, "allow_ffi": False}
    m = re.search(r'name\s*:\s*"([^"]+)"', body)
    if m:
        dep["name"] = m.group(1)
    m = re.search(r"caps\s*:\s*\[([^\]]*)\]", body, re.S)
    if m:
        dep["caps"] = set(parse_caps_list(m.group(1)))
    m = re.search(r"allow_ffi\s*:\s*(true|false)", body)
    if m:
        dep["allow_ffi"] = m.group(1) == "true"
    return dep


def parse_dep_list(text: str, key: str) -> list[dict[str, object]] | None:
    m = re.search(rf"(?m)^\s*{key}\s*:\s*\[(.*?)\]", text, re.S)
    if not m:
        return None
    body = m.group(1)
    return [parse_dep_block(dep_body) for dep_body in re.findall(r"Dep\s*\{([^{}]*)\}", body, re.S)]


# --- Matriz §5.2 -------------------------------------------------------------

EXPECTED_APPS = {
    "apps/daemon",
    "apps/cli",
    "apps/controller",
    "apps/installer",
    "apps/recover",
    "apps/release",
    "apps/signer",
}

ALLOWED_DEPS: dict[str, set[str]] = {
    # sete apps
    "apps/daemon": {
        "contracts", "gateway_http", "gateway_fetch", "replay", "ws_session",
        "inventory", "plugins", "steam", "steam_bundle", "cef_cdp",
        "storage", "notify", "processes",
    },
    "apps/cli": {"contracts"},
    "apps/controller": {
        "contracts", "selection", "trust", "trust_crypto", "activation", "admin",
        "host", "host_fs", "backup", "journal", "journal_fs", "boot_fs",
        "storage", "archives",
    },
    "apps/installer": {
        "contracts", "archives", "host", "host_fs", "journal", "journal_fs",
        "boot_fs", "storage", "hash",
    },
    "apps/recover": {"recover_reader"},
    "apps/release": {"archives", "contracts", "hash"},
    "apps/signer": {"contracts"},
    # ferramenta de geracao
    "tools/dto-gen": set(),
    # dominio neutro / lifecycle puro
    "packages/contracts": set(),
    "packages/lifecycle/activation": {"contracts", "journal", "selection", "trust"},
    "packages/lifecycle/admin": {"contracts"},
    "packages/lifecycle/backup": {"contracts", "journal"},
    "packages/lifecycle/boot_fs": set(),
    "packages/lifecycle/host": {"contracts", "journal", "backup", "admin"},
    "packages/lifecycle/host_fs": {"host", "journal", "storage_pure", "boot_fs"},
    "packages/lifecycle/journal": set(),
    "packages/lifecycle/journal_fs": {"journal"},
    "packages/lifecycle/recover_reader": set(),
    "packages/lifecycle/selection": {"contracts", "trust"},
    "packages/lifecycle/staging": {"contracts"},
    "packages/lifecycle/trust": {"contracts", "trust_crypto"},
    "packages/lifecycle/trust_crypto": set(),
    # plataforma
    "packages/platform/archives": {"storage_pure"},
    "packages/platform/hash": set(),
    "packages/platform/network/policy": set(),
    "packages/platform/notify": set(),
    "packages/platform/processes": set(),
    "packages/platform/storage": {"storage_pure"},
    "packages/platform/storage/pure": set(),
    # runtime
    "packages/runtime/cef_cdp": {"steam", "steam_bundle", "ws_session", "hash", "contracts"},
    "packages/runtime/gateway_fetch": {"http", "network_policy", "gateway_http", "ws_session", "contracts"},
    "packages/runtime/gateway_http": {"http", "network_policy", "ws_session", "contracts"},
    "packages/runtime/inventory": {"contracts"},
    "packages/runtime/plugins": {"contracts"},
    "packages/runtime/replay": {"contracts"},
    "packages/runtime/steam": {"contracts"},
    "packages/runtime/steam_bundle": {"contracts", "steam"},
    "packages/runtime/ws_session": {"contracts"},
}

EXTRA_TEST_DEPS: dict[str, set[str]] = {
    "packages/lifecycle/recover_reader": {"journal"},
}

CAP_CEILING: dict[str, set[str]] = {
    "apps/daemon": {"Clock", "Env", "Fs", "Net", "Process", "Random", "Scheduler", "Stdio", "Tty"},
    "apps/cli": {"Stdio", "Env", "Fs", "Process", "Clock", "Tty"},
    "apps/controller": {"Stdio", "Env", "Fs", "Net", "Process", "Clock", "Random"},
    "apps/installer": {"Stdio", "Env", "Fs", "Process", "Clock", "Random", "Net"},
    "apps/recover": {"Fs", "Stdio", "Env", "Process", "Clock"},
    "apps/release": {"Stdio", "Env", "Fs", "Process", "Net", "Clock", "Random"},
    "apps/signer": {"Stdio", "Fs", "Env"},
    "tools/dto-gen": {"Fs"},
    "packages/lifecycle/boot_fs": {"Fs"},
    "packages/lifecycle/journal_fs": {"Fs"},
    "packages/lifecycle/host_fs": {"Fs", "Process", "Clock"},
    "packages/platform/archives": {"Fs"},
    "packages/platform/storage": {"Fs", "Clock", "Env"},
    "packages/runtime/cef_cdp": {"Net", "Clock"},
    "packages/runtime/gateway_fetch": {"Clock", "Fs", "Net", "Process", "Random", "Scheduler"},
    "packages/runtime/gateway_http": {"Clock", "Fs", "Net", "Process", "Random", "Scheduler"},
}

KNOWN_CAPS = {"Clock", "Env", "Fs", "Net", "Process", "Random", "Scheduler", "Stdio", "Tty", "Db"}
CRYPTO_PACKAGES = {"tls", "tls.io", "jwt", "bls", "secp256k1"}
FFI_PACKAGES = {"packages/platform/notify", "packages/platform/processes"}
STD_CRYPTO_EXCEPTION = "packages/lifecycle/trust_crypto/trust_crypto.blood"

# --- Load package manifests and package.lock ---------------------------------

manifest_paths = sorted(
    [p for base in ("apps", "packages") for p in (root / base).rglob("package.blood")]
    + ([root / "tools/dto-gen/package.blood"] if (root / "tools/dto-gen/package.blood").is_file() else [])
)
if not manifest_paths:
    print("check-graph: nenhum package.blood encontrado", file=sys.stderr)
    raise SystemExit(1)

packages: dict[str, dict[str, object]] = {}
by_dir: dict[str, dict[str, object]] = {}

for path in manifest_paths:
    rel_dir = path.parent.relative_to(root).as_posix()
    raw = path.read_text(encoding="utf-8")
    text = strip_comments(raw)
    m = re.search(r'(?m)^\s*name\s*:\s*"([^"]+)"', text)
    if not m:
        fail(f"{path.relative_to(root)} sem campo name")
        continue
    name = m.group(1)
    if name in packages:
        fail(f"{path.relative_to(root)}: nome duplicado '{name}' (ja em {packages[name]['dir']})")
        continue
    caps_m = re.search(r"(?m)^\s*caps\s*:\s*\[([^\]]*)\]", text)
    if not caps_m:
        fail(f"{rel_dir} ({name}) nao declara caps: (sem caps o teto e tudo); declare caps: [] ou a lista exata")
        caps: set[str] = set()
    else:
        caps = set(parse_caps_list(caps_m.group(1)))
    test_caps_m = re.search(r"(?m)^\s*test_caps\s*:\s*\[([^\]]*)\]", text)
    test_caps = set(parse_caps_list(test_caps_m.group(1))) if test_caps_m else set()
    deps = parse_dep_list(text, "deps") or []
    test_deps = parse_dep_list(text, "test_deps") or []
    has_ffi = re.search(r"(?m)^\s*ffi\s*:", text) is not None
    pkg = {
        "name": name,
        "dir": rel_dir,
        "path": path,
        "raw": raw,
        "caps": caps,
        "test_caps": test_caps,
        "deps": deps,
        "test_deps": test_deps,
        "ffi": has_ffi,
    }
    packages[name] = pkg
    by_dir[rel_dir] = pkg

external: dict[str, dict[str, object]] = {}
lock_path = root / "package.lock"
if lock_path.is_file():
    lock_text = strip_comments(lock_path.read_text(encoding="utf-8"))
    for body in re.findall(r"LockedDep\s*\{([^{}]*)\}", lock_text, re.S):
        m = re.search(r'name\s*:\s*"([^"]+)"', body)
        if not m:
            fail("package.lock: LockedDep sem name")
            continue
        name = m.group(1)
        caps_m = re.search(r"caps\s*:\s*\[([^\]]*)\]", body)
        caps = set(parse_caps_list(caps_m.group(1))) if caps_m else set()
        deps_m = re.search(r"deps\s*:\s*\[([^\]]*)\]", body)
        deps = re.findall(r'"([^"]+)"', deps_m.group(1)) if deps_m else []
        external[name] = {"name": name, "caps": caps, "deps": deps}

for app_dir in sorted(EXPECTED_APPS):
    if app_dir not in by_dir:
        fail(f"app ausente: {app_dir}/package.blood")

# --- Per-package matrix, caps, ffi and dependency checks ---------------------

for name, pkg in sorted(packages.items()):
    rel = str(pkg["dir"])
    display = f"{rel} ({name})"
    if rel not in ALLOWED_DEPS:
        fail(f"{display} nao esta na matriz de permissoes do §5.2")
        allowed: set[str] = set()
    else:
        allowed = ALLOWED_DEPS[rel]

    caps = pkg["caps"]
    assert isinstance(caps, set)
    unknown_caps = caps - KNOWN_CAPS
    if unknown_caps:
        fail(f"{display} declara caps desconhecidas: {sorted(unknown_caps)}")
    ceiling = CAP_CEILING.get(rel, set())
    if not caps <= ceiling:
        fail(f"{display} caps {sorted(caps)} excedem o teto {sorted(ceiling)}")
    if rel not in CAP_CEILING:
        if len(caps) != 0:
            fail(f"{display} e pacote puro e deve declarar caps: []")
    test_caps = pkg["test_caps"]
    assert isinstance(test_caps, set)
    unknown_test = test_caps - KNOWN_CAPS
    if unknown_test:
        fail(f"{display} declara test_caps desconhecidas: {sorted(unknown_test)}")

    # ffi declarations are reserved to the two audited platform shims.
    if pkg["ffi"] and rel not in FFI_PACKAGES:
        fail(f"{display} declara ffi fora de {sorted(FFI_PACKAGES)}")

    for dep_key, dep_list in (("deps", pkg["deps"]), ("test_deps", pkg["test_deps"])):
        assert isinstance(dep_list, list)
        for dep in dep_list:
            dep_name = str(dep["name"])
            if not dep_name:
                fail(f"{display} declara Dep sem nome em {dep_key}")
                continue
            if dep_key == "deps":
                if dep_name not in allowed:
                    fail(f"{display} depende de '{dep_name}' fora das dependencias permitidas do §5.2")
            else:
                if dep_name not in allowed and dep_name not in EXTRA_TEST_DEPS.get(rel, set()):
                    fail(f"{display} declara test_dep '{dep_name}' fora das dependencias permitidas do §5.2")
            if dep_name == "http" and not rel.startswith("packages/runtime/gateway"):
                fail(f"{display} depende de http: pkg/http so e permitido em packages/runtime/gateway*")
            if dep_name == "http" and dep.get("allow_ffi") is True:
                fail(f"{display} usa allow_ffi em pkg/http")
            if dep_name in CRYPTO_PACKAGES:
                fail(f"{display} depende de cripto nao auditada '{dep_name}'")
            dep_caps = dep.get("caps")
            if isinstance(dep_caps, set):
                target = packages.get(dep_name)
                if target is not None:
                    target_caps = target["caps"]
                    assert isinstance(target_caps, set)
                    if not dep_caps <= target_caps:
                        fail(
                            f"{display} concede caps {sorted(dep_caps)} a '{dep_name}' acima do teto "
                            f"{sorted(target_caps)}"
                        )
                elif dep_name in external:
                    lock_caps = external[dep_name]["caps"]
                    assert isinstance(lock_caps, set)
                    if not dep_caps <= lock_caps:
                        fail(
                            f"{display} concede caps {sorted(dep_caps)} a '{dep_name}' acima do lock "
                            f"{sorted(lock_caps)}"
                        )
            if dep.get("allow_ffi") is True:
                if not (rel.startswith("apps/") or rel.startswith("packages/platform/")):
                    fail(f"{display} usa allow_ffi em '{dep_name}' fora de apps/platform")
                if dep_name not in FFI_PACKAGES:
                    fail(f"{display} usa allow_ffi em '{dep_name}', que nao e provedor ffi auditado")

# --- Internal dependency graph, cycles, crypto reachability, recover --------

adjacency: dict[str, set[str]] = {}
for name, pkg in packages.items():
    deps = pkg["deps"]
    assert isinstance(deps, list)
    adjacency[name] = {str(d["name"]) for d in deps if str(d["name"])}


def dir_of(name: str) -> str | None:
    pkg = packages.get(name)
    return str(pkg["dir"]) if pkg is not None else None


def reachable_crypto(start: str) -> tuple[bool, bool]:
    """Returns (crypto_without_http_exception, crypto_via_gateway_http)."""
    bad = False
    via_http = False
    seen: set[tuple[str, bool]] = set()
    stack: list[tuple[str, bool]] = [(start, False)]
    while stack:
        node, used_exception = stack.pop()
        if node in seen:
            continue
        seen.add((node, used_exception))
        if node in CRYPTO_PACKAGES:
            if used_exception:
                via_http = True
            else:
                bad = True
            continue
        if node in adjacency:
            for dep in adjacency[node]:
                next_exception = used_exception
                if dep == "http" and node in packages and str(packages[node]["dir"]).startswith("packages/runtime/gateway"):
                    next_exception = True
                stack.append((dep, next_exception))
        elif node in external:
            for dep in external[node]["deps"]:
                stack.append((str(dep), used_exception))
    return bad, via_http


# Cycles over internal packages.
state: dict[str, int] = {}


def visit(name: str, stack: list[str]) -> None:
    state[name] = 1
    stack.append(name)
    for dep in sorted(adjacency.get(name, set())):
        if dep not in adjacency:
            continue
        if state.get(dep, 0) == 1:
            cycle = " -> ".join(stack + [dep])
            fail(f"ciclo de dependencias Blood: {cycle}")
        elif state.get(dep, 0) == 0:
            visit(dep, stack)
    stack.pop()
    state[name] = 2


for name in sorted(adjacency):
    if state.get(name, 0) == 0:
        visit(name, [])

for name, pkg in sorted(packages.items()):
    bad_crypto, _via_http = reachable_crypto(name)
    if bad_crypto:
        fail(f"{pkg['dir']} ({name}) alcanca cripto nao auditada transitivamente (fora da excecao gateway->http)")

# Recover must know only recover_reader and nothing transitively beyond it.
recover = packages.get("recover")
if recover is not None:
    recover_deps = {str(d["name"]) for d in recover["deps"]}  # type: ignore[index]
    if recover_deps - {"recover_reader"}:
        fail(f"apps/recover deve depender somente de recover_reader; encontrado {sorted(recover_deps)}")
    recover_test_deps = {str(d["name"]) for d in recover["test_deps"]}  # type: ignore[index]
    if recover_test_deps:
        fail(f"apps/recover nao pode declarar test_deps internos: {sorted(recover_test_deps)}")
    seen_recover: set[str] = set()
    queue = list(recover_deps)
    while queue:
        node = queue.pop()
        if node in seen_recover:
            continue
        seen_recover.add(node)
        if node not in {"recover_reader"}:
            fail(f"apps/recover alcanca pacote interno proibido '{node}' transitivamente")
        for dep in adjacency.get(node, set()):
            queue.append(dep)
    if any(node in CRYPTO_PACKAGES for node in seen_recover):
        fail("apps/recover alcanca cripto nao auditada")
    if "http" in seen_recover:
        fail("apps/recover alcanca pkg/http")

# --- Source-level gates: std.crypto unique exception and TLS references -----

source_files = sorted(
    [p for base in ("apps", "packages") for p in (root / base).rglob("*.blood")]
    + ([p for p in (root / "tools/dto-gen").rglob("*.blood")] if (root / "tools/dto-gen").exists() else [])
)
for src in source_files:
    rel = src.relative_to(root).as_posix()
    try:
        text = src.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        fail(f"{rel}: fonte Blood nao e UTF-8 valido")
        continue
    for lineno, line in enumerate(text.splitlines(), 1):
        code = strip_comment(line)
        if "std.crypto" in code and rel != STD_CRYPTO_EXCEPTION:
            fail(
                f"{rel}:{lineno} referencia std.crypto fora da excecao unica {STD_CRYPTO_EXCEPTION}"
            )
        if re.search(r"http\.Tls|\btls\.|TlsTransport", code):
            fail(f"{rel}:{lineno} referencia TLS nao auditado (http.Tls, tls. ou TlsTransport)")

# --- blood map still accepts the graph (if compiler is available) ------------

if subprocess.run(["bash", "-lc", "command -v blood >/dev/null 2>&1"]).returncode == 0:
    result = subprocess.run(["blood", "map"], cwd=root, text=True, capture_output=True)
    if result.returncode != 0:
        tail = " ".join((result.stderr or result.stdout).splitlines()[:3])
        fail(f"blood map recusou o grafo: {tail}")

if errors:
    for error in errors:
        print(f"check-graph: {error}", file=sys.stderr)
    print(f"check-graph: {len(errors)} problema(s)", file=sys.stderr)
    raise SystemExit(1)

print(f"check-graph: ok ({len(packages)} pacotes)")
PY
