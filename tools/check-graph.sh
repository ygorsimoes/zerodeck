#!/usr/bin/env bash
# Verifies the Blood package graph against the permissions declared in AGENTS.md.
#
# Verified rules (fail closed):
#   1. Every package.blood declares `caps:`; declared capabilities are a subset of its role
#      ceiling; domain/neutral packages require exactly `caps: []`.
#   2. Direct dependencies allowed per app/package (table below, including test_deps).
#      External `test_deps` only accept `test_only: true` providers from package.lock.
#   3. `Dep { caps }` edges do not exceed the capabilities of the target package or the lock.
#   4. `pkg/http` may only be a direct dependency of `packages/runtime/gateway*`, with
#      `allow_ffi: false`; no code may reference TLS (`http.Tls`, `tls.`,
#      `TlsTransport`).
#   5. Transitive block of unaudited crypto (`tls`, `tls.io`, `jwt`, `bls`,
#      `secp256k1`), including when reached via `pkg/http` outside the gateway exception.
#   6. `apps/recover` is independent: it may only depend on `recover_reader`, with no
#      additional internal transitive dependency, network or crypto.
#   7. `std.crypto` is forbidden across the whole graph (no exceptions). `trust_crypto` uses
#      audited libsodium via the narrow C shim `sodium_ed25519.c`.
#   8. `ffi` only in packages/platform/* or the audited boundary `packages/lifecycle/trust_crypto`;
#      `allow_ffi: true` only in apps/*, packages/platform/*, `gateway_fetch->{tls,dns}_native` or
#      `host_fs->storage`, pointing to an allowed ffi provider; every `extern` symbol in
#      `.blood` must be listed in `ffi.symbols`; the only C shims on disk/manifest are
#      `spawn.c`, `safe_open.c`, `tls_native.c`, `dns_native.c` and `sodium_ed25519.c`.
#   9. `test_caps` respects the declared ceiling (`TEST_CAP_CEILING` / `CAP_CEILING`) and `workspace.blood`
#      may only contain explicitly audited `Grant`s.
#  10. The graph is acyclic (local DFS + `blood map` when available).
#
# The table covers the eight apps (daemon, cli, controller, installer, policy, recover, release, signer),
# the domain/platform/runtime packages and the tools/dto-gen tool.
#
# Usage: tools/check-graph.sh [workspace-root]

set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$ROOT"

python3 - "$ROOT" <<'PY'
from __future__ import annotations

import re
import shutil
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


def find_matching(text: str, open_index: int, open_ch: str, close_ch: str) -> int:
    """Returns the index of the matching close delimiter, ignoring strings."""
    depth = 0
    in_string = False
    escaped = False
    i = open_index
    while i < len(text):
        ch = text[i]
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return -1


def read_quoted(text: str, start: int) -> tuple[str, int]:
    """Reads a double-quoted string starting at ``start``; returns (value, next index)."""
    out: list[str] = []
    i = start + 1
    while i < len(text):
        ch = text[i]
        if ch == "\\" and i + 1 < len(text):
            nxt = text[i + 1]
            out.append({"n": "\n", "r": "\r", "t": "\t"}.get(nxt, nxt))
            i += 2
            continue
        if ch == '"':
            return "".join(out), i + 1
        out.append(ch)
        i += 1
    return "", len(text)


def parse_fields(
    body: str,
    context: str,
) -> dict[str, tuple[str, str]]:
    """Parses top-level ``key: value`` fields of a Blood object body."""
    fields: dict[str, tuple[str, str]] = {}
    i = 0
    n = len(body)
    while i < n:
        while i < n and (body[i].isspace() or body[i] in ",;"):
            i += 1
        if i >= n:
            break
        if not (body[i].isalpha() or body[i] == "_"):
            fail(f"{context}: unexpected token in package.blood/manifest")
            break
        start = i
        while i < n and (body[i].isalnum() or body[i] == "_"):
            i += 1
        key = body[start:i]
        while i < n and body[i].isspace():
            i += 1
        if i >= n or body[i] != ":":
            fail(f"{context}: field '{key}' missing ':'")
            break
        i += 1
        while i < n and body[i].isspace():
            i += 1
        if i >= n:
            fail(f"{context}: field '{key}' has no value")
            break
        if body[i] == "[":
            end = find_matching(body, i, "[", "]")
            if end < 0:
                fail(f"{context}: unclosed list '{key}'")
                break
            value: tuple[str, str] = ("list", body[i + 1 : end])
            i = end + 1
        elif body[i] == "{":
            end = find_matching(body, i, "{", "}")
            if end < 0:
                fail(f"{context}: unclosed block '{key}'")
                break
            value = ("block", body[i + 1 : end])
            i = end + 1
        elif body[i] == '"':
            text, i = read_quoted(body, i)
            value = ("string", text)
        else:
            token_start = i
            while (
                i < n
                and not body[i].isspace()
                and body[i] not in ",;]}"
            ):
                i += 1
            token = body[token_start:i]
            if not token:
                fail(f"{context}: empty value for '{key}'")
                break
            probe = i
            while probe < n and body[probe].isspace():
                probe += 1
            if probe < n and body[probe] == "{":
                end = find_matching(body, probe, "{", "}")
                if end < 0:
                    fail(f"{context}: unclosed block for '{key}'")
                    break
                value = ("block", body[probe + 1 : end])
                i = end + 1
            elif probe < n and body[probe] == "[":
                end = find_matching(body, probe, "[", "]")
                if end < 0:
                    fail(f"{context}: unclosed list for '{key}'")
                    break
                value = ("list", body[probe + 1 : end])
                i = end + 1
            else:
                value = ("scalar", token)
        if key in fields:
            fail(f"{context}: duplicate field '{key}'")
        fields[key] = value
    return fields


