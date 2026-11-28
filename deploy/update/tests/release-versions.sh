#!/usr/bin/env bash
# Prove that an automated release bump keeps both Rust lockfiles in step.
#
# A Release Please bump edits manifests but not Cargo.lock (its `simple` strategy has no
# Cargo.lock updater), which made the generated release PR fail `cargo --locked`. The fixture
# simulates that bump, shows the drift check failing, runs the repo-owned sync and shows it
# passing while every third-party entry stays byte-identical.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${here}/../../.." && pwd)"
tool="${here}/release-versions.py"
python="${PYTHON:-python3}"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-release-versions.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

# The checked-in tree is already consistent.
"${python}" "${tool}" check "${repo_root}" >/dev/null

# The fixture must describe whatever version this checkout carries, not a hard-coded pair: when it
# runs on the branch a release already bumped, hard-coded values make every manifest rewrite miss.
read -r old_version new_version < <("${python}" - "${repo_root}/Cargo.toml" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
match = re.search(r'^\[workspace\.package\][\s\S]*?^version = "([0-9]+)\.([0-9]+)\.([0-9]+)"',
                  text, re.MULTILINE)
if not match:
    raise SystemExit("release-versions fixture: no plain SemVer workspace version")
major, minor, patch = (int(part) for part in match.groups())
print(f"{major}.{minor}.{patch}", f"{major}.{minor}.{patch + 1}")
PY
)
[[ -n "${old_version}" && -n "${new_version}" ]] || {
    echo "error: release-versions fixture could not derive the version pair" >&2
    exit 1
}

mkdir -p "${tmp}/work"
cp "${repo_root}/Cargo.toml" "${repo_root}/Cargo.lock" "${repo_root}/Dockerfile" \
    "${repo_root}/.release-please-manifest.json" "${tmp}/work/"
cp -a "${repo_root}/crates" "${tmp}/work/crates"
mkdir -p "${tmp}/work/fuzz" "${tmp}/work/hosts/python" "${tmp}/work/frontend"
cp "${repo_root}/fuzz/Cargo.toml" "${repo_root}/fuzz/Cargo.lock" "${tmp}/work/fuzz/"
cp "${repo_root}/hosts/python/pyproject.toml" "${tmp}/work/hosts/python/"
cp "${repo_root}/frontend/package.json" "${tmp}/work/frontend/"
cp "${repo_root}/Cargo.lock" "${tmp}/pristine.lock"

# Simulate the files Release Please edits for this checkout's next patch bump. Lockfiles are
# deliberately left stale, exactly like the generated release PR that exposed the bug.
"${python}" - "${tmp}/work" "${old_version}" "${new_version}" <<'PY'
import json
import re
import sys
from pathlib import Path

root, old, new = Path(sys.argv[1]), sys.argv[2], sys.argv[3]

manifest = root / "Cargo.toml"
text = manifest.read_text()
text = text.replace(f'version = "{old}" # x-release-please-version',
                    f'version = "{new}" # x-release-please-version', 1)
start = text.index("# x-release-please-start-version")
end = text.index("# x-release-please-end")
block = text[start:end].replace(f'"{old}"', f'"{new}"')
manifest.write_text(text[:start] + block + text[end:])

manifest_json = json.loads((root / ".release-please-manifest.json").read_text())
manifest_json["."] = new
(root / ".release-please-manifest.json").write_text(json.dumps(manifest_json, indent=2) + "\n")

pyproject = root / "hosts/python/pyproject.toml"
text = pyproject.read_text()
text, count = re.subn(rf'^(version = )"{re.escape(old)}"', rf'\1"{new}"', text, count=1, flags=re.M)
assert count == 1, "pyproject version line not found"
pyproject.write_text(text)

package = root / "frontend/package.json"
text = package.read_text()
text, count = re.subn(rf'("version": )"{re.escape(old)}"', rf'\1"{new}"', text, count=1)
assert count == 1, "frontend package version not found"
package.write_text(text)

dockerfile = root / "Dockerfile"
text = dockerfile.read_text()
text, count = re.subn(rf'^(ARG VERSION=){re.escape(old)}$', rf'\g<1>{new}', text, count=1, flags=re.M)
assert count == 1, "Dockerfile ARG VERSION not found"
dockerfile.write_text(text)
PY

# The bump without lock synchronization must be rejected, naming the stale lockfile.
if "${python}" "${tool}" check "${tmp}/work" >"${tmp}/stale.log" 2>&1; then
    echo "error: a stale lockfile passed the release version check" >&2
    exit 1
fi
grep -q "Cargo.lock: local crate zerodeck-core is ${old_version}, expected ${new_version}" \
    "${tmp}/stale.log" || {
    echo "error: stale lock failure did not name the local crate" >&2
    cat "${tmp}/stale.log" >&2
    exit 1
}

# Synchronizing rewrites only local crate versions.
"${python}" "${tool}" sync "${tmp}/work" >/dev/null
"${python}" "${tool}" check "${tmp}/work" >/dev/null

"${python}" - "${tmp}/work/Cargo.lock" "${tmp}/pristine.lock" "${old_version}" "${new_version}" <<'PY'
import re
import sys
from pathlib import Path

synced = Path(sys.argv[1]).read_text()
pristine = Path(sys.argv[2]).read_text()
old, new = sys.argv[3:5]
local = set()
for manifest in Path(sys.argv[1]).parent.joinpath("crates").glob("*/Cargo.toml"):
    text = manifest.read_text()
    match = re.search(r'^name = "([^"]+)"$', text, re.MULTILINE)
    if match:
        local.add(match.group(1))
assert local, "no local crate names found"
reverted = synced
for name in local:
    reverted = re.sub(
        rf'(name = "{re.escape(name)}"\nversion = )"{re.escape(new)}"',
        rf'\1"{old}"',
        reverted,
    )
if reverted != pristine:
    raise SystemExit("sync changed more than local crate versions")
fuzz = Path(sys.argv[1]).parent.joinpath("fuzz/Cargo.lock").read_text()
assert re.search(r'name = "zerodeck-fuzz"\nversion = "0\.0\.0"', fuzz), "fuzz root version moved"
print("lock sync touched only local crate versions")
PY

# The drift guard also runs against the checked-in tree.
"${python}" "${tool}" check "${repo_root}" >/dev/null
echo "release version fixture passed"
