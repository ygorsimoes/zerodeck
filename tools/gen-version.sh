#!/usr/bin/env bash
# Single-writer version generator for Blood package and contract versions.
#
# `VERSION` is the only declared product version. This script derives:
#   - every Blood `package.blood` `version:` field,
#   - `packages/contracts/version.blood` DECLARED_VERSION / DECLARED_PYTHON_VERSION,
#   - the independent `apps/recover/version.blood` constant (recover never depends on contracts).
#
# Usage: tools/gen-version.sh [--check] [workspace-root]
# With --check it writes nothing and exits 1 if any generated/declared Blood version is stale.

set -euo pipefail

check=0
root_arg=""
for arg in "$@"; do
  case "$arg" in
    --check) check=1 ;;
    -h|--help)
      echo "usage: tools/gen-version.sh [--check] [workspace-root]" >&2
      exit 0
      ;;
    *)
      if [ -n "$root_arg" ]; then
        echo "gen-version: unexpected argument '$arg'" >&2
        exit 2
      fi
      root_arg="$arg"
      ;;
  esac
done

script_dir="$(cd "$(dirname "$0")" && pwd)"
ROOT="${root_arg:-$(cd "$script_dir/.." && pwd)}"

python3 - "$ROOT" "$check" <<'PY'
from __future__ import annotations

import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
check = sys.argv[2] == "1"

version_path = root / "VERSION"
if not version_path.is_file():
    print(f"gen-version: VERSION is missing in {root}", file=sys.stderr)
    raise SystemExit(1)
version = version_path.read_text(encoding="utf-8").strip()
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?", version):
    print(f"gen-version: invalid VERSION: '{version}'", file=sys.stderr)
    raise SystemExit(1)

# Mirrors apps/release/version.blood (PEP 440 pre-release translation).
if "-" in version:
    base, rest = version.split("-", 1)
    if "." in rest:
        label, number = rest.split(".", 1)
        pep_label = {"alpha": "a", "beta": "b"}.get(label, label)
        python_version = f"{base}{pep_label}{number}"
    else:
        python_version = version
else:
    python_version = version

package_files: list[Path] = []
for base in ("apps", "packages", "tools/dto-gen"):
    base_path = root / base
    if not base_path.exists():
        continue
    if base == "tools/dto-gen":
        candidate = base_path / "package.blood"
        if candidate.is_file():
            package_files.append(candidate)
    else:
        package_files.extend(sorted(base_path.rglob("package.blood")))

desired: dict[Path, str] = {}
errors: list[str] = []

for path in package_files:
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(r'(?m)^(\s*version:\s*)"[^"]*"')
    updated, count = pattern.subn(rf'\1"{version}"', text, count=1)
    if count != 1:
        errors.append(f"{path.relative_to(root)}: missing top-level version field")
        continue
    desired[path] = updated

# Application sources must consume the generated constants, never declare a version of their
# own. `apps/recover/version.blood` is the single generated exception (recover is independent of
# contracts) and `*_tests.blood` fixtures may carry literal versions.
version_const = re.compile(
    r'(?m)^\s*(?:pub\s+)?const\s+[A-Za-z0-9_]*VERSION[A-Za-z0-9_]*\s*:\s*str\s*='
)
version_literal = re.compile(r'"' + re.escape(version) + r'"')
app_sources: list[Path] = []
apps_root = root / "apps"
if apps_root.exists():
    for path in sorted(apps_root.rglob("*.blood")):
        if path.name == "package.blood" or path.name.endswith("_tests.blood"):
            continue
        if path.relative_to(root).as_posix() == "apps/recover/version.blood":
            continue
        app_sources.append(path)
for path in app_sources:
    text = path.read_text(encoding="utf-8")
    code = "\n".join(line.split("//", 1)[0] for line in text.splitlines())
    rel = path.relative_to(root).as_posix()
    if version_const.search(code):
        errors.append(
            f"{rel}: declares its own version constant; import contracts.version.DECLARED_VERSION"
        )
    if version_literal.search(code):
        errors.append(
            f"{rel}: hardcodes version '{version}'; import contracts.version.DECLARED_VERSION"
        )

contracts_version = root / "packages/contracts/version.blood"
recover_version = root / "apps/recover/version.blood"
blood_present = bool(package_files) or contracts_version.exists() or recover_version.exists()

if blood_present:
    if not package_files:
        errors.append("no Blood package.blood found")
    if not contracts_version.is_file():
        errors.append("packages/contracts/version.blood missing")
    else:
        text = contracts_version.read_text(encoding="utf-8")
        start = "// x-zerodeck-version-start"
        end = "// x-zerodeck-version-end"
        block = (
            f"{start}\n"
            f'pub const DECLARED_VERSION: str = "{version}"\n'
            f'pub const DECLARED_PYTHON_VERSION: str = "{python_version}"\n'
            f"{end}"
        )
        pattern = re.compile(re.escape(start) + r".*?" + re.escape(end), re.S)
        updated, count = pattern.subn(block, text, count=1)
        if count != 1:
            errors.append("packages/contracts/version.blood: missing generated version markers")
        else:
            desired[contracts_version] = updated

    recover_expected = (
        "/// Generated by `tools/gen-version.sh` from the root `VERSION` file. Do not edit.\n"
        "namespace recover\n\n"
        f'pub const DECLARED_VERSION: str = "{version}"\n'
    )
    desired[recover_version] = recover_expected

if errors:
    for error in errors:
        print(f"gen-version: {error}", file=sys.stderr)
    raise SystemExit(1)

mismatches: list[Path] = []
for path, expected in sorted(desired.items()):
    current = path.read_text(encoding="utf-8") if path.exists() else None
    if current != expected:
        mismatches.append(path)
        if not check:
            path.parent.mkdir(parents=True, exist_ok=True)
            tmp = path.with_name(path.name + ".tmp-gen")
            tmp.write_text(expected, encoding="utf-8")
            tmp.replace(path)

if check and mismatches:
    for path in mismatches:
        print(
            f"gen-version: {path.relative_to(root)} is stale; run tools/gen-version.sh",
            file=sys.stderr,
        )
    raise SystemExit(1)

if not check and mismatches:
    print(f"gen-version: wrote {len(mismatches)} file(s) for {version}")
PY