def as_string(fields: dict[str, tuple[str, str]], key: str, context: str) -> str:
    value = fields.get(key)
    if value is None:
        fail(f"{context}: required field '{key}' is missing")
        return ""
    if value[0] != "string":
        fail(f"{context}: field '{key}' must be a string")
        return ""
    return value[1]


def parse_caps(raw: str, context: str) -> set[str]:
    caps = set(re.findall(r"\.([A-Za-z][A-Za-z0-9_]*)", raw))
    leftover = re.sub(r"\.([A-Za-z][A-Za-z0-9_]*)", "", raw)
    leftover = leftover.replace(",", "").strip()
    if leftover:
        fail(f"{context}: malformed caps list")
    return caps


def parse_caps_field(
    fields: dict[str, tuple[str, str]],
    key: str,
    context: str,
) -> set[str]:
    value = fields.get(key)
    if value is None:
        return set()
    if value[0] != "list":
        fail(f"{context}: '{key}' must be a list")
        return set()
    return parse_caps(value[1], f"{context}.{key}")


def parse_bool_field(
    fields: dict[str, tuple[str, str]],
    key: str,
    default: bool,
    context: str,
) -> bool:
    value = fields.get(key)
    if value is None:
        return default
    if value[0] != "scalar" or value[1] not in {"true", "false"}:
        fail(f"{context}: '{key}' must be true or false")
        return default
    return value[1] == "true"


def parse_dep_blocks(
    raw_list: str,
    context: str,
) -> list[dict[str, object]]:
    deps: list[dict[str, object]] = []
    i = 0
    n = len(raw_list)
    while i < n:
        while i < n and (raw_list[i].isspace() or raw_list[i] in ",;"):
            i += 1
        if i >= n:
            break
        if not raw_list.startswith("Dep", i) or (
            i + 3 < n and (raw_list[i + 3].isalnum() or raw_list[i + 3] == "_")
        ):
            fail(f"{context}: unexpected item in dependency list")
            break
        j = i + 3
        while j < n and raw_list[j].isspace():
            j += 1
        if j >= n or raw_list[j] != "{":
            fail(f"{context}: Dep without '{{' block")
            break
        end = find_matching(raw_list, j, "{", "}")
        if end < 0:
            fail(f"{context}: unclosed Dep")
            break
        dep_body = raw_list[j + 1 : end]
        dep_fields = parse_fields(dep_body, f"{context}.Dep")
        dep_name = as_string(dep_fields, "name", f"{context}.Dep")
        dep_caps_value = dep_fields.get("caps")
        if dep_caps_value is None:
            dep_caps: set[str] | None = None
        elif dep_caps_value[0] != "list":
            fail(f"{context}.Dep({dep_name}): 'caps' must be a list")
            dep_caps = None
        else:
            dep_caps = parse_caps(dep_caps_value[1], f"{context}.Dep({dep_name}).caps")
        deps.append(
            {
                "name": dep_name,
                "caps": dep_caps,
                "allow_ffi": parse_bool_field(
                    dep_fields,
                    "allow_ffi",
                    False,
                    f"{context}.Dep({dep_name})",
                ),
            }
        )
        i = end + 1
    return deps


