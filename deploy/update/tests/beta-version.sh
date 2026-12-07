#!/usr/bin/env bash
# A Beta is a distinct build: the prerelease version must live in every release marker (the daemon
# embeds `CARGO_PKG_VERSION` and the archive tag must match), while the Stable Release Please
# manifest stays at the released version. Prove the bump + lockfile synchronization end to end.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${here}/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-beta-version.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

work="${tmp}/work"
mkdir -p "${work}/fuzz" "${work}/hosts/python" "${work}/frontend"
cp "${repo_root}/Cargo.toml" "${repo_root}/Cargo.lock" "${repo_root}/Dockerfile" \
    "${repo_root}/.release-please-manifest.json" "${work}/"
cp "${repo_root}/fuzz/Cargo.toml" "${repo_root}/fuzz/Cargo.lock" "${work}/fuzz/"
cp "${repo_root}/hosts/python/pyproject.toml" "${work}/hosts/python/"
cp "${repo_root}/frontend/package.json" "${work}/frontend/"
cp -a "${repo_root}/crates" "${work}/crates"

bump() {
    bash "${repo_root}/deploy/update/bump-release-version.sh" "$@"
}

stable_manifest="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["."])' \
    "${work}/.release-please-manifest.json")"

for bad in 1.2.3 1.2.3-alpha 1.2.3-beta.0 v1.2.3-beta.1; do
    if bump "${work}" "${bad}" >"${tmp}/reject.log" 2>&1; then
        echo "beta version: accepted invalid version ${bad}" >&2
        exit 1
    fi
done
grep -q "expected a prerelease" "${tmp}/reject.log"

bump "${work}" 1.2.3-beta.1 >"${tmp}/bump.log"

grep -q '^version = "1.2.3-beta.1" # x-release-please-version$' "${work}/Cargo.toml" || {
    echo "beta version: workspace version was not bumped" >&2
    exit 1
}
if grep -E '^zerodeck-[a-z-]+ = \{ version = "' "${work}/Cargo.toml" | grep -qv '1\.2\.3-beta\.1'; then
    echo "beta version: a workspace dependency stayed on the old version" >&2
    exit 1
fi
grep -q '^ARG VERSION=1.2.3-beta.1$' "${work}/Dockerfile" || {
    echo "beta version: Dockerfile ARG VERSION was not bumped" >&2
    exit 1
}
grep -q '^version = "1.2.3b1"$' "${work}/hosts/python/pyproject.toml" || {
    echo "beta version: pyproject version is not the PEP 440 form" >&2
    exit 1
}
python3 - "${work}/frontend/package.json" <<'PY'
import json
import sys

version = json.load(open(sys.argv[1], encoding="utf-8"))["version"]
assert version == "1.2.3-beta.1", version
PY
for lock in "${work}/Cargo.lock" "${work}/fuzz/Cargo.lock"; do
    python3 - "${lock}" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
versions = re.findall(r'name = "(zerodeck-(?!fuzz)[\w-]+)"\nversion = "([^"]+)"', text)
if not versions:
    raise SystemExit(f"no local crates in {sys.argv[1]}")
bad = sorted({version for _, version in versions if version != "1.2.3-beta.1"})
if bad:
    raise SystemExit(f"{sys.argv[1]} kept {bad}")
PY
done
[[ "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["."])' \
    "${work}/.release-please-manifest.json")" == "${stable_manifest}" ]] || {
    echo "beta version: the Stable Release Please manifest moved" >&2
    exit 1
}

# Every marker agrees, but the manifest still names the released Stable: `check` without the flag
# must report that drift, and the beta path must pass with it.
if python3 "${here}/release-versions.py" check "${work}" >"${tmp}/manifest-drift.log" 2>&1; then
    echo "beta version: check accepted a manifest that still names the Stable release" >&2
    exit 1
fi
grep -q "release-please-manifest.json" "${tmp}/manifest-drift.log"
python3 "${here}/release-versions.py" check --no-manifest "${work}" >/dev/null

echo "beta version tests passed"
