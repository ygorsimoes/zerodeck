#!/usr/bin/env bash
# Verifies the package.lock license and origin policy (fail closed).
#
# Blood's `package.lock` has no license field (the parser rejects unknown fields
# in `LockedDep`). The reviewed license source is `package-licenses.json`
# (upstream package metadata at the pinned commit), and this script requires each lock
# entry to carry an SPDX license from the AGENTS §1 allowlist, a known URL/connection, a
# 40-hex commit, a 64-hex blake3 hash and a relative path, all matching the sidecar. Any entry
# missing, diverging, unlicensed or with a moving/wildcard ref fails.
#
# Usage: tools/check-license.sh [workspace-root]

set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$ROOT"

python3 - "$ROOT" <<'PY'
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

root = Path(sys.argv[1]).resolve()
errors: list[str] = []

ALLOWED_LICENSES = {
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "CDLA-Permissive-2.0",
}
ALLOWED_SOURCES = {
    "https://github.com/anomalyco/blood.git",
}
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
HASH_RE = re.compile(r"^blake3:[0-9a-f]{64}$")
SEMVER_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$")
TAG_REF_RE = re.compile(r"^refs/tags/v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$")


def fail(message: str) -> None:
    errors.append(message)


def strip_comment(line: str) -> str:
    in_string = False
    escaped = False
    for i, ch in enumerate(line):
        if ch == '"' and not escaped:
            in_string = not in_string
        if not in_string and ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
            return line[:i]
        escaped = (ch == "\\") and not escaped
    return line


def find_matching(text: str, open_index: int, open_ch: str, close_ch: str) -> int:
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


def parse_fields(body: str, context: str) -> dict[str, tuple[str, str]]:
    fields: dict[str, tuple[str, str]] = {}
    i = 0
    n = len(body)
    while i < n:
        while i < n and (body[i].isspace() or body[i] in ",;"):
            i += 1
        if i >= n:
            break
        if not (body[i].isalpha() or body[i] == "_"):
            fail(f"{context}: unexpected token")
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
            text_value, i = read_quoted(body, i)
            value = ("string", text_value)
        else:
            token_start = i
            while i < n and not body[i].isspace() and body[i] not in ",;]}":
                i += 1
            value = ("scalar", body[token_start:i])
        if key in fields:
            fail(f"{context}: duplicate field '{key}'")
        fields[key] = value
    return fields


def string_field(fields: dict[str, tuple[str, str]], key: str, context: str, required: bool = True) -> str:
    value = fields.get(key)
    if value is None:
        if required:
            fail(f"{context}: required field '{key}' is missing")
        return ""
    if value[0] != "string":
        fail(f"{context}: field '{key}' must be a string")
        return ""
    return value[1]


lock_path = root / "package.lock"
if not lock_path.is_file():
    print("check-license: package.lock is missing", file=sys.stderr)
    raise SystemExit(1)
lock_text = "\n".join(strip_comment(line) for line in lock_path.read_text(encoding="utf-8").splitlines())

locked: dict[str, dict[str, object]] = {}
for m in re.finditer(r"\bLockedDep\s*\{", lock_text):
    open_index = lock_text.find("{", m.start())
    close_index = find_matching(lock_text, open_index, "{", "}")
    if close_index < 0:
        fail("package.lock: unclosed LockedDep")
        continue
    fields = parse_fields(lock_text[open_index + 1 : close_index], "package.lock.LockedDep")
    name = string_field(fields, "name", "package.lock.LockedDep")
    if not name:
        continue
    context = f"package.lock.{name}"
    if name in locked:
        fail(f"{context}: duplicate dependency in lock")
        continue
    url = string_field(fields, "url", context)
    version = string_field(fields, "version", context)
    commit = string_field(fields, "commit", context)
    digest = string_field(fields, "hash", context)
    path = string_field(fields, "path", context)
    ref = string_field(fields, "ref", context, required=False)

    if url not in ALLOWED_SOURCES:
        fail(f"{context}: disallowed origin '{url}' (expected {sorted(ALLOWED_SOURCES)})")
    if not SEMVER_RE.fullmatch(version):
        fail(f"{context}: invalid version '{version}'")
    if not COMMIT_RE.fullmatch(commit):
        fail(f"{context}: commit must be 40 lowercase hex, got '{commit}'")
    if not HASH_RE.fullmatch(digest):
        fail(f"{context}: hash must be blake3:<64 hex>, got '{digest}'")
    if not path or path.startswith("/") or "\\" in path or ".." in path.split("/"):
        fail(f"{context}: invalid path '{path}'")
    if ref:
        if "*" in ref or "?" in ref or "[" in ref or not TAG_REF_RE.fullmatch(ref):
            fail(f"{context}: ref must be an exact v<SemVer> tag, got '{ref}'")
    locked[name] = {
        "name": name,
        "url": url,
        "version": version,
        "commit": commit,
        "hash": digest,
        "path": path,
    }

if not locked:
    fail("package.lock: no LockedDep dependency found")

metadata_path = root / "package-licenses.json"
if not metadata_path.is_file():
    fail("package-licenses.json is missing (required license/metadata source for the lock)")
    metadata: dict[str, object] = {}
else:
    try:
        metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        fail(f"package-licenses.json is invalid: {exc}")
        metadata = {}

if metadata:
    if metadata.get("schema") != 1:
        fail("package-licenses.json: schema must be 1")
    source = metadata.get("license_source")
    if not isinstance(source, str) or not source.strip():
        fail("package-licenses.json: license_source is required (license metadata source)")
    packages = metadata.get("packages")
    if not isinstance(packages, dict) or not packages:
        fail("package-licenses.json: packages block is missing or empty")
        packages = {}
    for name, entry in sorted(packages.items()):
        if name not in locked:
            fail(f"package-licenses.json: entry '{name}' does not exist in package.lock")
            continue
        if not isinstance(entry, dict):
            fail(f"package-licenses.json.{name}: entry must be an object")
            continue
        context = f"package-licenses.json.{name}"
        license_name = entry.get("license")
        if not isinstance(license_name, str) or not license_name:
            fail(f"{context}: missing SPDX license")
        elif license_name not in ALLOWED_LICENSES:
            fail(f"{context}: license '{license_name}' outside the allowlist {sorted(ALLOWED_LICENSES)}")
        for key in ("version", "url", "commit", "hash", "path"):
            if entry.get(key) != locked[name][key]:
                fail(
                    f"{context}: {key} '{entry.get(key)}' diverges from package.lock "
                    f"'{locked[name][key]}'"
                )
    for name in sorted(locked):
        if name not in packages:
            fail(f"package-licenses.json: missing license for dependency '{name}'")

if errors:
    for error in errors:
        print(f"check-license: {error}", file=sys.stderr)
    print(f"check-license: {len(errors)} problem(s)", file=sys.stderr)
    raise SystemExit(1)

print(f"check-license: ok ({len(locked)} locked dependencies, licenses and origins verified)")
PY