def parse_manifest(path: Path) -> dict[str, object] | None:
    rel = path.relative_to(root).as_posix()
    raw = strip_comments(path.read_text(encoding="utf-8"))
    m = re.search(r"\bPackage\s*\{", raw)
    if m is None:
        fail(f"{rel}: missing Package block")
        return None
    open_index = raw.find("{", m.start())
    close_index = find_matching(raw, open_index, "{", "}")
    if close_index < 0:
        fail(f"{rel}: unclosed Package block")
        return None
    body = raw[open_index + 1 : close_index]
    fields = parse_fields(body, rel)
    name = as_string(fields, "name", rel)
    if not name:
        return None

    caps_value = fields.get("caps")
    if caps_value is None:
        fail(
            f"{rel} ({name}) does not declare caps: (without caps the ceiling is everything); "
            "declare caps: [] or the exact list"
        )
        caps: set[str] = set()
    else:
        caps = parse_caps_field(fields, "caps", f"{rel} ({name})")

    test_caps = parse_caps_field(fields, "test_caps", f"{rel} ({name})")
    ffi_value = fields.get("ffi")

    def deps_of(key: str) -> list[dict[str, object]]:
        value = fields.get(key)
        if value is None:
            return []
        if value[0] != "list":
            fail(f"{rel} ({name}): '{key}' must be a list")
            return []
        return parse_dep_blocks(value[1], f"{rel} ({name}).{key}")

    return {
        "name": name,
        "dir": path.parent.relative_to(root).as_posix(),
        "path": path,
        "raw": raw,
        "caps": caps,
        "test_caps": test_caps,
        "deps": deps_of("deps"),
        "test_deps": deps_of("test_deps"),
        "ffi": ffi_value,
    }


def parse_lock(path: Path) -> dict[str, dict[str, object]]:
    external: dict[str, dict[str, object]] = {}
    text = strip_comments(path.read_text(encoding="utf-8"))
    for m in re.finditer(r"\bLockedDep\s*\{", text):
        open_index = text.find("{", m.start())
        close_index = find_matching(text, open_index, "{", "}")
        if close_index < 0:
            fail("package.lock: unclosed LockedDep")
            continue
        body = text[open_index + 1 : close_index]
        fields = parse_fields(body, "package.lock.LockedDep")
        name = as_string(fields, "name", "package.lock.LockedDep")
        if not name:
            continue
        caps = parse_caps_field(fields, "caps", f"package.lock.{name}")
        deps: list[str] = []
        deps_value = fields.get("deps")
        if deps_value is not None:
            if deps_value[0] != "list":
                fail(f"package.lock.{name}: 'deps' must be a list")
            else:
                deps = re.findall(r'"([^"]+)"', deps_value[1])
        external[name] = {
            "name": name,
            "caps": caps,
            "deps": deps,
            "test_only": parse_bool_field(fields, "test_only", False, f"package.lock.{name}"),
        }
    return external


# --- Matriz §5.2 -------------------------------------------------------------

EXPECTED_APPS = {
    "apps/daemon",
    "apps/cli",
    "apps/controller",
    "apps/installer",
    "apps/policy",
    "apps/recover",
    "apps/release",
    "apps/signer",
}

ALLOWED_DEPS: dict[str, set[str]] = {
    # the eight apps
    "apps/daemon": {
        "contracts",
        "dns_native",
        "gateway_http",
        "gateway_fetch",
        "hash",
        "replay",
        "ws_session",
        "inventory",
        "plugins",
        "steam",
        "steam_bundle",
        "cef_cdp",
        "storage",
        "notify",
        "processes",
        "tls_native",
        "admin",
        "archives",
    },
    "apps/cli": {"contracts", "terminal"},
    "apps/controller": {
        "contracts",
        "dns_native",
        "tls_native",
        "terminal",
        "selection",
        "trust",
        "trust_crypto",
        "state",
        "staging",
        "gateway_fetch",
        "network_policy",
        "activation",
        "admin",
        "host",
        "host_fs",
        "backup",
        "journal",
        "journal_fs",
        "boot_fs",
        "storage",
        "archives",
        "hash",
        "plugins",
        "replay",
        "steam",
        "steam_bundle",
        "processes",
    },
    "apps/installer": {
        "contracts",
        "archives",
        "dns_native",
        "host",
        "host_fs",
        "journal",
        "journal_fs",
        "boot_fs",
        "storage",
        "hash",
        "gateway_fetch",
        "network_policy",
        "selection",
        "tls_native",
        "trust",
        "trust_crypto",
    },
    "apps/policy": {"contracts"},
    "apps/recover": {"recover_reader"},
    "apps/release": {"archives", "contracts", "dns_native", "hash", "gateway_fetch", "host", "network_policy", "tls_native", "trust_crypto"},
    "apps/signer": {"contracts", "trust_crypto"},
    # generation tool
    "tools/dto-gen": set(),
    # neutral domain / pure lifecycle
    "packages/contracts": set(),
    "packages/lifecycle/activation": {"state", "contracts", "journal", "selection", "trust"},
    "packages/lifecycle/admin": {"contracts"},
    "packages/lifecycle/backup": {"contracts", "journal"},
    "packages/lifecycle/boot_fs": {"host"},
    "packages/lifecycle/host": {"contracts", "journal", "backup", "admin"},
    "packages/lifecycle/host_fs": {"host", "journal", "storage", "storage_pure", "boot_fs"},
    "packages/lifecycle/journal": set(),
    "packages/lifecycle/journal_fs": {"journal"},
    "packages/lifecycle/recover_reader": set(),
    "packages/lifecycle/selection": {"contracts", "trust"},
    "packages/lifecycle/staging": {"contracts"},
    "packages/lifecycle/state": {"contracts"},
    "packages/lifecycle/trust": {"contracts", "trust_crypto"},
    "packages/lifecycle/trust_crypto": set(),
    # plataforma
    "packages/platform/archives": {"storage_pure"},
    "packages/platform/dns_native": {"network_policy"},
    "packages/platform/hash": set(),
    "packages/platform/network/policy": set(),
    "packages/platform/notify": set(),
    "packages/platform/processes": set(),
    "packages/platform/storage": {"storage_pure"},
    "packages/platform/storage/pure": set(),
    "packages/platform/tls_native": set(),
    # runtime
    "packages/runtime/cef_cdp": {"steam", "steam_bundle", "ws_session", "hash", "contracts"},
    "packages/runtime/gateway_fetch": {
        "http",
        "network_policy",
        "http_policy",
        "ws_session",
        "contracts",
        "replay",
        "dns_native",
        "tls_native",
    },
    "packages/runtime/gateway_http": {
        "http",
        "gateway_fetch",
        "network_policy",
        "http_policy",
        "ws_session",
        "contracts",
        "replay",
    },
    "packages/runtime/http_policy": set(),
    "packages/runtime/inventory": {"contracts"},
    "packages/runtime/plugins": {"contracts"},
    "packages/runtime/replay": {"contracts"},
    "packages/runtime/steam": {"contracts"},
    "packages/terminal": set(),
    "packages/runtime/steam_bundle": {"contracts", "steam"},
    "packages/runtime/ws_session": {"contracts"},
}

