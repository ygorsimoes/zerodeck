#!/usr/bin/env bash
# A release is a distinct build: the version must live in every release marker (the daemon
# embeds `CARGO_PKG_VERSION` and the archive tag must match) and both lockfiles must move
# together. Stable and prerelease versions share the same path.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${here}/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-release-version.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

new_work() {
    local work="$1"
    mkdir -p "${work}/fuzz" "${work}/hosts/python" "${work}/frontend"
    cp "${repo_root}/Cargo.toml" "${repo_root}/Cargo.lock" "${repo_root}/Dockerfile" "${work}/"
    cp "${repo_root}/fuzz/Cargo.toml" "${repo_root}/fuzz/Cargo.lock" "${work}/fuzz/"
    cp "${repo_root}/hosts/python/pyproject.toml" "${work}/hosts/python/"
    cp "${repo_root}/frontend/package.json" "${work}/frontend/"
    cp -a "${repo_root}/crates" "${work}/crates"
}

bump() {
    cargo run --quiet --manifest-path "${repo_root}/Cargo.toml" --locked -p zerodeck-release -- \
        --root "$1" bump-version --version "$2"
}

for bad in 1.2 1.2.3-alpha 1.2.3-beta.0 v1.2.3-beta.1 1.2.3.4; do
    work="${tmp}/bad-${bad//[^a-zA-Z0-9]/_}"
    new_work "${work}"
    if bump "${work}" "${bad}" >"${tmp}/reject.log" 2>&1; then
        echo "release version: accepted invalid version ${bad}" >&2
        exit 1
    fi
done
grep -q "expected a SemVer" "${tmp}/reject.log"

assert_version() {
    local work="$1" version="$2" python_version="$3"
    grep -q "^version = \"${version}\" # x-zerodeck-version$" "${work}/Cargo.toml" || {
        echo "release version: workspace version was not bumped to ${version}" >&2
        exit 1
    }
    if grep -E '^zerodeck-[a-z-]+ = \{ version = "' "${work}/Cargo.toml" | grep -qv "${version}"; then
        echo "release version: a workspace dependency stayed on the old version" >&2
        exit 1
    fi
    grep -q "^ARG VERSION=${version}$" "${work}/Dockerfile" || {
        echo "release version: Dockerfile ARG VERSION was not bumped" >&2
        exit 1
    }
    grep -q "^version = \"${python_version}\"$" "${work}/hosts/python/pyproject.toml" || {
        echo "release version: pyproject version is not the PEP 440 form" >&2
        exit 1
    }
    python3 - "${work}/frontend/package.json" "${version}" <<'PY'
import json
import sys

version = json.load(open(sys.argv[1], encoding="utf-8"))["version"]
assert version == sys.argv[2], version
PY
    for lock in "${work}/Cargo.lock" "${work}/fuzz/Cargo.lock"; do
        python3 - "${lock}" "${version}" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
versions = re.findall(r'name = "(zerodeck-(?!fuzz)[\w-]+)"\nversion = "([^"]+)"', text)
if not versions:
    raise SystemExit(f"no local crates in {sys.argv[1]}")
bad = sorted({value for _, value in versions if value != sys.argv[2]})
if bad:
    raise SystemExit(f"{sys.argv[1]} kept {bad}")
PY
    done
    cargo run --quiet --manifest-path "${repo_root}/Cargo.toml" --locked -p zerodeck-release -- --root "${work}" versions check >/dev/null
}

stable_work="${tmp}/stable"
new_work "${stable_work}"
bump "${stable_work}" 1.2.3 >"${tmp}/stable.log"
assert_version "${stable_work}" 1.2.3 1.2.3

beta_work="${tmp}/beta"
new_work "${beta_work}"
bump "${beta_work}" 1.2.4-beta.1 >"${tmp}/beta.log"
assert_version "${beta_work}" 1.2.4-beta.1 1.2.4b1

echo "release version tests passed"
