#!/usr/bin/env python3
"""Keep every release version marker in step and rewrite local Cargo.lock entries.

Release Please owns versions, but its `simple` strategy does not know that the Rust
workspace has two lockfiles. This script is the repo-owned synchronization step:

  release-versions.py check [ROOT] [--no-manifest]
                                     validate manifests, markers and lockfiles (exit 1 on drift)
  release-versions.py sync  [ROOT]   rewrite the local crate versions inside both lockfiles

`--no-manifest` skips the `.release-please-manifest.json` comparison. A Beta commit intentionally
leaves the Stable manifest at its released version while it bumps every other marker, so the beta
gate must not require the two to agree.

Only `[[package]]` entries whose name belongs to a crate under `crates/` are rewritten, so
third-party versions and `zerodeck-fuzz` (the fuzz workspace root) never move.

The parser is deliberately tiny (no TOML dependency): it reads the simple tables these
repository files use, so the script runs on the Python 3.9 host interpreter as well as in the
pinned dev image.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

CRATES = "crates"
ROOT_LOCK = "Cargo.lock"
FUZZ_LOCK = "fuzz/Cargo.lock"
VERSION_RE = re.compile(r'^version = "([^"]*)"')
TABLE_RE = re.compile(r"^\[([^\]]+)\]$")


class Drift(Exception):
    """A file disagrees with the release version."""


def sections(path: Path) -> dict[str, dict[str, str]]:
    """Return `{table: {key: raw_value}}` for simple TOML tables."""
    tables: dict[str, dict[str, str]] = {}
    current: dict[str, str] | None = None
    for line in path.read_text().splitlines():
        stripped = line.split("#", 1)[0].strip()
        if not stripped:
            continue
        table = TABLE_RE.match(stripped)
        if table:
            current = tables.setdefault(table.group(1), {})
            continue
        if current is None or "=" not in stripped:
            continue
        key, value = stripped.split("=", 1)
        current[key.strip()] = value.strip()
    return tables


def quoted(raw: str | None) -> str | None:
    if raw is None:
        return None
    match = re.match(r'^"([^"]*)"$', raw)
    return match.group(1) if match else None


def workspace_version(root: Path) -> str:
    version = quoted(sections(root / "Cargo.toml").get("workspace.package", {}).get("version"))
    if not version:
        raise Drift("Cargo.toml has no [workspace.package].version")
    return version


def local_crate_names(root: Path) -> set[str]:
    names: set[str] = set()
    for manifest in sorted((root / CRATES).glob("*/Cargo.toml")):
        package = sections(manifest).get("package", {})
        name = quoted(package.get("name"))
        if name:
            names.add(name)
    if not names:
        raise Drift(f"no crate packages found under {CRATES}/")
    return names


PYTHON_LABELS = {"alpha": "a", "beta": "b", "rc": "rc"}


def python_version(value: str) -> str:
    """PEP 440 form of a prerelease (`0.1.8-beta.1` -> `0.1.8b1`); stable versions are unchanged."""
    match = re.fullmatch(r"(\d+\.\d+\.\d+)-(alpha|beta|rc)\.(\d+)", value)
    if not match:
        return value
    base, label, number = match.groups()
    return f"{base}{PYTHON_LABELS[label]}{number}"


def check_manifests(root: Path, version: str, *, check_manifest: bool = True) -> list[str]:
    problems: list[str] = []
    cargo = sections(root / "Cargo.toml")
    if check_manifest:
        expected = json.loads((root / ".release-please-manifest.json").read_text())
        if expected.get(".") != version:
            problems.append(
                f'.release-please-manifest.json says {expected.get(".")!r}, '
                f"Cargo.toml says {version!r}"
            )
    for name, raw in cargo.get("workspace.dependencies", {}).items():
        if "path" not in raw:
            continue
        match = re.search(r'version = "([^"]*)"', raw)
        if not match or match.group(1) != version:
            problems.append(
                f"Cargo.toml workspace dependency {name} is "
                f"{match.group(1) if match else None!r}, expected {version!r}"
            )
    pyproject = sections(root / "hosts/python/pyproject.toml").get("project", {})
    if quoted(pyproject.get("version")) != python_version(version):
        problems.append("hosts/python/pyproject.toml version disagrees with Cargo.toml")
    package = json.loads((root / "frontend/package.json").read_text())
    if package.get("version") != version:
        problems.append("frontend/package.json version disagrees with Cargo.toml")
    dockerfile = (root / "Dockerfile").read_text()
    match = re.search(r"^ARG VERSION=(\S+)$", dockerfile, re.MULTILINE)
    if not match or match.group(1) != version:
        problems.append("Dockerfile ARG VERSION disagrees with Cargo.toml")
    for manifest_path in sorted((root / CRATES).glob("*/Cargo.toml")):
        package = sections(manifest_path).get("package", {})
        if package.get("version.workspace") == "true":
            continue
        declared = package.get("version")
        if quoted(declared) != version:
            problems.append(f"{manifest_path.relative_to(root)} version is {declared!r}")
    return problems


def lock_local_versions(path: Path, names: set[str]) -> list[tuple[int, str, str]]:
    """Return (line index, name, version) for every local package block in a lockfile."""
    entries: list[tuple[int, str, str]] = []
    current: str | None = None
    for index, line in enumerate(path.read_text().splitlines()):
        name = re.match(r'^name = "([^"]*)"$', line)
        if name:
            current = name.group(1)
            continue
        version = VERSION_RE.match(line)
        if version and current:
            if current in names:
                entries.append((index, current, version.group(1)))
            current = None
    return entries


def check_locks(root: Path, version: str, names: set[str]) -> list[str]:
    problems: list[str] = []
    for relative in (ROOT_LOCK, FUZZ_LOCK):
        path = root / relative
        entries = lock_local_versions(path, names)
        if not entries:
            problems.append(f"{relative} has no local crate entries")
            continue
        for _, name, declared in entries:
            if declared != version:
                problems.append(
                    f"{relative}: local crate {name} is {declared}, expected {version}"
                )
    fuzz_version = quoted(sections(root / "fuzz/Cargo.toml").get("package", {}).get("version"))
    fuzz_lines = (root / FUZZ_LOCK).read_text().splitlines()
    for index, line in enumerate(fuzz_lines):
        if line == 'name = "zerodeck-fuzz"':
            match = VERSION_RE.match(fuzz_lines[index + 1])
            if not match or match.group(1) != fuzz_version:
                problems.append("fuzz/Cargo.lock zerodeck-fuzz version disagrees with its manifest")
            break
    return problems


def run_check(root: Path, *, check_manifest: bool = True) -> int:
    try:
        version = workspace_version(root)
        names = local_crate_names(root)
        problems = check_manifests(root, version, check_manifest=check_manifest)
        problems += check_locks(root, version, names)
    except Drift as error:
        print(f"release-versions: {error}", file=sys.stderr)
        return 1
    if problems:
        print("release-versions: version drift", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print("run `just sync-release-locks` and commit the result", file=sys.stderr)
        return 1
    print(f"release versions consistent: {version}")
    return 0


def rewrite_lock(path: Path, version: str, names: set[str]) -> bool:
    lines = path.read_text().splitlines(keepends=True)
    changed = False
    current: str | None = None
    for index, line in enumerate(lines):
        name = re.match(r'^name = "([^"]*)"$', line.rstrip("\n"))
        if name:
            current = name.group(1)
            continue
        match = VERSION_RE.match(line.rstrip("\n"))
        if match and current and current in names and match.group(1) != version:
            lines[index] = f'version = "{version}"\n'
            changed = True
        if match:
            current = None
    if changed:
        path.write_text("".join(lines))
    return changed


def run_sync(root: Path) -> int:
    version = workspace_version(root)
    names = local_crate_names(root)
    for relative in (ROOT_LOCK, FUZZ_LOCK):
        if rewrite_lock(root / relative, version, names):
            print(f"release-versions: updated {relative} to {version}")
    return 0


def main(argv: list[str]) -> int:
    args = argv[1:]
    if not args or args[0] not in ("check", "sync"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    command = args.pop(0)
    no_manifest = "--no-manifest" in args
    args = [argument for argument in args if argument != "--no-manifest"]
    root = Path(args[0] if args else ".").resolve()
    if no_manifest and command != "check":
        print("release-versions: --no-manifest is only valid with check", file=sys.stderr)
        return 2
    return run_check(root, check_manifest=not no_manifest) if command == "check" else run_sync(root)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