EXTRA_TEST_DEPS: dict[str, set[str]] = {
    "packages/lifecycle/recover_reader": {"journal"},
}

CAP_CEILING: dict[str, set[str]] = {
    "apps/daemon": {"Clock", "Env", "Fs", "Net", "Process", "Random", "Scheduler", "Stdio", "Tty"},
    "apps/cli": {"Stdio", "Env", "Fs", "Process", "Clock", "Tty"},
    "apps/controller": {"Stdio", "Env", "Fs", "Net", "Process", "Clock", "Random", "Scheduler", "Tty"},
    "apps/installer": {"Stdio", "Env", "Fs", "Process", "Clock", "Random", "Net", "Scheduler"},
    "apps/policy": {"Fs", "Stdio", "Env", "Process"},
    "apps/recover": {"Fs", "Stdio", "Env", "Process", "Clock"},
    "apps/release": {"Stdio", "Env", "Fs", "Process", "Net", "Clock", "Random", "Scheduler"},
    "apps/signer": {"Stdio", "Fs", "Env", "Process", "Random"},
    "tools/dto-gen": {"Fs"},
    "packages/lifecycle/boot_fs": {"Fs"},
    "packages/lifecycle/journal_fs": {"Fs"},
    "packages/lifecycle/host_fs": {"Fs", "Process", "Clock", "Env"},
    "packages/platform/archives": {"Fs"},
    "packages/platform/dns_native": {"Net"},
    "packages/platform/storage": {"Fs", "Clock", "Env"},
    "packages/platform/tls_native": {"Net", "Clock"},
    "packages/runtime/cef_cdp": {"Net", "Clock", "Random"},
    "packages/runtime/gateway_fetch": {"Clock", "Fs", "Net", "Process", "Random", "Scheduler"},
    "packages/runtime/gateway_http": {"Clock", "Fs", "Net", "Process", "Random", "Scheduler"},
}

TEST_CAP_CEILING: dict[str, set[str]] = {
    # Pure packages whose tests read fixture files, bind local unix sockets, or run child probes.
    "packages/lifecycle/journal": {"Fs"},
    "packages/lifecycle/recover_reader": {"Fs"},
    "packages/lifecycle/state": {"Fs"},
    "packages/platform/notify": {"Fs"},
    "packages/platform/processes": {"Fs", "Clock", "Process"},
    "packages/platform/tls_native": {"Net", "Clock", "Fs", "Process", "Random", "Scheduler"},
    "packages/terminal": {"Fs"},
}

ALLOWED_WORKSPACE_GRANTS: dict[tuple[str, ...], set[str]] = {
    ("http", "schedule"): {"Clock"},
    ("http", "tls"): {"Fs"},
    ("http", "tls.io"): {"Fs", "Net"},
}

ALLOWED_WORKSPACE_MEMBERS = ["apps/*", "packages/**", "tools/dto-gen"]

KNOWN_CAPS = {"Clock", "Env", "Fs", "Net", "Process", "Random", "Scheduler", "Stdio", "Tty", "Db"}
CRYPTO_PACKAGES = {"tls", "tls.io", "jwt", "bls", "secp256k1"}
ALLOWED_C_SHIMS = {"spawn.c", "safe_open.c", "tls_native.c", "dns_native.c", "sodium_ed25519.c"}
FFI_ALLOWED_NON_PLATFORM = {"packages/lifecycle/trust_crypto"}

