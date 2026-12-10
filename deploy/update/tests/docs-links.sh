#!/usr/bin/env bash
# Documentation link checker: valid fixtures pass, broken paths and anchors fail, and the repository
# docs stay internally consistent.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
checker="${repo_root}/deploy/update/tests/docs-links.py"
python="${PYTHON:-python3}"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-docs-links.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT

fixture="${tmp}/valid"
mkdir -p "${fixture}/docs" "${fixture}/assets"
cat >"${fixture}/README.md" <<'EOF'
# Fixture

[Install](docs/guide.md#install) and [assets](assets/logo.svg).

![mark](assets/logo.svg)

[external](https://example.com/missing) and [anchor](#fixture).
EOF
cat >"${fixture}/docs/guide.md" <<'EOF'
# Guide

## Install

[Back](../README.md)
EOF
: >"${fixture}/assets/logo.svg"
# CI mounts the cargo cache inside the checkout; registry READMEs must never be scanned.
mkdir -p "${fixture}/.ci-cache/cargo-home/registry"
printf '\n[Not repository docs](missing.md)\n' >"${fixture}/.ci-cache/cargo-home/registry/README.md"

"${python}" "${checker}" check "${fixture}" --require README.md --require docs/guide.md

expect_failure() {
    local label="$1"
    shift
    if "$@" >"${tmp}/${label}.log" 2>&1; then
        echo "error: ${label} unexpectedly passed" >&2
        cat "${tmp}/${label}.log" >&2
        exit 1
    fi
}

broken="${tmp}/broken"
cp -R "${fixture}" "${broken}"
printf '\n[Missing](docs/missing.md)\n' >>"${broken}/README.md"
expect_failure broken-path "${python}" "${checker}" check "${broken}"
grep -q 'docs/missing.md' "${tmp}/broken-path.log"

anchor="${tmp}/anchor"
cp -R "${fixture}" "${anchor}"
printf '\n[Missing heading](docs/guide.md#uninstall)\n' >>"${anchor}/README.md"
expect_failure broken-anchor "${python}" "${checker}" check "${anchor}"
grep -q 'broken anchor' "${tmp}/broken-anchor.log"

required="${tmp}/required"
cp -R "${fixture}" "${required}"
expect_failure missing-required "${python}" "${checker}" check "${required}" \
    --require docs/steamdeck.md

"${python}" "${checker}" check "${repo_root}" --require README.md --require docs/README.md \
    --require docs/guides/steamdeck.md

echo "documentation link test passed"
