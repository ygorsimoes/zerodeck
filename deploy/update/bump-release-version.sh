#!/usr/bin/env bash
# Set one prerelease version across every release marker and synchronize both Rust lockfiles.
#
#   bump-release-version.sh <root> <X.Y.Z-beta.N>
#
# Release Please owns Stable versions. A Beta is a separate build (the daemon embeds
# `CARGO_PKG_VERSION` and the archives must match their tag), so the beta commit carries the
# prerelease version in `Cargo.toml`, the workspace dependencies, `frontend/package.json`,
# `hosts/python/pyproject.toml` (PEP 440 form) and the `Dockerfile`, and `Cargo.lock` /
# `fuzz/Cargo.lock` are re-synchronized afterwards.
set -euo pipefail

[[ $# -eq 2 ]] || {
    echo "usage: bump-release-version.sh <root> <X.Y.Z-(alpha|beta|rc).N>" >&2
    exit 2
}
root="$1"
version="$2"
[[ "${version}" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-(alpha|beta|rc)\.[1-9][0-9]*$ ]] || {
    echo "bump-release-version: expected a prerelease like 0.1.8-beta.1, got '${version}'" >&2
    exit 2
}
[[ -f "${root}/Cargo.toml" && -f "${root}/Dockerfile" ]] || {
    echo "bump-release-version: ${root} is not a ZeroDeck checkout" >&2
    exit 2
}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

python3 - "${root}" "${version}" <<'PY'
import json
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
version = sys.argv[2]


def python_version(value: str) -> str:
    """PEP 440 form of the prerelease label (packaging has no dependency here)."""
    match = re.fullmatch(r"(\d+\.\d+\.\d+)-(alpha|beta|rc)\.(\d+)", value)
    if not match:
        raise SystemExit(f"bump-release-version: cannot normalize {value!r}")
    base, label, number = match.groups()
    labels = {"alpha": "a", "beta": "b", "rc": "rc"}
    return f"{base}{labels[label]}{number}"


def replace_once(path: Path, pattern: str, replacement: str) -> None:
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(pattern, replacement, text, count=1, flags=re.MULTILINE)
    if count != 1:
        raise SystemExit(f"bump-release-version: cannot update {path}: {pattern!r}")
    path.write_text(updated, encoding="utf-8")


cargo = root / "Cargo.toml"
replace_once(
    cargo,
    r'^(version = )"[^"]+"( # x-release-please-version)$',
    rf'\1"{version}"\2',
)
# Both the `# x-release-please-start-version` block and every local workspace dependency must move
# together or `cargo --locked` and `release-versions.py check` disagree.
text = cargo.read_text(encoding="utf-8")
start = text.index("# x-release-please-start-version")
end = text.index("# x-release-please-end", start)
block = re.sub(r'(zerodeck-[\w-]+ = \{ version = )"[^"]+"', rf'\1"{version}"', text[start:end])
cargo.write_text(text[:start] + block + text[end:], encoding="utf-8")

replace_once(
    root / "Dockerfile",
    r'^(ARG VERSION=)\S+$',
    rf'\g<1>{version}',
)

pyproject = root / "hosts/python/pyproject.toml"
replace_once(
    pyproject,
    r'^(\[project\][\s\S]*?^version = )"[^"]+"',
    lambda match: f'{match.group(1)}"{python_version(version)}"',
)

package = root / "frontend/package.json"
document = json.loads(package.read_text(encoding="utf-8"))
document["version"] = version
package.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
PY

python3 "${here}/tests/release-versions.py" sync "${root}"
# The Stable manifest is deliberately untouched: a Beta must never advance Release Please.
python3 "${here}/tests/release-versions.py" check --no-manifest "${root}"
echo "bump-release-version: ${root} now declares ${version}"