# --- Load package manifests and package.lock ---------------------------------

manifest_paths = sorted(
    [p for base in ("apps", "packages") for p in (root / base).rglob("package.blood")]
    + ([root / "tools/dto-gen/package.blood"] if (root / "tools/dto-gen/package.blood").is_file() else [])
)
if not manifest_paths:
    print("check-graph: no package.blood found", file=sys.stderr)
    raise SystemExit(1)

packages: dict[str, dict[str, object]] = {}
by_dir: dict[str, dict[str, object]] = {}
for path in manifest_paths:
    pkg = parse_manifest(path)
    if pkg is None:
        continue
    name = str(pkg["name"])
    if name in packages:
        fail(
            f"{path.relative_to(root)}: duplicate name '{name}' "
            f"(already in {packages[name]['dir']})"
        )
        continue
    packages[name] = pkg
    by_dir[str(pkg["dir"])] = pkg

lock_path = root / "package.lock"
external = parse_lock(lock_path) if lock_path.is_file() else {}

for app_dir in sorted(EXPECTED_APPS):
    if app_dir not in by_dir:
        fail(f"missing app: {app_dir}/package.blood")

# --- Per-package matrix, caps, ffi and dependency checks ---------------------

for name, pkg in sorted(packages.items()):
    rel = str(pkg["dir"])
    display = f"{rel} ({name})"
    if rel not in ALLOWED_DEPS:
        fail(f"{display} is not in the §5.2 permissions matrix")
        allowed: set[str] = set()
    else:
        allowed = ALLOWED_DEPS[rel]

    caps = pkg["caps"]
    assert isinstance(caps, set)
    unknown_caps = caps - KNOWN_CAPS
    if unknown_caps:
        fail(f"{display} declares unknown caps: {sorted(unknown_caps)}")
    ceiling = CAP_CEILING.get(rel, set())
    if not caps <= ceiling:
        fail(f"{display} caps {sorted(caps)} exceed the ceiling {sorted(ceiling)}")
    if rel not in CAP_CEILING and len(caps) != 0:
        fail(f"{display} is a pure package and must declare caps: []")
    test_caps = pkg["test_caps"]
    assert isinstance(test_caps, set)
    unknown_test = test_caps - KNOWN_CAPS
    if unknown_test:
        fail(f"{display} declares unknown test_caps: {sorted(unknown_test)}")
    test_ceiling = TEST_CAP_CEILING.get(rel, ceiling)
    if not test_caps <= test_ceiling:
        fail(f"{display} test_caps {sorted(test_caps)} exceed the ceiling {sorted(test_ceiling)}")

    # ffi declarations are reserved to packages/platform/* and trust_crypto (libsodium).
    declared_ffi_symbols: set[str] = set()
    declared_c_shims: set[str] = set()
    ffi_value = pkg["ffi"]
    if ffi_value is not None:
        if not (rel.startswith("packages/platform/") or rel in FFI_ALLOWED_NON_PLATFORM):
            fail(f"{display} declares ffi outside packages/platform/* or trust_crypto")
        raw_ffi = ffi_value[1] if isinstance(ffi_value, tuple) else ""
        symbols_match = re.search(r"\bsymbols\s*:\s*\[([^\]]*)\]", raw_ffi, re.S)
        if symbols_match is None:
            fail(f"{display} declares ffi without an explicit `symbols` list")
        else:
            declared_ffi_symbols = set(re.findall(r'"([^"]+)"', symbols_match.group(1)))
            if not declared_ffi_symbols:
                fail(f"{display} declares ffi without an explicit `symbols` list")
        c_sources = re.search(r"\bc_sources\s*:\s*\[([^\]]*)\]", raw_ffi, re.S)
        if c_sources is not None:
            shims = re.findall(r'"([^"]+)"', c_sources.group(1))
            declared_c_shims = set(shims)
            for shim in shims:
                if shim not in ALLOWED_C_SHIMS:
                    fail(f"{display} declares disallowed C shim '{shim}' (only {sorted(ALLOWED_C_SHIMS)})")

    pkg["declared_ffi_symbols"] = declared_ffi_symbols
    pkg["declared_c_shims"] = declared_c_shims

    for dep_key, dep_list in (("deps", pkg["deps"]), ("test_deps", pkg["test_deps"])):
        assert isinstance(dep_list, list)
        for dep in dep_list:
            dep_name = str(dep["name"])
            if not dep_name:
                fail(f"{display} declares a Dep without a name in {dep_key}")
                continue
            is_external = dep_name not in packages
            is_external_test_only = (
                is_external and dep_name in external and bool(external[dep_name]["test_only"])
            )
            if is_external_test_only:
                if dep_key == "deps":
                    fail(f"{display} depends on test-only provider '{dep_name}' in production")
            elif dep_key == "deps":
                if dep_name not in allowed:
                    fail(
                        f"{display} depends on '{dep_name}' "
                        "outside the §5.2 allowed dependencies"
                    )
            else:
                if dep_name not in allowed and dep_name not in EXTRA_TEST_DEPS.get(rel, set()):
                    fail(
                        f"{display} declares test_dep '{dep_name}' "
                        "outside the §5.2 allowed dependencies"
                    )
            if is_external and dep_name not in external:
                fail(f"{display} depends on unknown package '{dep_name}'")
                continue
            if dep_name == "http" and not rel.startswith("packages/runtime/gateway"):
                fail(
                    f"{display} depends on http: "
                    "pkg/http is only allowed in packages/runtime/gateway*"
                )
            if dep_name == "http" and dep.get("allow_ffi") is True:
                fail(f"{display} uses allow_ffi on pkg/http")
            if dep_name in CRYPTO_PACKAGES:
                fail(f"{display} depends on unaudited crypto '{dep_name}'")
            dep_caps = dep.get("caps")
            if dep_caps is None:
                dep_caps = set()
            assert isinstance(dep_caps, set)
            unknown_dep_caps = dep_caps - KNOWN_CAPS
            if unknown_dep_caps:
                fail(
                    f"{display} grants unknown caps {sorted(unknown_dep_caps)} "
                    f"to '{dep_name}'"
                )
            target = packages.get(dep_name)
            target_has_ffi = target is not None and target.get("ffi") is not None
            if target is not None:
                target_caps = target["caps"]
                assert isinstance(target_caps, set)
                if not dep_caps <= target_caps:
                    fail(
                        f"{display} grants caps {sorted(dep_caps)} to '{dep_name}' above the ceiling "
                        f"{sorted(target_caps)}"
                    )
                if target_has_ffi and dep_key == "deps" and not (
                    str(target["dir"]).startswith("packages/platform/")
                    or str(target["dir"]) in FFI_ALLOWED_NON_PLATFORM
                ):
                    fail(f"{display} uses ffi provider '{dep_name}' outside packages/platform/* or trust_crypto")
            elif dep_name in external:
                lock_caps = external[dep_name]["caps"]
                assert isinstance(lock_caps, set)
                if not dep_caps <= lock_caps:
                    fail(
                        f"{display} grants caps {sorted(dep_caps)} to '{dep_name}' above the lock "
                        f"{sorted(lock_caps)}"
                    )
            if is_external_test_only:
                if dep.get("allow_ffi") is True:
                    fail(f"{display} uses allow_ffi on test-only provider '{dep_name}'")
                continue
            if dep.get("allow_ffi") is True:
                gateway_tls_exception = rel == "packages/runtime/gateway_fetch" and dep_name in {"tls_native", "dns_native"}
                host_fs_storage_exception = rel == "packages/lifecycle/host_fs" and dep_name == "storage"
                if not (rel.startswith("apps/") or rel.startswith("packages/platform/") or gateway_tls_exception or host_fs_storage_exception):
                    fail(f"{display} uses allow_ffi on '{dep_name}' outside apps/platform")
                if target is None or target.get("ffi") is None:
                    fail(
                        f"{display} uses allow_ffi on '{dep_name}', "
                        "which does not declare ffi in packages/platform/* or trust_crypto"
                    )
                elif not (
                    str(target["dir"]).startswith("packages/platform/")
                    or str(target["dir"]) in FFI_ALLOWED_NON_PLATFORM
                ):
                    fail(f"{display} uses allow_ffi on '{dep_name}' outside packages/platform/* or trust_crypto")
            elif dep_key == "deps" and target is not None and target.get("ffi") is not None:
                fail(f"{display} depends on ffi provider '{dep_name}' without allow_ffi: true")

# --- Internal dependency graph, cycles, crypto reachability, recover --------

adjacency: dict[str, set[str]] = {}
for name, pkg in packages.items():
    deps = pkg["deps"]
    assert isinstance(deps, list)
    adjacency[name] = {str(d["name"]) for d in deps if str(d["name"])}


def reachable_crypto(start: str) -> tuple[bool, bool]:
    """Returns (crypto_without_http_exception, crypto_via_gateway_http)."""
    bad = False
    via_http = False
    seen: set[tuple[str, bool]] = set()
    stack: list[tuple[str, bool]] = [(start, False)]
    while stack:
        node, used_exception = stack.pop()
        if (node, used_exception) in seen:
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
                if dep == "http" and node in packages and str(packages[node]["dir"]).startswith(
                    "packages/runtime/gateway"
                ):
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
            fail(f"Blood dependency cycle: {cycle}")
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
        fail(
            f"{pkg['dir']} ({name}) reaches unaudited crypto transitively "
            "(outside the gateway->http exception)"
        )

# Recover must know only recover_reader and nothing transitively beyond it.
recover = packages.get("recover")
if recover is not None:
    recover_deps = {str(d["name"]) for d in recover["deps"]}
    if recover_deps - {"recover_reader"}:
        fail(
            "apps/recover must depend only on recover_reader; "
            f"found {sorted(recover_deps)}"
        )
    recover_test_deps = {str(d["name"]) for d in recover["test_deps"]}
    if recover_test_deps:
        fail(
            "apps/recover must not declare internal test_deps: "
            f"{sorted(recover_test_deps)}"
        )
    seen_recover: set[str] = set()
    queue = list(recover_deps)
    while queue:
        node = queue.pop()
        if node in seen_recover:
            continue
        seen_recover.add(node)
        if node not in {"recover_reader"}:
            fail(f"apps/recover reaches forbidden internal package '{node}' transitively")
        for dep in adjacency.get(node, set()):
            queue.append(dep)
    if any(node in CRYPTO_PACKAGES for node in seen_recover):
        fail("apps/recover reaches unaudited crypto")
    if "http" in seen_recover:
        fail("apps/recover reaches pkg/http")

# --- Source-level gates: std.crypto, TLS refs, extern symbols, C shims -------


def owner_package_dir(file_path: Path) -> str | None:
    cur = file_path.parent
    while cur != root and cur != cur.parent:
        rel_cur = cur.relative_to(root).as_posix()
        if rel_cur in by_dir:
            return rel_cur
        cur = cur.parent
    return None


def extract_extern_symbols(raw_text: str) -> list[str]:
    stripped = strip_comments(raw_text)
    symbols: list[str] = []
    for m in re.finditer(r"\bextern\s+service\s+[A-Za-z_][A-Za-z0-9_]*\s*\{", stripped):
        open_idx = stripped.find("{", m.start())
        close_idx = find_matching(stripped, open_idx, "{", "}")
        if close_idx < 0:
            fail("unclosed extern service block")
            continue
        body = stripped[open_idx + 1 : close_idx]
        for fn_m in re.finditer(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(", body):
            fn_name = fn_m.group(1)
            semi_idx = body.find(";", fn_m.end())
            if semi_idx < 0:
                stmt = body[fn_m.end() :]
            else:
                stmt = body[fn_m.end() : semi_idx]
            alias_m = re.search(r'=\s*"([^"]+)"', stmt)
            symbols.append(alias_m.group(1) if alias_m is not None else fn_name)
    return symbols


source_files = sorted(
    [p for base in ("apps", "packages") for p in (root / base).rglob("*.blood")]
    + ([p for p in (root / "tools/dto-gen").rglob("*.blood")] if (root / "tools/dto-gen").exists() else [])
)
for src in source_files:
    rel = src.relative_to(root).as_posix()
    try:
        text = src.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        fail(f"{rel}: Blood source is not valid UTF-8")
        continue
    for lineno, line in enumerate(text.splitlines(), 1):
        code = strip_comment(line)
        if "std.crypto" in code:
            fail(
                f"{rel}:{lineno} references std.crypto (banned across the graph; "
                "use packages/lifecycle/trust_crypto with libsodium)"
            )
        if re.search(r"http\.Tls|\btls\.|TlsTransport", code):
            fail(f"{rel}:{lineno} references unaudited TLS (http.Tls, tls., or TlsTransport)")
    extern_syms = extract_extern_symbols(text)
    if extern_syms:
        owner_dir = owner_package_dir(src)
        if owner_dir is None:
            fail(f"{rel} declares extern symbols outside a known package")
        else:
            owner_pkg = by_dir[owner_dir]
            if not (owner_dir.startswith("packages/platform/") or owner_dir in FFI_ALLOWED_NON_PLATFORM):
                fail(f"{rel} declares extern service outside packages/platform/* or trust_crypto")
            if owner_pkg.get("ffi") is None:
                fail(f"{rel} declares extern service without an `ffi` block in {owner_dir}/package.blood")
            declared = owner_pkg.get("declared_ffi_symbols", set())
            assert isinstance(declared, set)
            for sym in extern_syms:
                if sym not in declared:
                    fail(
                        f"{rel} declares extern symbol '{sym}' not listed in "
                        f"{owner_dir}/package.blood ffi.symbols"
                    )

# Every .c file in apps/, packages/, tools/dto-gen/ must be in ALLOWED_C_SHIMS and declared.
c_files = sorted(
    [p for base in ("apps", "packages") for p in (root / base).rglob("*.c")]
    + ([p for p in (root / "tools/dto-gen").rglob("*.c")] if (root / "tools/dto-gen").exists() else [])
)
for cpath in c_files:
    rel_c = cpath.relative_to(root).as_posix()
    cname = cpath.name
    if cname not in ALLOWED_C_SHIMS:
        fail(f"{rel_c}: C file on disk outside ALLOWED_C_SHIMS ({sorted(ALLOWED_C_SHIMS)})")
        continue
    owner_dir = owner_package_dir(cpath)
    if owner_dir is None:
        fail(f"{rel_c}: C file on disk without an owning package.blood")
        continue
    owner_pkg = by_dir[owner_dir]
    if not (owner_dir.startswith("packages/platform/") or owner_dir in FFI_ALLOWED_NON_PLATFORM):
        fail(f"{rel_c}: C file outside packages/platform/* or trust_crypto")
    declared_shims = owner_pkg.get("declared_c_shims", set())
    assert isinstance(declared_shims, set)
    if cname not in declared_shims:
        fail(f"{rel_c}: C file on disk not declared in {owner_dir}/package.blood ffi.linux.c_sources")

# --- workspace.blood audit ---------------------------------------------------

ws_path = root / "workspace.blood"
if not ws_path.is_file():
    fail("workspace.blood is missing")
else:
    ws_raw = strip_comments(ws_path.read_text(encoding="utf-8"))
    ws_m = re.search(r"\bWorkspace\s*\{", ws_raw)
    if ws_m is None:
        fail("workspace.blood: missing Workspace block")
    else:
        ws_open = ws_raw.find("{", ws_m.start())
        ws_close = find_matching(ws_raw, ws_open, "{", "}")
        if ws_close < 0:
            fail("workspace.blood: unclosed Workspace block")
        else:
            ws_fields = parse_fields(ws_raw[ws_open + 1 : ws_close], "workspace.blood")
            members_val = ws_fields.get("members")
            if members_val is None or members_val[0] != "list":
                fail("workspace.blood: field 'members' is missing or not a list")
            else:
                members = re.findall(r'"([^"]+)"', members_val[1])
                if members != ALLOWED_WORKSPACE_MEMBERS:
                    fail(
                        f"workspace.blood: members {members} diverge from expected "
                        f"{ALLOWED_WORKSPACE_MEMBERS}"
                    )
            grants_val = ws_fields.get("grants")
            if grants_val is not None:
                if grants_val[0] != "list":
                    fail("workspace.blood: field 'grants' must be a list")
                else:
                    graw = grants_val[1]
                    gi = 0
                    gn = len(graw)
                    seen_grants: set[tuple[str, ...]] = set()
                    while gi < gn:
                        while gi < gn and (graw[gi].isspace() or graw[gi] in ",;"):
                            gi += 1
                        if gi >= gn:
                            break
                        if not graw.startswith("Grant", gi) or (
                            gi + 5 < gn and (graw[gi + 5].isalnum() or graw[gi + 5] == "_")
                        ):
                            fail("workspace.blood: unexpected item in grants")
                            break
                        gj = gi + 5
                        while gj < gn and graw[gj].isspace():
                            gj += 1
                        if gj >= gn or graw[gj] != "{":
                            fail("workspace.blood: Grant without a '{' block")
                            break
                        gend = find_matching(graw, gj, "{", "}")
                        if gend < 0:
                            fail("workspace.blood: unclosed Grant")
                            break
                        gfields = parse_fields(graw[gj + 1 : gend], "workspace.blood.Grant")
                        via_val = gfields.get("via")
                        if via_val is None or via_val[0] != "list":
                            fail("workspace.blood.Grant: field 'via' is missing or not a list")
                            gi = gend + 1
                            continue
                        via = tuple(re.findall(r'"([^"]+)"', via_val[1]))
                        gcaps = parse_caps_field(gfields, "caps", f"workspace.blood.Grant({via})")
                        unknown_gcaps = gcaps - KNOWN_CAPS
                        if unknown_gcaps:
                            fail(
                                f"workspace.blood.Grant({list(via)}): unknown caps "
                                f"{sorted(unknown_gcaps)}"
                            )
                        if via in seen_grants:
                            fail(f"workspace.blood.Grant duplicate for via {list(via)}")
                        seen_grants.add(via)
                        allowed_gcaps = ALLOWED_WORKSPACE_GRANTS.get(via)
                        if allowed_gcaps is None:
                            fail(
                                f"workspace.blood.Grant not authorized for via {list(via)} "
                                f"with caps {sorted(gcaps)}"
                            )
                        elif not gcaps <= allowed_gcaps:
                            fail(
                                f"workspace.blood.Grant({list(via)}) grants caps {sorted(gcaps)} "
                                f"above the audited {sorted(allowed_gcaps)}"
                            )
                        gi = gend + 1

# --- blood map still accepts the graph (if compiler is available) ------------

if shutil.which("blood") is not None:
    result = subprocess.run(["blood", "map"], cwd=root, text=True, capture_output=True)
    if result.returncode != 0:
        tail = " ".join((result.stderr or result.stdout).splitlines()[:3])
        fail(f"blood map rejected the graph: {tail}")

if errors:
    for error in errors:
        print(f"check-graph: {error}", file=sys.stderr)
    print(f"check-graph: {len(errors)} problem(s)", file=sys.stderr)
    raise SystemExit(1)

print(f"check-graph: ok ({len(packages)} packages)")
PY
