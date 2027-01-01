# ZeroDeck task runner. Run `just` to list recipes.
#
# Docker is the default: each recipe below runs inside the pinned `dev` container (see compose.yaml
# and the `dev` stage in the Dockerfile) or, for Blood-only checks, the pinned Blood dev image
# (see tools/blood/Dockerfile). To run on this machine's own toolchain instead, set
# ZERODECK_NATIVE=1 (e.g. `ZERODECK_NATIVE=1 just check`).
#
# Each public recipe forwards to a private `_recipe` that holds the actual commands, so the logic is
# written once and runs identically in the container, natively, and in CI.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Container process ownership matches the invoking host user, so files written into the checkout
# keep their owner. Host identity is never used for the image's `dev` user when it is root: build
# arguments clamp 0 to 1000:1000 (the Dockerfiles also refuse DEV_UID/DEV_GID=0 defensively).
host_uid := `id -u`
host_gid := `id -g`
export DEV_UID := host_uid
export DEV_GID := host_gid
build_uid := if host_uid == "0" { "1000" } else { host_uid }
build_gid := if host_gid == "0" { "1000" } else { host_gid }
export ZERODECK_BUILD_UID := build_uid
export ZERODECK_BUILD_GID := build_gid

# `true` when recipes must run here: opted in, or already inside the dev container.
native := if env("ZERODECK_NATIVE", "") =~ '^(1|true|yes)$' { "true" } else if env("ZERODECK_IN_CONTAINER", "") != "" { "true" } else { "false" }

# Prefix that runs a command in the dev container (`-T` without a terminal, as in CI).
dev := if native == "true" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) dev" }

# Website recipes also pass the optional benchmark results JSON path into the dev container.
dev_web := if native == "true" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) -e ZERODECK_BENCH_RESULTS dev" }

# Prefix that runs a command in the root `privileged-test` container (`-T` without a terminal, as
# in CI). Root-only suites always use Docker outside a container, even with ZERODECK_NATIVE=1.
prv := if env("ZERODECK_IN_CONTAINER", "") != "" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) privileged-test" }

# Pinned Blood toolchain version from `tools/blood/toolchain.env` (single source of truth).
blood_version := `sed -n 's/^BLOOD_VERSION=//p' tools/blood/toolchain.env | head -n1`

# Prefix that runs a Blood command in the pinned Blood dev image (`tools/blood/Dockerfile`).
# The image has no `just`, so the wrapper calls `docker run` directly. Inside the dev container
# (`ZERODECK_IN_CONTAINER=1`) or with ZERODECK_NATIVE=1 the local Blood toolchain is used.
blood_image := env("ZERODECK_BLOOD_IMAGE", "zerodeck-blood-dev:" + blood_version)
# The wrapper creates the host cache directory (owned by the invoking user) before Docker binds
# it; otherwise Docker creates a missing bind source as root and Blood rejects it for `--user`.
blood := if native == "true" { "" } else { "bash -c 'mkdir -p \"$0\" && exec docker run --rm --user \"${DEV_UID}:${DEV_GID}\" -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e GH_TOKEN -e GITHUB_TOKEN -e GITHUB_REPOSITORY -e GITHUB_API_URL -e IMMUTABLE_RELEASES_CONFIRMED -e ZERODECK_API_BASE -e ZERODECK_UPLOAD_BASE -e ZERODECK_PREVIEW_PUBLIC_KEY -e GH_BIN -e ZERODECK_LIFECYCLE_MANUAL -e ZERODECK_LIFECYCLE_MANAGED -e ZERODECK_LIFECYCLE_MANUAL_SHA256 -e ZERODECK_LIFECYCLE_MANAGED_SHA256 -e ZERODECK_LIFECYCLE_PROFILE -e ZERODECK_LIFECYCLE_TAG -e ZERODECK_LIFECYCLE_RESULT_DIR -e ZERODECK_LIFECYCLE_ALLOW_NON_X86_64 -v \"$PWD:/workspace\" -v \"${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood\" -w /workspace " + blood_image + " \"$@\"' \"${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}\"" }

# Python versions the worker host supports: 3.10 is the `requires-python` floor; the rest cover
# SteamOS and newer hosts.
python_versions := "3.10 3.11 3.12 3.13"

# Third-party CI/build images are digest-pinned (`just _toolchain-sync` enforces the format and the
# Debian digest shared with Dockerfile). Keep in step with the Dockerfile base images.
debian_bookworm_slim_image := "debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c"
actionlint_image := "rhysd/actionlint:1.7.12@sha256:b1934ee5f1c509618f2508e6eb47ee0d3520686341fec936f3b79331f9315667"
zizmor_image := "ghcr.io/zizmorcore/zizmor:1.33.1@sha256:ecd3ffe6158de1322e05a044ed43749bee12b1dccb7e1a7859bc6ac4b2a1c516"
hadolint_image := "hadolint/hadolint:v2.15.1@sha256:32dac94127fd60b7b7e3fbfc65e1383b9b5e25c9bfd7b8536de7a539fe68a12d"
shellcheck_image := "koalaman/shellcheck:v0.10.0@sha256:2097951f02e735b613f4a34de20c40f937a6c8f18ecb170612c88c34517221fb"
python_3_10_image := "python:3.10-slim-bookworm@sha256:5be5aaecb962a41567bc8041f1e9e3432cb085b037fe057f9a562630b2e4b370"
python_3_11_image := "python:3.11-slim-bookworm@sha256:239247b4474bd06f64928957080b8b3f0e6b889288c1d1c9cbe77ad489628254"
python_3_12_image := "python:3.12-slim-bookworm@sha256:632b142d1919e68b62ff253ce73cec78dc0ea7ae7809f096f50e36311ac3d0b2"
python_3_13_image := "python:3.13-slim-bookworm@sha256:e7eb637a371cde6969075753238611dfda78dc9eeea4b5790708ebf4f1addee7"

[private]
default:
    @just --list --unsorted

# ─── Contributor workflow ────────────────────────────────────────────────────────────────────────

# Show the pinned Blood toolchain version, digests, commit and image tag
[group('dev')]
blood-pin *args: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release pin show {{ args }}

# Verify every Blood toolchain pin consumer matches tools/blood/toolchain.env
[group('ci')]
blood-pin-check: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release pin check

# Upgrade the pinned Blood toolchain (rewrites the pin, workspace.blood and prose allowlist)
[group('dev')]
[positional-arguments]
blood-upgrade version *args: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release pin upgrade "{{ version }}" {{ args }}

# Build the pinned dev and Blood images and install workspace dependencies (run once per toolchain change)
[group('dev')]
setup:
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    {{ if native == "true" { "true" } else { "docker compose build dev" } }}
    {{ if native == "true" { "true" } else { "docker build --build-arg DEV_UID=\"${ZERODECK_BUILD_UID}\" --build-arg DEV_GID=\"${ZERODECK_BUILD_GID}\" -t " + blood_image + " -f tools/blood/Dockerfile tools/blood" } }}
    {{ dev }} just _deps

# Core checks before a PR: Blood checks/tests/builds, policy tools, docs links, Python, frontend, website and release checks
[group('dev')]
check:
    {{ dev }} just _check

# Show grouped environment diagnostics (same as ./scripts/dev doctor)
[group('dev')]
doctor *args:
    ./scripts/dev doctor {{ args }}

# Build and run zerodeckd via scripts/dev (dev home ./.dev-home; extra args pass to scripts/dev, e.g. --port 1400)
[group('dev')]
dev *args:
    ./scripts/dev run {{ args }}

# Smoke-test scripts/dev end to end: build, startup, /healthz, /readyz/frontend and zd status/doctor
[group('dev')]
dev-smoke:
    {{ dev }} just _dev-smoke

# Stop the dev daemon and remove local dev state, containers, volumes and build outputs
[group('dev')]
clean:
    ./scripts/dev clean --yes
    docker compose --profile dev --profile fuzz --profile privileged down --volumes --remove-orphans
    rm -rf .blood .dev-homebrew

# Check documentation links, local anchors and required pages
[group('dev')]
docs-links:
    just _docs-links

# Format frontend code
[group('dev')]
fmt:
    {{ dev }} just _fmt

# Lint everything without running tests
[group('dev')]
lint:
    {{ dev }} just _blood-lint _py-lint _deps _fe-lint _website-lint

# Run Blood (native + VM lane), Python worker host and frontend tests (excludes website)
[group('dev')]
test:
    {{ dev }} just _blood-test _py-test _fe-test

# Print the workspace package graph JSON from zerodeck-policy (extra args are forwarded)
[group('dev')]
graph *args:
    just _graph {{ args }}

# Probe Steam's loopback CEF targets (development only; not part of the release)
[group('dev')]
qam-probe *args:
    {{ dev }} just _qam-probe {{args}}

# Open a shell in the dev container (`just` works inside it, natively)
[group('dev')]
shell:
    docker compose run --rm dev bash

# ─── CI and maintainer lanes ─────────────────────────────────────────────────────────────────────

# Run the full local CI gate: check + docs links + Python matrix + infra lint + smoke + root-only tests
[group('ci')]
ci: check py-matrix lint-infra smoke test-privileged _docs-links

# Lifecycle: installer, host transaction, recovery journal and activation Blood suites
[group('ci')]
test-lifecycle:
    {{ dev }} just _test-lifecycle

# Qualify exact packaged archives (requires root; set ZERODECK_LIFECYCLE_MANUAL/MANAGED and digests)
[group('ci')]
test-qualification:
    {{ prv }} just _test-qualification

# Independent recovery journal and zerodeck-recover tests
[group('ci')]
test-recovery:
    {{ dev }} just _test-recovery

# Blood: workspace check, policy tools, DTO parity, native/VM tests, 7 shipped app builds (+ apps/policy in _policy-check) and release security check
[group('ci')]
check-blood:
    just _blood-lint
    just _blood-test
    just _dto-check
    just _blood-build
    just _release-security-check

# Protocol DTO bindings: regenerate all TS files (contracts/dto/*.json + index.ts) and compare byte-for-byte with the committed goldens
[group('ci')]
check-protocol:
    just _dto-check

# Regenerate committed TypeScript bindings from contracts/dto/*.json
[group('ci')]
update-protocol:
    just _dto-update

# Package graph, capabilities, FFI/license policy, declared version markers and badge check
[group('ci')]
check-policy:
    {{ dev }} just _check-policy

# Python worker host: ruff, strict pyright, unit tests
[group('ci')]
check-python:
    {{ dev }} just _py-lint _py-test

# Production dependency vulnerability report (pnpm audit --prod, fails on high/critical)
[group('ci')]
audit-deps:
    {{ dev }} just _audit-deps

# Frontend: Knip, dependency-cruiser, oxlint, oxfmt, tsc, build, tests (isolated install for CI jobs)
[group('ci')]
check-frontend:
    {{ dev }} just _fe-deps-filtered _fe-lint _fe-fmt-check _fe-build _fe-build-e2e _fe-test

# Frontend: report unused files, exports, types and dependencies with Knip
[group('ci')]
fe-knip:
    {{ dev }} just _fe-knip

# Frontend: check architecture boundaries with dependency-cruiser
[group('ci')]
fe-arch:
    {{ dev }} just _fe-arch

# Website: biome, Blood static build, Pagefind index, dist checks, unit and Playwright tests
[group('ci')]
check-website:
    {{ dev_web }} just _website-deps _website-lint _website-check _website-test

# Smoke the documented Docker website preview (serve binding, landing and docs responses)
[group('website')]
website-smoke:
    just _website-smoke

# Build and serve the Blood static website at http://127.0.0.1:4322/zerodeck/
[group('website')]
website: website-blood-build website-blood-serve

# Build the Blood static website and its Pagefind search index into website/dist-blood
# Manual/e2e verification (offline after the build):
#   just website-blood-build
#   just website-blood-check   # HTTP-probes the search asset, pagefind.js and index files
#   just website-blood-serve   # http://127.0.0.1:4322/zerodeck/
# Pagefind 1.6.0 has no --base-url flag; search.js passes baseUrl /zerodeck/ at runtime.
[group('website')]
website-build:
    {{ dev_web }} just _website-blood-build _website-blood-search _website-blood-check-dist

# Preview the built Blood website at http://127.0.0.1:4322/zerodeck/
[group('website')]
website-preview:
    just website-blood-serve

# Run website unit and Playwright tests against the Blood static build
[group('website')]
test-website:
    {{ dev_web }} just _website-deps _website-check _website-test

# Build the Blood static website and its Pagefind search index into website/dist-blood
[group('website')]
website-blood-build:
    {{ dev_web }} just _website-blood-build _website-blood-search

# Serve the Blood static build locally at http://127.0.0.1:4322/zerodeck/
# Docker publishes the host port to the container interface, so the container listener binds
# 0.0.0.0 while native runs keep the safe 127.0.0.1 default in serve_dist.mjs.
[group('website')]
website-blood-serve:
    {{ if native == "true" { "node apps/website/serve_dist.mjs" } else { "docker compose run --rm -p 127.0.0.1:${ZERODECK_WEBSITE_BLOOD_PORT:-4322}:4322 dev node apps/website/serve_dist.mjs --host 0.0.0.0" } }}

# Build the Blood site + Pagefind index, then run the dist check and offline HTTP probe
[group('website')]
website-blood-check:
    {{ dev_web }} just _website-blood-build _website-blood-search _website-blood-check-dist _website-blood-probe

[private]
_website-blood-build:
    blood pkg fetch
    mkdir -p .blood/bin
    blood build website.main -o .blood/bin/zerodeck-website
    ./.blood/bin/zerodeck-website website/dist-blood

[private]
_website-blood-search:
    tools/website-assets/pagefind.sh --site website/dist-blood --output-subdir pagefind

[private]
_website-blood-check-dist: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release website check-dist --dist website/dist-blood

[private]
_website-blood-probe:
    node apps/website/check_search_index.mjs --dir website/dist-blood

# Python worker host tests on one interpreter, in the official python image (e.g. `just py-test-on 3.10`)
[group('ci')]
py-test-on version:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ version }}" in
        3.10) image="{{ python_3_10_image }}" ;;
        3.11) image="{{ python_3_11_image }}" ;;
        3.12) image="{{ python_3_12_image }}" ;;
        3.13) image="{{ python_3_13_image }}" ;;
        *) echo "error: unsupported Python version {{ version }}" >&2; exit 2 ;;
    esac
    docker run --rm --read-only --tmpfs /tmp --user "$DEV_UID:$DEV_GID" \
        -e PYTHONDONTWRITEBYTECODE=1 -e PYTHONPATH=/src/hosts/python \
        -v "$PWD/hosts/python:/src/hosts/python:ro" -w /src \
        "${image}" \
        python -m unittest discover -s hosts/python/tests -v

# Python worker host tests on every supported interpreter
[group('ci')]
py-matrix:
    for v in {{ python_versions }}; do just py-test-on "$v"; done

# Release tooling: install/uninstall entrypoints and Blood apps/release tests
[group('ci')]
check-release:
    {{ dev }} just _release-scripts

# Release entrypoint, local-install and archive-doc self-test checks
[group('ci')]
check-release-scripts:
    {{ dev }} just _release-script-checks

# Browser smoke against a running daemon in the dev container (exits 77 when Chrome is absent)
[group('ci')]
browser-smoke base="http://127.0.0.1:1337":
    {{ dev }} just _browser-smoke "{{ base }}"

# Packaged Playwright suite against a running daemon, run in the dev container
[group('ci')]
browser-e2e base="http://127.0.0.1:1337":
    {{ dev }} env ZERODECK_E2E_URL="{{ base }}" pnpm --dir frontend exec playwright test

# Declared version markers across VERSION, Blood manifests, Python and frontend
[group('ci')]
check-release-versions:
    {{ dev }} just _check-release-versions

# Rewrite declared version markers after a manual VERSION change (Blood `zerodeck-release versions sync`)
[group('release')]
sync-release-locks:
    just _sync-release-locks

# Render a native conventional-commit changelog section (pass `-- --release-notes` for the notes body)
[group('release')]
changelog from to *args:
    just _changelog "{{ from }}" "{{ to }}" {{ args }}

# Run the Blood release tool (`zerodeck-release --help` lists commands) in the pinned Blood dev image
[group('release')]
[positional-arguments]
release *args:
    #!/usr/bin/env bash
    set -euo pipefail
    just _blood-build-release
    exec {{ blood }} ./.blood/bin/zerodeck-release "$@"

# Publish a Managed (or `--full`) preview for one approved same-repository PR (maintainer-only)
[group('release')]
preview pr *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    scope="managed"
    if [[ "{{ flags }}" == *"--full"* ]]; then scope="full"; fi
    gh workflow run preview.yml -f pr="{{ pr }}" -f scope="${scope}"
    gh run list --workflow preview.yml --limit 1

# Prepare/sign a preview descriptor in the pinned Blood dev image (private key mounted read-only)
[group('release')]
[positional-arguments]
preview-prepare key *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    just _blood-build-release
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/preview-signing-key"
    if [[ "{{ native }}" == "true" ]]; then
        exec ./.blood/bin/zerodeck-release preview-prepare "$@" --key "${key_path}"
    fi
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    exec docker run --rm --user "${DEV_UID}:${DEV_GID}" -e HOME=/home/dev \
        -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
        -v "$PWD:/workspace" \
        -v "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood" \
        -v "${key_path}:${container_key}:ro" \
        -w /workspace "{{ blood_image }}" \
        ./.blood/bin/zerodeck-release preview-prepare "$@" --key "${container_key}"

# Publish a prepared preview descriptor (private key mounted read-only; never enters the workspace)
[group('release')]
[positional-arguments]
preview-publish key *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    just _blood-build-release
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/preview-signing-key"
    if [[ "{{ native }}" == "true" ]]; then
        exec ./.blood/bin/zerodeck-release preview-publish "$@" --key "${key_path}"
    fi
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    exec docker run --rm --user "${DEV_UID}:${DEV_GID}" -e HOME=/home/dev \
        -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
        -e GH_TOKEN -e GITHUB_TOKEN -e GITHUB_REPOSITORY -e GITHUB_API_URL \
        -e ZERODECK_API_BASE -e ZERODECK_UPLOAD_BASE \
        -v "$PWD:/workspace" \
        -v "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood" \
        -v "${key_path}:${container_key}:ro" \
        -w /workspace "{{ blood_image }}" \
        ./.blood/bin/zerodeck-release preview-publish "$@" --key "${container_key}"

# Build release-qualification/v2 evidence from exact archives (protected main only; never pass caller strings)
[group('release')]
[positional-arguments]
qualify-release dist tag profile source_sha source_ref release_id run_id run_attempt harness_sha manual_sha256 managed_sha256 scenarios_file:
    just _qualify-release "$@"

[private]
[positional-arguments]
_qualify-release dist tag profile source_sha source_ref release_id run_id run_attempt harness_sha manual_sha256 managed_sha256 scenarios_file: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release qualify \
        --dist "{{ dist }}" --tag "{{ tag }}" --profile "{{ profile }}" \
        --source-sha "{{ source_sha }}" --source-ref "{{ source_ref }}" \
        --release-id "{{ release_id }}" --run-id "{{ run_id }}" --run-attempt "{{ run_attempt }}" \
        --harness-sha "{{ harness_sha }}" \
        --expected-manual-sha256 "{{ manual_sha256 }}" \
        --expected-managed-sha256 "{{ managed_sha256 }}" \
        --scenarios-file "{{ scenarios_file }}" \
        --output "{{ dist }}/release-qualification.json"

# Lint the infrastructure: version pins, sysroot sync, compose, workflows (actionlint, zizmor), Dockerfile (hadolint), shellcheck and repo rules
[group('ci')]
lint-infra: _toolchain-sync _check-sysroot-sync
    docker compose config --quiet
    # actionlint 1.7.12 does not recognize GitHub's concurrency queue key (rhysd/actionlint#746).
    docker run --rm -v "$PWD:/repo:ro" -w /repo {{ actionlint_image }} -color \
        -ignore 'unexpected key "queue" for "concurrency" section'
    docker run --rm -v "$PWD:/repo:ro" -w /repo {{ zizmor_image }} --offline --no-progress .
    docker run --rm -i -v "$PWD/.hadolint.yaml:/hadolint.yaml:ro" {{ hadolint_image }} \
        hadolint --config /hadolint.yaml - < Dockerfile
    just _shellcheck
    just _check-repo-rules

# Clean-host diagnostics smoke: bare non-root Debian container, minimal PATH, no Blood/Docker
[group('ci')]
clean-host-smoke:
    just _clean-host-smoke

[private]
_clean-host-smoke:
    #!/usr/bin/env bash
    # Runs as Debian's non-root `nobody` (65534) so `id -un` resolves in a passwd-less scratch setup.
    set -euo pipefail
    work="$(mktemp -d "${TMPDIR:-/tmp}/zd-clean-host.XXXXXX")"
    trap 'rm -rf "${work}"' EXIT
    mkdir -p "${work}/include/openssl"
    : > "${work}/include/openssl/ssl.h"
    : > "${work}/include/sodium.h"
    : > "${work}/libssl.so.3"
    : > "${work}/libcrypto.so.3"
    : > "${work}/libsodium.so.23"
    chmod -R a+rX "${work}"
    docker run --rm --network none --user 65534:65534 \
        -e HOME=/tmp/zerodeck-clean-home -e PATH=/usr/bin:/bin \
        -v "$PWD:/repo:ro" -w /repo \
        {{ debian_bookworm_slim_image }} \
        bash tools/clean-host-smoke.sh
    docker run --rm --network none --user 65534:65534 \
        -e HOME=/tmp/zerodeck-clean-bootstrap-home -e PATH=/usr/bin:/bin \
        -v "$PWD:/repo:ro" -w /repo \
        -v "${work}/include/openssl:/usr/include/openssl:ro" \
        -v "${work}/include/sodium.h:/usr/include/sodium.h:ro" \
        -v "${work}/libssl.so.3:/usr/lib/x86_64-linux-gnu/libssl.so.3:ro" \
        -v "${work}/libcrypto.so.3:/usr/lib/x86_64-linux-gnu/libcrypto.so.3:ro" \
        -v "${work}/libsodium.so.23:/usr/lib/x86_64-linux-gnu/libsodium.so.23:ro" \
        {{ debian_bookworm_slim_image }} \
        bash tools/clean-host-smoke.sh bootstrap

# Root-only tests (privilege drop, parent-death signal, root cwd probe) in the privileged container
[group('ci')]
test-privileged:
    {{ prv }} just _test-privileged

# Fuzz one package's seeded roots, e.g. `just fuzz packages/runtime/ws_session 120`
[group('ci')]
fuzz target="packages/runtime/ws_session" seconds="60":
    just _fuzz {{ target }} {{ seconds }}

# Fuzz every seeded package for the given number of seconds each
[group('ci')]
fuzz-all seconds="30":
    just _fuzz-all {{ seconds }}

# ─── Runtime image (what ships) ──────────────────────────────────────────────────────────────────

# Build the hardened runtime image (zerodeck:runtime)
[group('release')]
build:
    docker compose build zerodeckd

# Start the runtime container in the background on 127.0.0.1:1337
[group('release')]
up:
    mkdir -p .dev-homebrew
    docker compose up -d --build --wait zerodeckd

# Stop the runtime container
[group('release')]
down:
    docker compose down

# Follow the runtime container's logs
[group('release')]
logs:
    docker compose logs -f zerodeckd

# Start the runtime image, wait until healthy, probe /healthz and stop it
[group('release')]
smoke *flags="--build": _blood-build-dev
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p .dev-homebrew
    trap 'docker compose down --timeout 5 >/dev/null 2>&1 || true' EXIT
    if ! docker compose up -d {{ flags }} --wait --wait-timeout 60 zerodeckd; then
        docker compose logs zerodeckd
        exit 1
    fi
    body=""
    ok=0
    for _ in 1 2 3 4 5; do
        if [[ "{{ native }}" == "true" ]]; then
            if body="$(./.blood/bin/zerodeck-dev http-get "http://127.0.0.1:${ZERODECK_PORT:-1337}/healthz")"; then
                ok=1
                break
            fi
        else
            network="container:$(docker compose ps -q zerodeckd)"
            if body="$(docker run --rm --network "${network}" \
                --mount "type=bind,source=${PWD}/.blood/bin/zerodeck-dev,target=/zerodeck-dev,readonly" \
                --entrypoint /zerodeck-dev "{{ blood_image }}" \
                http-get "http://127.0.0.1:1337/healthz")"; then
                ok=1
                break
            fi
        fi
        sleep 1
    done
    [[ "${ok}" -eq 1 ]] || { echo "smoke: /healthz probe failed" >&2; exit 1; }
    printf '%s\n' "${body}"
    echo "smoke: zerodeckd is healthy"

# Package manual/managed archives and SHA256SUMS into dist/ from a runtime image (host-native)
[group('release')]
dist tag image="zerodeck:runtime":
    just _dist all "{{ tag }}" "{{ image }}"

# Compatibility alias: run the smoke benchmark (startup, idle PSS, RPC) on ZeroDeck
[group('bench')]
perf:
    just _perf

# Compatibility alias: run the smoke RPC workload (ping, echo, pipeline) on ZeroDeck
[group('bench')]
perf-workload:
    just _perf-workload

# Run the benchmark suite: profile (smoke|quick), comma-separated targets, scenario (startup|idle|rpc|all).
# Builds zerodeck-bench and zerodeckd, then runs them as a non-root container user with results under bench/results.
[group('bench')]
bench profile="quick" targets="zerodeck" scenario="all":
    just _bench "{{ profile }}" "{{ targets }}" "{{ scenario }}"

# Benchmark CI smoke: smoke profile, all v1 scenarios, ZeroDeck target (no thresholds).
[group('bench')]
bench-smoke:
    just _bench "smoke" "zerodeck" "all"

# Benchmark gate: build the seven shipped release binaries, run a fresh quick v2 common-probe run
# and enforce bench/binary-size-budget.json and bench/baseline.json (timing advisory, not strict).
[group('bench')]
bench-gate:
    just _bench-gate

# Compare ZeroDeck against the pinned Decky Loader comparator (quick, protocol v2, common probe).
# Requires the verified rival binary in the external cache: run `just _bench-fetch-decky` first.
# Writes the raw run under bench/results/<run>/ and summarizes it into bench/results/latest.json.
[group('bench')]
bench-vs-decky: _bench-build
    #!/usr/bin/env bash
    set -euo pipefail
    rivals_dir="${ZERODECK_BENCH_RIVALS_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/zerodeck-bench/rivals}"
    mkdir -p "${rivals_dir}"
    rivals_abs="$(cd "${rivals_dir}" && pwd)"
    out="bench/results"
    mkdir -p "${out}"
    if [[ -z "${ZERODECK_BENCH_COMMIT:-}" ]]; then
        ZERODECK_BENCH_COMMIT="${GITHUB_SHA:-$(git rev-parse HEAD 2>/dev/null || true)}"
    fi
    export ZERODECK_BENCH_COMMIT
    export ZERODECK_BENCH_RIVALS_DIR="${rivals_abs}"
    if [[ "{{ native }}" == "true" ]]; then
        if [[ "$(id -u)" -eq 0 ]]; then
            echo "error: run the benchmark as a non-root user; plugin workers refuse to load as root" >&2
            exit 1
        fi
        ./bench/run.sh run --profile quick --targets zerodeck,decky --scenario all \
            --protocol v2 --probe common --output "${out}"
        run_dir="$(find "${out}" -mindepth 1 -maxdepth 1 -type d -name '*-quick-zerodeck+decky-all*' -printf '%T@ %p\n' | sort -n | tail -n 1 | cut -d' ' -f2-)"
        [[ -n "${run_dir}" && -f "${run_dir}/results.json" ]] || {
            echo "error: no zerodeck+decky quick run directory found under ${out}" >&2
            exit 1
        }
        ./bench/run.sh summarize --input "${run_dir}" --out "${out}/latest.json"
        echo "benchmark summary: ${out}/latest.json"
        exit 0
    fi
    env_args=()
    for name in ZERODECK_BENCH_DAEMON ZERODECK_BENCH_CGROUP ZERODECK_BENCH_IDLE_PLUGINS ZERODECK_BENCH_COMMIT ZERODECK_PYTHON_HOST ZERODECK_BENCH_ROOT ZERODECK_BENCH_DECKY_BIN ZERODECK_BENCH_RUNNER_CLASS; do
        if [[ -n "${!name:-}" ]]; then
            env_args+=(-e "${name}=${!name}")
        fi
    done
    cache_dir="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    mkdir -p "${cache_dir}"
    run_uid="${DEV_UID}"
    run_gid="${DEV_GID}"
    if [[ "${run_uid}" == "0" ]]; then
        # Plugin workers refuse to run as root; run the measured targets as the build user.
        run_uid="{{ build_uid }}"
        run_gid="{{ build_gid }}"
        chown "${run_uid}:${run_gid}" "${out}"
    fi
    docker_run=(docker run --rm --user "${run_uid}:${run_gid}"
        -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e PYTHONDONTWRITEBYTECODE=1
        -e ZERODECK_BENCH_RIVALS_DIR="${rivals_abs}"
        "${env_args[@]+${env_args[@]}}"
        -v "$PWD:/workspace"
        -v "${cache_dir}:/home/dev/.cache/blood"
        -v "${rivals_abs}:${rivals_abs}"
        -w /workspace
        "{{ blood_image }}")
    "${docker_run[@]}" ./bench/run.sh run --profile quick --targets zerodeck,decky --scenario all \
        --protocol v2 --probe common --output "${out}"
    run_dir="$(find "${out}" -mindepth 1 -maxdepth 1 -type d -name '*-quick-zerodeck+decky-all*' -printf '%T@ %p\n' | sort -n | tail -n 1 | cut -d' ' -f2-)"
    [[ -n "${run_dir}" && -f "${run_dir}/results.json" ]] || {
        echo "error: no zerodeck+decky quick run directory found under ${out}" >&2
        exit 1
    }
    "${docker_run[@]}" ./bench/run.sh summarize --input "${run_dir}" --out "${out}/latest.json"
    echo "benchmark summary: ${out}/latest.json"

# Package only the managed generation archive (archive root: release.json, bin, python, frontend)
[group('release')]
dist-managed tag image="zerodeck:runtime":
    just _dist managed "{{ tag }}" "{{ image }}"

# Capture a comparable baseline (commit, binary digest, host, startup/idle/rpc) under bench/results/baseline-<label>
[group('bench')]
bench-baseline profile="quick" label="":
    just _bench-baseline "{{ profile }}" "{{ label }}"

# Profile a Blood entry with `blood profile` (non-gating; default: bench.main -- --version)
[group('bench')]
bench-profile entry="bench.main" *args:
    {{ blood }} blood profile --release --alloc "{{ entry }}" {{ if args == "" { "-- --version" } else { args } }}

# Save a `blood bench` microbenchmark baseline (non-gating; default name: baseline)
[group('bench')]
bench-save name="baseline" *args:
    {{ blood }} blood bench --save "{{ name }}" {{ args }} bench/benchmarks.blood

# Compare `blood bench` microbenchmarks against a saved baseline (non-gating)
[group('bench')]
bench-compare baseline="baseline" *args:
    {{ blood }} blood bench --compare "{{ baseline }}" {{ args }} bench/benchmarks.blood

# Smoke the packaged runtime image and validate the release archives built from that same image
[group('release')]
check-runtime tag image="zerodeck:runtime": _blood-build-policy _blood-build-bench
    just _check-runtime "{{ tag }}" "{{ image }}"

# Export the browser test harness built with the runtime image's pinned frontend dependencies
[group('release')]
[positional-arguments]
build-browser-harness out_dir:
    just _build-browser-harness "$1"

[private]
[positional-arguments]
_build-browser-harness out_dir:
    docker buildx build --target browser-harness --output "type=local,dest=$1" .

# Validate the exact bytes of a release archive, its checksums and the failure/retry boundaries
[group('release')]
test-release-package archive:
    just _test-release-package "{{ archive }}"

# Re-sign stable/beta/testing channels in the pinned Blood image (private key mounted read-only)
[group('release')]
update-channels repository channels_dir key:
    #!/usr/bin/env bash
    set -euo pipefail
    just _blood-build-release
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/channel-signing-key"
    if [[ "{{ native }}" == "true" ]]; then
        exec ./.blood/bin/zerodeck-release --repo "{{ repository }}" \
            update-channels --directory "{{ channels_dir }}" --key "${key_path}"
    fi
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    exec docker run --rm --user "${DEV_UID}:${DEV_GID}" -e HOME=/home/dev \
        -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
        -e GH_TOKEN -e GITHUB_TOKEN -e GITHUB_REPOSITORY -e GITHUB_API_URL \
        -e ZERODECK_API_BASE -e ZERODECK_UPLOAD_BASE \
        -v "$PWD:/workspace" \
        -v "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood" \
        -v "${key_path}:${container_key}:ro" \
        -w /workspace "{{ blood_image }}" \
        ./.blood/bin/zerodeck-release --repo "{{ repository }}" \
        update-channels --directory "{{ channels_dir }}" --key "${container_key}"

# Tag the published runtime image with buildx imagetools (host-native; the dev container has no Docker socket)
[group('release')]
[positional-arguments]
promote-image-aliases repository tag digest image_version:
    just _promote-image-aliases "$@"

[private]
[positional-arguments]
_promote-image-aliases repository tag digest image_version: _blood-build-release
    ./.blood/bin/zerodeck-release --repo "{{ repository }}" promote-image-aliases --tag "{{ tag }}" --digest "{{ digest }}" --image-version "{{ image_version }}"

# Unpack a managed archive and verify the packaged daemon accepts its identity and Python host
[group('release')]
verify-managed-image image archive:
    #!/usr/bin/env bash
    set -euo pipefail
    generation="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-managed.XXXXXX")"
    trap 'rm -rf "${generation}"' EXIT
    tar -xzf "{{ archive }}" -C "${generation}"
    # The runtime image runs as an unprivileged user; mktemp creates 0700 and the
    # container must be able to traverse the bind mount to execute the packaged daemon.
    chmod -R a+rX "${generation}"
    image_arch="$(docker image inspect --format '{{{{.Architecture}}' '{{ image }}')"
    image_env_value() {
        docker image inspect '{{ image }}' | python3 -c 'import json, sys; key = sys.argv[1] + "="; env = json.load(sys.stdin)[0]["Config"]["Env"]; print(next((v[len(key):] for v in env if v.startswith(key)), ""))' "$1"
    }
    image_version="$(image_env_value ZERODECK_VERSION)"
    image_build_id="$(image_env_value ZERODECK_BUILD_ID)"
    [[ -f "${generation}/release.json" ]] || { echo "error: managed archive has no release.json" >&2; exit 1; }
    release_version="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["version"])' "${generation}/release.json")"
    release_build_id="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["build_id"])' "${generation}/release.json")"
    [[ -n "${image_version}" && -n "${image_build_id}" ]] || {
        echo "error: runtime image '{{ image }}' does not declare ZERODECK_VERSION/ZERODECK_BUILD_ID" >&2
        exit 1
    }
    [[ "${release_version}/${release_build_id}" == "${image_version}/${image_build_id}" ]] || {
        echo "error: managed archive identity ${release_version}/${release_build_id} differs from image identity ${image_version}/${image_build_id}" >&2
        exit 1
    }
    docker run --rm --platform "linux/${image_arch}" -v "${generation}:/generation:ro" \
        -e UNPRIVILEGED_PATH=/homebrew -e PRIVILEGED_PATH=/homebrew -e PYTHONPATH= \
        -e ZERODECK_PYTHON_HOST=/generation/python -e ZERODECK_FRONTEND_DIR=/generation/frontend \
        -e ZERODECK_VERSION="${release_version}" -e ZERODECK_BUILD_ID="${release_build_id}" \
        --entrypoint /generation/bin/zerodeckd "{{ image }}" \
        --check-config

[private]
_dist mode tag image: _blood-build-release
    ./.blood/bin/zerodeck-release --root . package --mode "{{ mode }}" --tag "{{ tag }}" --image "{{ image }}" --outdir dist

[private]
_perf:
    just _bench "smoke" "zerodeck" "all"

# Fetch the SHA-256-pinned Decky Loader comparator into the external rival cache (Docker wrapped).
# The cache directory must stay outside the repository and is mounted at the same absolute path.
[private]
_bench-fetch-decky: _bench-build
    #!/usr/bin/env bash
    set -euo pipefail
    rivals_dir="${ZERODECK_BENCH_RIVALS_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/zerodeck-bench/rivals}"
    mkdir -p "${rivals_dir}"
    rivals_abs="$(cd "${rivals_dir}" && pwd)"
    if [[ "{{ native }}" == "true" ]]; then
        ZERODECK_BENCH_RIVALS_DIR="${rivals_abs}" ./bench/run.sh fetch-rival decky
        exit 0
    fi
    cache_dir="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    mkdir -p "${cache_dir}"
    exec docker run --rm --user "${DEV_UID}:${DEV_GID}" \
        -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e PYTHONDONTWRITEBYTECODE=1 \
        -e ZERODECK_BENCH_RIVALS_DIR="${rivals_abs}" \
        -e ZERODECK_BENCH_ROOT=/workspace \
        -v "$PWD:/workspace" \
        -v "${cache_dir}:/home/dev/.cache/blood" \
        -v "${rivals_abs}:${rivals_abs}" \
        -w /workspace \
        "{{ blood_image }}" \
        ./bench/run.sh fetch-rival decky

[private]
_bench-build:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build --release --opt z bench.main -o .blood/bin/zerodeck-bench
    {{ blood }} blood build --release --opt z daemon.main -o .blood/bin/zerodeckd

[private]
_bench profile targets scenario out="bench/results": _bench-build
    #!/usr/bin/env bash
    set -euo pipefail
    out="{{ out }}"
    mkdir -p "${out}"
    if [[ "{{ native }}" == "true" ]]; then
        if [[ "$(id -u)" -eq 0 ]]; then
            echo "error: run the benchmark as a non-root user; plugin workers refuse to load as root" >&2
            exit 1
        fi
        exec ./bench/run.sh run --profile "{{ profile }}" --targets "{{ targets }}" --scenario "{{ scenario }}" --output "${out}"
    fi
    env_args=()
    for name in ZERODECK_BENCH_DAEMON ZERODECK_BENCH_CGROUP ZERODECK_BENCH_IDLE_PLUGINS ZERODECK_BENCH_COMMIT ZERODECK_PYTHON_HOST ZERODECK_BENCH_ROOT; do
        if [[ -n "${!name:-}" ]]; then
            env_args+=(-e "${name}=${!name}")
        fi
    done
    cache_dir="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    mkdir -p "${cache_dir}"
    run_uid="${DEV_UID}"
    run_gid="${DEV_GID}"
    if [[ "${run_uid}" == "0" ]]; then
        # Plugin workers refuse to run as root; run the measured daemon as the
        # unprivileged build user and hand over the results directory it writes.
        run_uid="{{ build_uid }}"
        run_gid="{{ build_gid }}"
        chown "${run_uid}:${run_gid}" "${out}"
    fi
    exec docker run --rm --user "${run_uid}:${run_gid}" \
        -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e PYTHONDONTWRITEBYTECODE=1 \
        "${env_args[@]+${env_args[@]}}" \
        -v "$PWD:/workspace" \
        -v "${cache_dir}:/home/dev/.cache/blood" \
        -w /workspace \
        "{{ blood_image }}" \
        ./bench/run.sh run --profile "{{ profile }}" --targets "{{ targets }}" --scenario "{{ scenario }}" --output "${out}"

[private]
_perf-workload:
    just _bench "smoke" "zerodeck" "rpc"

[private]
_bench-gate: _bench-build
    #!/usr/bin/env bash
    set -euo pipefail
    {{ blood }} blood build --release --opt z zerodeck_cli.main -o .blood/bin/zerodeck
    {{ blood }} blood build --release --opt z controller.main -o .blood/bin/zerodeckctl
    {{ blood }} blood build --release --opt z installer.main -o .blood/bin/zerodeck-install
    {{ blood }} blood build --release --opt z recover.main -o .blood/bin/zerodeck-recover
    {{ blood }} blood build --release --opt z release.main -o .blood/bin/zerodeck-release
    {{ blood }} blood build --release --opt z signer.main -o .blood/bin/zerodeck-signer
    if [[ "{{ native }}" == "true" ]]; then
        if [[ "$(id -u)" -eq 0 ]]; then
            echo "error: run the benchmark gate as a non-root user; plugin workers refuse to load as root" >&2
            exit 1
        fi
        exec ./bench/run.sh gate --fresh --baseline bench/baseline.json \
            --budget bench/binary-size-budget.json --bin-dir .blood/bin --output bench/results
    fi
    env_args=()
    for name in ZERODECK_BENCH_DAEMON ZERODECK_BENCH_CGROUP ZERODECK_BENCH_IDLE_PLUGINS ZERODECK_BENCH_COMMIT ZERODECK_PYTHON_HOST ZERODECK_BENCH_ROOT ZERODECK_BENCH_RUNNER_CLASS; do
        if [[ -n "${!name:-}" ]]; then
            env_args+=(-e "${name}=${!name}")
        fi
    done
    cache_dir="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    mkdir -p "${cache_dir}"
    run_uid="${DEV_UID}"
    run_gid="${DEV_GID}"
    out="bench/results"
    mkdir -p "${out}"
    if [[ "${run_uid}" == "0" ]]; then
        # Plugin workers refuse to run as root; run the gate as the build user.
        run_uid="{{ build_uid }}"
        run_gid="{{ build_gid }}"
        chown "${run_uid}:${run_gid}" "${out}"
    fi
    exec docker run --rm --user "${run_uid}:${run_gid}" \
        -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e PYTHONDONTWRITEBYTECODE=1 \
        "${env_args[@]+${env_args[@]}}" \
        -v "$PWD:/workspace" \
        -v "${cache_dir}:/home/dev/.cache/blood" \
        -w /workspace \
        "{{ blood_image }}" \
        ./bench/run.sh gate --fresh --baseline bench/baseline.json \
            --budget bench/binary-size-budget.json --bin-dir .blood/bin --output bench/results

[private]
_bench-baseline profile label: _bench-build
    #!/usr/bin/env bash
    set -euo pipefail
    lbl="{{ label }}"
    lbl="${lbl:-${ZERODECK_BENCH_LABEL:-$(sed -n 's/^BLOOD_VERSION=//p' tools/blood/toolchain.env | head -n1)}}"
    if [[ -z "${lbl}" ]]; then
        lbl="baseline"
    fi
    out="bench/results/baseline-${lbl}"
    mkdir -p "${out}"
    if [[ -z "${ZERODECK_BENCH_COMMIT:-}" ]]; then
        ZERODECK_BENCH_COMMIT="$(git rev-parse HEAD 2>/dev/null || true)"
    fi
    export ZERODECK_BENCH_COMMIT
    export ZERODECK_BENCH_IDLE_PLUGINS="${ZERODECK_BENCH_IDLE_PLUGINS:-1}"
    just _bench "{{ profile }}" "zerodeck" "all" "${out}"
    sizes="${out}/binary-sizes.txt"
    : > "${sizes}"
    mkdir -p .blood/bin
    {{ blood }} blood build --release --opt z "dev.main" -o ".blood/bin/zerodeck-dev" >/dev/null
    for pair in \
        "daemon.main:zerodeckd" \
        "controller.main:zerodeckctl" \
        "release.main:zerodeck-release" \
        "installer.main:zerodeck-install" \
        "zerodeck_cli.main:zerodeck" \
        "recover.main:zerodeck-recover" \
        "signer.main:zerodeck-signer"; do
        entry="${pair%%:*}"
        name="${pair##*:}"
        {{ blood }} blood build --release --opt z "${entry}" -o ".blood/bin/${name}" >/dev/null
        bytes="$(wc -c < ".blood/bin/${name}" | tr -d ' ')"
        digest="$(".blood/bin/zerodeck-dev" sha256 ".blood/bin/${name}")"
        printf '%s\t%s\t%s\n' "${name}" "${bytes}" "${digest}" >> "${sizes}"
    done
    cat "${sizes}"

# Publish a schema v2 benchmark summary into the orphan benchmarks checkout.
# Writes/refreshes latest.json, results/<commit>.json and history.jsonl (one line per commit,
# capped at the 100 newest); the workflow commits and pushes the checkout afterwards.
[private]
_bench-publish summary="bench/results/latest.json" publish_dir="benchmarks" dry_run="false":
    #!/usr/bin/env bash
    set -euo pipefail
    summary="{{ summary }}"
    publish_dir="{{ publish_dir }}"
    dry_run="{{ dry_run }}"
    if [[ -d "${summary}" ]]; then
        if [[ -f "${summary}/latest.json" ]]; then
            summary="${summary}/latest.json"
        else
            echo "error: ${summary} has no latest.json; run summarize first" >&2
            exit 1
        fi
    fi
    [[ -f "${summary}" ]] || { echo "error: benchmark summary not found: ${summary}" >&2; exit 1; }
    [[ -n "${publish_dir}" ]] || { echo "error: publish directory must not be empty" >&2; exit 1; }
    mkdir -p "${publish_dir}"
    summary_abs="$(cd "$(dirname "${summary}")" && pwd)/$(basename "${summary}")"
    publish_abs="$(cd "${publish_dir}" && pwd)"
    script="$(cat <<'PY'
    import json
    import os
    import sys
    from pathlib import Path

    summary_path = Path(sys.argv[1])
    publish_dir = Path(sys.argv[2])
    dry_run = sys.argv[3] == "true"

    raw = summary_path.read_text(encoding="utf-8")
    summary = json.loads(raw)
    if not isinstance(summary, dict):
        raise SystemExit("error: benchmark summary must be a JSON object")
    commit = summary.get("commit")
    if not isinstance(commit, str) or len(commit) != 40 or any(c not in "0123456789abcdef" for c in commit):
        raise SystemExit(f"error: benchmark summary has no 40-char lowercase hex commit: {commit!r}")
    if summary.get("schema_version") != 2:
        raise SystemExit(f"error: expected schema_version 2 summary, got {summary.get('schema_version')!r}")

    latest_path = publish_dir / "latest.json"
    result_path = publish_dir / "results" / f"{commit}.json"
    history_path = publish_dir / "history.jsonl"
    entry = json.dumps(summary, ensure_ascii=False, separators=(",", ":"))
    if "\n" in entry:
        raise SystemExit("error: serialized history entry is not a single line")

    entries = []
    if history_path.is_file():
        for number, line in enumerate(history_path.read_text(encoding="utf-8").splitlines(), 1):
            if not line.strip():
                continue
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError as exc:
                raise SystemExit(f"error: {history_path}:{number} is not valid JSON: {exc}")
            if isinstance(parsed, dict) and parsed.get("commit") == commit:
                continue
            entries.append(line)
    entries.append(entry)
    entries = entries[-100:]
    history_text = "\n".join(entries) + "\n"

    if dry_run:
        print(f"would publish {commit}: {latest_path}, {result_path}, {history_path} ({len(entries)} history entries)")
        raise SystemExit(0)

    def write_atomic(path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name(path.name + ".tmp")
        tmp.write_text(text, encoding="utf-8")
        os.replace(tmp, path)

    body = raw if raw.endswith("\n") else raw + "\n"
    write_atomic(latest_path, body)
    write_atomic(result_path, body)
    write_atomic(history_path, history_text)
    print(f"published {commit}: {latest_path}, {result_path}, {history_path} ({len(entries)} history entries)")
    PY
    )"
    if [[ "{{ native }}" == "true" ]]; then
        python3 -c "${script}" "${summary_abs}" "${publish_abs}" "${dry_run}"
        exit 0
    fi
    docker_args=(--rm --user "${DEV_UID}:${DEV_GID}"
        -e HOME=/home/dev -e PYTHONDONTWRITEBYTECODE=1
        -v "$PWD:/workspace" -w /workspace)
    prefix="${PWD}/"
    container_summary="${summary_abs}"
    if [[ "${summary_abs}" == "${PWD}"/* ]]; then
        container_summary="/workspace/${summary_abs#"${prefix}"}"
    else
        docker_args+=(-v "${summary_abs}:${summary_abs}:ro")
    fi
    container_publish="${publish_abs}"
    if [[ "${publish_abs}" == "${PWD}" ]]; then
        container_publish="/workspace"
    elif [[ "${publish_abs}" == "${PWD}"/* ]]; then
        container_publish="/workspace/${publish_abs#"${prefix}"}"
    else
        docker_args+=(-v "${publish_abs}:${publish_abs}")
    fi
    exec docker run "${docker_args[@]}" "{{ blood_image }}" \
        python3 -c "${script}" "${container_summary}" "${container_publish}" "${dry_run}"

[private]
_test-release-package archive:
    bash deploy/update/tests/release.sh "{{ archive }}"

# The image must already be built and tagged; CI builds it in the required `docker` job.
[private]
_check-runtime tag image:
    #!/usr/bin/env bash
    set -euo pipefail
    maps="$(docker run --rm --entrypoint find "{{ image }}" /opt/zerodeck/frontend -type f -name '*.js.map' -print)"
    if [[ -n "${maps}" ]]; then
        echo "unexpected source maps in /opt/zerodeck/frontend: ${maps}" >&2
        exit 1
    fi
    base="http://127.0.0.1:${ZERODECK_PORT:-1337}"
    expected="${ZERODECK_EXPECTED_BUILD_ID:?set ZERODECK_EXPECTED_BUILD_ID to the build id embedded in the image}"
    # A disposable home writable by the image's own unprivileged user. A checkout directory owned by
    # the runner would still pass /healthz but every worker would fail to create its settings.
    work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-runtime.XXXXXX")"
    browser_tag="zerodeck:runtime-browser-$(basename "${work}")"
    # The compose service mounts this instead of the checkout's `.dev-homebrew`.
    export ZERODECK_RUNTIME_HOME="${work}/homebrew"
    plugin="${ZERODECK_RUNTIME_HOME}/plugins/ci-echo-smoke"
    uid="$(docker run --rm --entrypoint id "{{ image }}" -u)"
    # The home belongs to the image user, so only root (inside a throwaway container) can remove
    # entries there. Everything runs with `set +e` and the original status is re-raised, so cleanup
    # can never turn a passing smoke into a failure.
    remove_home_path() {
        docker run --rm --user 0 --volume "${work}:/bootstrap" --entrypoint rm \
            "{{ image }}" -rf "$1" >/dev/null 2>&1 || true
    }
    extract_layer=""
    cleanup() {
        local status=$?
        set +e
        [[ -n "${extract_layer}" ]] && docker rm -f "${extract_layer}" >/dev/null 2>&1
        docker compose logs --no-color zerodeckd >"${work}/daemon.log" 2>&1
        if [[ "${status}" -ne 0 ]]; then
            echo "error: the packaged runtime check failed; container log follows" >&2
            cat "${work}/daemon.log" >&2
        fi
        docker compose down --timeout 5 >/dev/null 2>&1
        # The derived image exists only for this run; the published tag and archives stay clean.
        # A failed prepare can leave the created layer behind, so remove it by label as well.
        while IFS= read -r container; do
            [[ -n "${container}" ]] && docker rm -f "${container}" >/dev/null 2>&1
        done < <(docker ps -aq --filter label=zerodeck.browser=1)
        docker image rm "${browser_tag}" >/dev/null 2>&1 || true
        remove_home_path /bootstrap/homebrew
        rm -rf "${work}"
        exit "${status}"
    }
    trap cleanup EXIT
    install_fixture() {
        local fixture="$1"
        remove_home_path /bootstrap/homebrew/plugins/ci-echo-smoke
        rm -rf "${plugin}"
        # Copy as root: after the first run the home belongs to the image user, not the runner.
        docker run --rm --user 0 \
            --volume "${work}:/bootstrap" \
            --volume "${PWD}/deploy/update/tests/fixtures:/fixtures:ro" \
            --entrypoint cp "{{ image }}" -a "/fixtures/${fixture}" \
            /bootstrap/homebrew/plugins/ci-echo-smoke
        # The daemon runs as the image user and must own its home tree.
        docker run --rm --user 0 --volume "${work}:/bootstrap" \
            --entrypoint chown "{{ image }}" -R "${uid}:${uid}" /bootstrap/homebrew
    }
    start_daemon() {
        docker compose up -d --no-build --wait --wait-timeout 90 zerodeckd
    }
    stop_daemon() {
        docker compose down --timeout 5 >/dev/null
    }
    # Run the compiled Blood smoke binary in the daemon's network namespace (no extra Node container).
    smoke() {
        if [[ "{{ native }}" == "true" ]]; then
            ./.blood/bin/zerodeck-bench runtime-smoke "${base}" "${expected}" "$1"
        else
            local network="container:$(docker compose ps -q zerodeckd)"
            docker run --rm --network "${network}" \
                --mount "type=bind,source=${PWD}/.blood/bin/zerodeck-bench,target=/zerodeck-bench,readonly" \
                --entrypoint /zerodeck-bench "{{ blood_image }}" \
                runtime-smoke "${base}" "${expected}" "$1"
        fi
    }
    # The runtime container is read-only, so a derived image carries the test harness into the
    # daemon. The published `{{ image }}` and the release archives never contain it.
    prepare_browser() {
        [[ "${ZERODECK_RUNTIME_BROWSER:-0}" == "1" ]] || return 0
        local harness="${ZERODECK_BROWSER_HARNESS:?set ZERODECK_BROWSER_HARNESS to harness.js/e2e.html}"
        local layer
        layer="$(docker create --label zerodeck.browser=1 "{{ image }}")"
        docker cp "${harness}/harness.js" "${layer}:/opt/zerodeck/frontend/harness.js"
        docker cp "${harness}/e2e.html" "${layer}:/opt/zerodeck/frontend/e2e.html"
        docker commit "${layer}" "${browser_tag}" >/dev/null
        docker rm "${layer}" >/dev/null
        printf 'services:\n  zerodeckd:\n    image: %s\n' "${browser_tag}" \
            >"${work}/browser-compose.yaml"
        export COMPOSE_FILE="${PWD}/compose.yaml:${work}/browser-compose.yaml"
    }
    # A missing Chrome fails the required gate instead of skipping.
    browser_gate() {
        ZERODECK_BROWSER_REQUIRED=1 ./.blood/bin/zerodeck-bench browser-smoke "${base}"
    }
    mkdir -p "${ZERODECK_RUNTIME_HOME}/plugins"
    prepare_browser

    install_fixture ci-echo
    start_daemon
    smoke ok
    stop_daemon

    if [[ "${ZERODECK_RUNTIME_BROWSER:-0}" == "1" ]]; then
        # The UI fixture renders a panel and calls its own Python backend, so the browser gate
        # exercises packaging, discovery, IPC and rendering together.
        install_fixture ci-echo-ui
        start_daemon
        browser_gate
        if [[ "${ZERODECK_RUNTIME_PLAYWRIGHT:-0}" == "1" ]]; then
            ZERODECK_E2E_URL="${base}" pnpm --dir frontend exec playwright test
        fi
        stop_daemon
    fi

    install_fixture ci-echo-failing
    start_daemon
    smoke fail
    stop_daemon

    # Verify the ELF symbol-version ABI floor of the packaged binaries against the runtime base.
    # (`Dockerfile` also runs this gate on all 7 binaries inside `blood-builder`.)
    mkdir -p "${work}/symbol-bins/usr/local/bin" "${work}/symbol-bins/usr/local/lib/zerodeck/bin"
    extract_layer="$(docker create "{{ image }}")"
    for bin_rel in \
        usr/local/bin/zerodeckd \
        usr/local/bin/zerodeck \
        usr/local/lib/zerodeck/bin/zerodeckctl \
        usr/local/lib/zerodeck/bin/zerodeck-install \
        usr/local/lib/zerodeck/bin/zerodeck-recover; do
        docker cp "${extract_layer}:/${bin_rel}" "${work}/symbol-bins/${bin_rel}"
    done
    docker rm "${extract_layer}" >/dev/null
    extract_layer=""
    if [[ "{{ native }}" == "true" ]]; then
        just _check-symbol-floor \
            "${work}/symbol-bins/usr/local/bin/zerodeckd" \
            "${work}/symbol-bins/usr/local/bin/zerodeck" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeckctl" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-install" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-recover"
    else
        docker run --rm \
            -v "${PWD}/.blood/bin/zerodeck-policy:/zerodeck-policy:ro" \
            -v "${work}/symbol-bins:/symbol-bins:ro" \
            --entrypoint /zerodeck-policy "{{ blood_image }}" \
            symbol-floor \
            /symbol-bins/usr/local/bin/zerodeckd \
            /symbol-bins/usr/local/bin/zerodeck \
            /symbol-bins/usr/local/lib/zerodeck/bin/zerodeckctl \
            /symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-install \
            /symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-recover
    fi

    just _dist all "{{ tag }}" "{{ image }}"
    image_arch="$(docker image inspect --format '{{{{.Architecture}}' "{{ image }}")"
    case "${image_arch}" in
        amd64) arch_name=x86_64 ;;
        arm64) arch_name=aarch64 ;;
        *) arch_name="${image_arch}" ;;
    esac
    just _test-release-package "dist/zerodeck-{{ tag }}-linux-${arch_name}.tar.gz"
    if [[ "${arch_name}" == "x86_64" ]]; then
        just _test-release-package "dist/zerodeck-{{ tag }}-linux-x86_64.managed.tar.gz"
        just verify-managed-image "{{ image }}" "dist/zerodeck-{{ tag }}-linux-x86_64.managed.tar.gz"
    else
        echo "warning: the managed archive is only built for linux-x86_64; skipping it on ${arch_name}"
    fi


# ─── Implementations (run where the public recipe decided: container or native) ─────────────────

[private]
_check: _blood-lint _blood-test _dto-check _blood-build _release-security-check _docs-links _py-lint _py-test _deps _fe-lint _fe-fmt-check _fe-build _fe-build-e2e _fe-test _website-lint _website-check _website-test _release-script-checks

[private]
_fmt: _deps
    pnpm --dir frontend format
    pnpm exec biome format --write website

[private]
_shellcheck:
    docker run --rm -v "$PWD:/repo:ro" -w /repo {{ shellcheck_image }} \
        -x -P scripts -f gcc \
        scripts/dev scripts/dev.sh scripts/lib/*.sh scripts/tests/website-smoke.sh tools/*.sh \
        deploy/update/install.sh deploy/update/uninstall.sh deploy/update/tests/*.sh

[private]
_check-repo-rules:
    {{ dev }} bash -c 'python3 tools/check-repo-rules.py && python3 tools/test-check-repo-rules.py'

[private]
_audit-deps:
    pnpm audit --prod --audit-level=high

[private]
_dev-smoke:
    bash scripts/tests/dev-smoke.sh

[private]
_blood-lint: _policy-check
    {{ blood }} blood check

[private]
_blood-build-policy:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build policy.main -o .blood/bin/zerodeck-policy

[private]
_blood-test: _blood-build-policy
    {{ blood }} ./.blood/bin/zerodeck-policy test-gate --engine native
    # `blood test --engine vm` across the whole workspace refuses host-effect tests and tests
    # above Blood's 64 MiB VM byte cap (exit 2). `BLOOD_TEST_VM=1` makes test-gate select pure
    # packages (caps: [] / test_caps: [] / no FFI) and invoke `blood test --engine vm` explicitly.
    {{ blood }} env BLOOD_TEST_VM=1 ./.blood/bin/zerodeck-policy test-gate

[private]
_blood-build-release:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build release.main -o .blood/bin/zerodeck-release

[private]
_blood-build-bench:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build --release --opt z bench.main -o .blood/bin/zerodeck-bench

[private]
_blood-build-dev:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build dev.main -o .blood/bin/zerodeck-dev

[private]
_blood-build:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build daemon.main -o .blood/bin/zerodeckd
    {{ blood }} blood build zerodeck_cli.main -o .blood/bin/zerodeck
    {{ blood }} blood build controller.main -o .blood/bin/zerodeckctl
    {{ blood }} blood build installer.main -o .blood/bin/zerodeck-install
    {{ blood }} blood build recover.main -o .blood/bin/zerodeck-recover
    {{ blood }} blood build release.main -o .blood/bin/zerodeck-release
    {{ blood }} blood build signer.main -o .blood/bin/zerodeck-signer

[private]
_dto-check:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} rm -rf .blood/dto-gen-out
    {{ blood }} blood build dto_gen.main -o .blood/bin/zerodeck-dto-gen
    {{ blood }} ./.blood/bin/zerodeck-dto-gen
    {{ blood }} bash -lc 'set -euo pipefail; expected="$(( $(find contracts/dto -maxdepth 1 -type f -name "*.json" | wc -l | tr -d " ") + 1 ))"; golden="$(find frontend/src/protocol/generated -maxdepth 1 -type f -name "*.ts" | wc -l | tr -d " ")"; generated="$(find .blood/dto-gen-out -maxdepth 1 -type f -name "*.ts" | wc -l | tr -d " ")"; test "${golden}" = "${expected}"; test "${generated}" = "${expected}"; diff -ru frontend/src/protocol/generated .blood/dto-gen-out'

[private]
_dto-update:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} rm -rf .blood/dto-gen-out
    {{ blood }} blood build dto_gen.main -o .blood/bin/zerodeck-dto-gen
    {{ blood }} ./.blood/bin/zerodeck-dto-gen
    {{ blood }} bash -lc 'set -euo pipefail; find frontend/src/protocol/generated -maxdepth 1 -type f -name "*.ts" -delete; cp .blood/dto-gen-out/*.ts frontend/src/protocol/generated/'

[private]
_test-lifecycle:
    {{ blood }} blood pkg fetch
    {{ blood }} bash -lc 'set -euo pipefail; mapfile -t pkgs < <(find packages/lifecycle -mindepth 2 -maxdepth 2 -name package.blood | sed "s|/package.blood$||" | sort); test "${#pkgs[@]}" -gt 0; exec blood test --engine native apps/installer apps/recover "${pkgs[@]}"'

[private]
_test-qualification:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "${ZERODECK_LIFECYCLE_ALLOW_NON_X86_64:-0}" != "1" ]]; then
        [[ "$(uname -s)" == "Linux" && "$(uname -m)" == "x86_64" ]] || {
            echo "error: release qualification requires linux/x86_64, got $(uname -s)/$(uname -m)" >&2
            exit 1
        }
    else
        echo "warning: non-x86_64 qualification override is set; evidence is not release-qualifying" >&2
    fi
    [[ -n "${ZERODECK_LIFECYCLE_MANUAL:-}" && -n "${ZERODECK_LIFECYCLE_MANAGED:-}" ]] || {
        echo "error: set ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED to candidate archive paths" >&2
        exit 1
    }
    [[ -n "${ZERODECK_LIFECYCLE_MANUAL_SHA256:-}" && -n "${ZERODECK_LIFECYCLE_MANAGED_SHA256:-}" ]] || {
        echo "error: set ZERODECK_LIFECYCLE_MANUAL_SHA256 and ZERODECK_LIFECYCLE_MANAGED_SHA256 from signed evidence" >&2
        exit 1
    }
    result_dir="${ZERODECK_LIFECYCLE_RESULT_DIR:-dist}"
    workspace_owner="$(stat -c '%u:%g' /workspace)"
    missing_dirs=()
    probe="${result_dir}"
    while [[ "${probe}" != "/" && ! -e "${probe}" ]]; do
        missing_dirs+=("${probe}")
        probe="$(dirname "${probe}")"
    done
    mkdir -p "${result_dir}"
    if [[ "$(id -u)" -eq 0 ]]; then
        for directory in "${missing_dirs[@]}"; do
            chown "${workspace_owner}" "${directory}"
        done
    fi
    rm -f "${result_dir}/lifecycle-result.json"
    {{ blood }} blood pkg fetch
    {{ blood }} blood test --engine native apps/installer -k "qualification packaged lifecycle"
    [[ -f "${result_dir}/lifecycle-result.json" ]] || {
        echo "error: the packaged lifecycle harness produced no ${result_dir}/lifecycle-result.json" >&2
        exit 1
    }
    if [[ "$(id -u)" -eq 0 ]]; then
        chown "${workspace_owner}" "${result_dir}/lifecycle-result.json"
    fi

[private]
_test-recovery:
    {{ blood }} blood pkg fetch
    {{ blood }} blood test --engine native apps/recover packages/lifecycle/recover_reader packages/lifecycle/journal

[private]
_test-privileged:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "$(id -u)" -ne 0 ]]; then
        echo "error: privileged tests require root; run \`just test-privileged\` from the host" >&2
        exit 1
    fi
    blood pkg fetch
    mkdir -p .blood/bin
    blood build daemon.main -o .blood/bin/zerodeckd
    bash deploy/update/tests/security_w4_p0_02_cwd_probe.sh
    blood test --engine native

[private]
_release-scripts: _release-script-checks
    {{ blood }} blood pkg fetch
    {{ blood }} blood test --engine native apps/release

[private]
_release-security-check:
    {{ blood }} bash deploy/update/tests/security_w4_install_manifest_binding.sh

[private]
_release-script-checks:
    bash deploy/update/tests/entrypoints.sh
    bash deploy/update/tests/install-local-e2e.sh
    bash deploy/update/tests/release.sh --self-test

[private]
_docs-links: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release docs-links check . --require README.md --require docs/README.md --require docs/guides/steamdeck.md

[private]
_sync-release-locks: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release versions sync

[private]
_changelog from to *args: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release changelog --from "{{ from }}" --to "{{ to }}" {{ args }}

[private]
_check-release-versions: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release versions check

[private]
_py-test:
    PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=hosts/python python3 -m unittest discover -s hosts/python/tests -v

# The dev image ships pinned ruff + pyright; natively, fall back to `uv tool run`, else skip.
[private]
_py-lint:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v ruff >/dev/null 2>&1 && command -v pyright >/dev/null 2>&1; then
        ruff check hosts/python
        pyright --project hosts/python
    elif [[ -z "${ZERODECK_IN_CONTAINER:-}" ]] && command -v uv >/dev/null 2>&1; then
        uv tool run ruff check hosts/python
        uv tool run pyright --project hosts/python
    elif [[ -z "${ZERODECK_IN_CONTAINER:-}" ]]; then
        echo "warning: ruff/pyright (or uv) not found; skipping Python lint (\`just check\` in Docker runs it)" >&2
    else
        echo "error: ruff/pyright missing from the dev image" >&2
        exit 1
    fi

[private]
_graph *args:
    #!/usr/bin/env bash
    set -euo pipefail
    {{ blood }} blood pkg fetch >&2
    {{ blood }} mkdir -p .blood/bin >&2
    {{ blood }} blood build policy.main -o .blood/bin/zerodeck-policy >&2
    {{ blood }} ./.blood/bin/zerodeck-policy graph --json {{ args }}

[private]
_policy-check: _blood-build-release _blood-build-policy
    {{ blood }} ./.blood/bin/zerodeck-policy graph
    {{ blood }} ./.blood/bin/zerodeck-policy license
    {{ blood }} ./.blood/bin/zerodeck-policy symbol-floor ./.blood/bin/zerodeck-policy ./.blood/bin/zerodeck-release
    {{ blood }} ./.blood/bin/zerodeck-release versions check

[private]
_check-policy: _policy-check
    {{ blood }} ./.blood/bin/zerodeck-release website badge --check

[private]
[positional-arguments]
_check-symbol-floor *args: _blood-build-policy
    {{ blood }} ./.blood/bin/zerodeck-policy symbol-floor "$@"

[private]
_check-sysroot-sync: _blood-build-policy
    {{ blood }} ./.blood/bin/zerodeck-policy sysroot-sync

# Versions that must agree across files (Dependabot and humans only ever bump one of them).
[private]
_toolchain-sync: _blood-build-release
    #!/usr/bin/env bash
    set -euo pipefail
    fail=0
    expect() { # <what> <expected> <actual...>
        local what="$1" want="$2"; shift 2
        for got in "$@"; do
            if [[ "${got}" != "${want}" ]]; then
                echo "error: ${what}: expected ${want}, found ${got}" >&2
                fail=1
            fi
        done
    }
    {{ blood }} ./.blood/bin/zerodeck-release pin check
    blood="$({{ blood }} ./.blood/bin/zerodeck-release pin show version)"
    ubuntu_main="$(sed -nE 's/^FROM[[:space:]]+(ubuntu:[^[:space:]]+)[[:space:]]+AS[[:space:]]+blood$/\1/p' Dockerfile | head -n1)"
    ubuntu_blood="$(sed -nE 's/^FROM[[:space:]]+(ubuntu:[^[:space:]]+)([[:space:]]|$).*/\1/p' tools/blood/Dockerfile | head -n1)"
    if [[ -z "${ubuntu_main}" ]]; then
        echo "error: Dockerfile has no ubuntu base image for stage blood" >&2
        fail=1
    elif [[ -z "${ubuntu_blood}" ]]; then
        echo "error: tools/blood/Dockerfile has no ubuntu base image" >&2
        fail=1
    else
        expect "Dockerfile blood Ubuntu base vs tools/blood/Dockerfile" "${ubuntu_main}" "${ubuntu_blood}"
    fi
    # `gh` pins live in both Dockerfiles (dev image and Blood release stage); keep them in sync.
    gh_version_main="$(sed -n 's/^ARG GH_VERSION=//p' Dockerfile | head -n1)"
    gh_version_blood="$(sed -n 's/^ARG GH_VERSION=//p' tools/blood/Dockerfile | head -n1)"
    gh_amd64_main="$(sed -n 's/^ARG GH_SHA256_AMD64=//p' Dockerfile | head -n1)"
    gh_amd64_blood="$(sed -n 's/^ARG GH_SHA256_AMD64=//p' tools/blood/Dockerfile | head -n1)"
    gh_arm64_main="$(sed -n 's/^ARG GH_SHA256_ARM64=//p' Dockerfile | head -n1)"
    gh_arm64_blood="$(sed -n 's/^ARG GH_SHA256_ARM64=//p' tools/blood/Dockerfile | head -n1)"
    if [[ -z "${gh_version_main}" || -z "${gh_version_blood}" ]]; then
        echo "error: Dockerfiles must declare ARG GH_VERSION" >&2
        fail=1
    else
        expect "GH_VERSION Dockerfile vs tools/blood/Dockerfile" "${gh_version_main}" "${gh_version_blood}"
    fi
    if [[ -z "${gh_amd64_main}" || -z "${gh_amd64_blood}" ]]; then
        echo "error: Dockerfiles must declare ARG GH_SHA256_AMD64" >&2
        fail=1
    else
        expect "GH_SHA256_AMD64 Dockerfile vs tools/blood/Dockerfile" "${gh_amd64_main}" "${gh_amd64_blood}"
    fi
    if [[ -z "${gh_arm64_main}" || -z "${gh_arm64_blood}" ]]; then
        echo "error: Dockerfiles must declare ARG GH_SHA256_ARM64" >&2
        fail=1
    else
        expect "GH_SHA256_ARM64 Dockerfile vs tools/blood/Dockerfile" "${gh_arm64_main}" "${gh_arm64_blood}"
    fi
    for gh_sha in "${gh_amd64_main}" "${gh_arm64_main}"; do
        if [[ ! "${gh_sha}" =~ ^[0-9a-f]{64}$ ]]; then
            echo "error: Dockerfile has an invalid gh SHA-256 digest: ${gh_sha}" >&2
            fail=1
        fi
    done
    pnpm="$(sed -n 's/.*"packageManager": "pnpm@\([^"]*\)".*/\1/p' package.json)"
    expect "Dockerfile pnpm vs package.json packageManager" "${pnpm}" \
        $(grep -oE 'pnpm@[0-9][0-9.]*' Dockerfile | cut -d@ -f2) \
        "$(sed -n 's/^ARG PNPM_VERSION=//p' Dockerfile)"
    expect "just in workflows vs Dockerfile JUST_VERSION" "$(sed -n 's/^ARG JUST_VERSION=//p' Dockerfile)" \
        $(grep -rhoE 'just@[0-9][0-9.]*' .github | cut -d@ -f2)
    playwright="$(sed -n 's/^ARG PLAYWRIGHT_VERSION=//p' Dockerfile)"
    expect "website @playwright/test catalog vs Dockerfile PLAYWRIGHT_VERSION" "${playwright}" \
        "$(sed -n 's/^  "@playwright\/test": \^//p' pnpm-workspace.yaml)"
    # Pagefind standalone indexer pin: tools/website-assets/pagefind.env is the source for the
    # Dockerfile toolchain ARGs and the user-space fallback in tools/website-assets/pagefind.sh.
    pagefind_env="tools/website-assets/pagefind.env"
    if [[ ! -f "${pagefind_env}" ]]; then
        echo "error: missing ${pagefind_env}" >&2
        fail=1
    else
        pagefind_version="$(sed -n 's/^PAGEFIND_VERSION=//p' "${pagefind_env}" | head -n1)"
        pagefind_amd64="$(sed -n 's/^PAGEFIND_SHA256_AMD64=//p' "${pagefind_env}" | head -n1)"
        pagefind_arm64="$(sed -n 's/^PAGEFIND_SHA256_ARM64=//p' "${pagefind_env}" | head -n1)"
        expect "Dockerfile PAGEFIND_VERSION vs ${pagefind_env}" "${pagefind_version}" \
            "$(sed -n 's/^ARG PAGEFIND_VERSION=//p' Dockerfile | head -n1)"
        expect "Dockerfile PAGEFIND_SHA256_AMD64 vs ${pagefind_env}" "${pagefind_amd64}" \
            "$(sed -n 's/^ARG PAGEFIND_SHA256_AMD64=//p' Dockerfile | head -n1)"
        expect "Dockerfile PAGEFIND_SHA256_ARM64 vs ${pagefind_env}" "${pagefind_arm64}" \
            "$(sed -n 's/^ARG PAGEFIND_SHA256_ARM64=//p' Dockerfile | head -n1)"
        for digest in "${pagefind_amd64}" "${pagefind_arm64}"; do
            if [[ ! "${digest}" =~ ^[0-9a-f]{64}$ ]]; then
                echo "error: ${pagefind_env} has an invalid Pagefind SHA-256 digest: ${digest}" >&2
                fail=1
            fi
        done
    fi
    # Node.js tarball pin: tools/node-toolchain.env is the source for `scripts/dev` user-space
    # downloads and must match the ARGs checked by the frontend-build stage.
    node_env="tools/node-toolchain.env"
    if [[ ! -f "${node_env}" ]]; then
        echo "error: missing ${node_env}" >&2
        fail=1
    else
        node_version="$(sed -n 's/^NODE_VERSION=//p' "${node_env}" | head -n1)"
        node_amd64="$(sed -n 's/^NODE_SHA256_AMD64=//p' "${node_env}" | head -n1)"
        node_arm64="$(sed -n 's/^NODE_SHA256_ARM64=//p' "${node_env}" | head -n1)"
        expect "Dockerfile frontend-build NODE_VERSION vs ${node_env}" "${node_version}" \
            "$(sed -n 's/^ARG NODE_VERSION=//p' Dockerfile | head -n1)"
        expect "Dockerfile frontend-build NODE_SHA256_AMD64 vs ${node_env}" "${node_amd64}" \
            "$(sed -n 's/^ARG NODE_SHA256_AMD64=//p' Dockerfile | head -n1)"
        expect "Dockerfile frontend-build NODE_SHA256_ARM64 vs ${node_env}" "${node_arm64}" \
            "$(sed -n 's/^ARG NODE_SHA256_ARM64=//p' Dockerfile | head -n1)"
        for digest in "${node_amd64}" "${node_arm64}"; do
            if [[ ! "${digest}" =~ ^[0-9a-f]{64}$ ]]; then
                echo "error: ${node_env} has an invalid Node SHA-256 digest: ${digest}" >&2
                fail=1
            fi
        done
        expect "web-deps Node major vs ${node_env}" "${node_version%%.*}" \
            "$(sed -nE 's/^[[:space:]]*node-version:[[:space:]]*([0-9]+)[[:space:]]*$/\1/p' .github/actions/web-deps/action.yml | head -n1)"
        expect "web-deps pnpm version vs package.json packageManager" "${pnpm}" \
            "$(sed -nE 's/^[[:space:]]*version:[[:space:]]*([0-9][0-9.]*)[[:space:]]*$/\1/p' .github/actions/web-deps/action.yml | head -n1)"
    fi
    # Every pinned third-party image in this justfile must carry a sha256 digest, and the Debian
    # image must match the Dockerfile glibc-sysroot base.
    while IFS= read -r pinned; do
        if [[ ! "${pinned}" =~ @sha256:[0-9a-f]{64}$ ]]; then
            echo "error: justfile image pin is not digest-pinned: ${pinned}" >&2
            fail=1
        fi
    done < <(sed -nE 's/^[a-z0-9_]+_image := "([^"]+)"$/\1/p' justfile)
    debian_just="$(sed -nE 's/^debian_bookworm_slim_image := "([^"]+)"$/\1/p' justfile | head -n1)"
    debian_df="$(sed -nE 's/^FROM[[:space:]]+(debian:bookworm-slim@sha256:[0-9a-f]+)[[:space:]]+AS[[:space:]]+glibc-sysroot$/\1/p' Dockerfile | head -n1)"
    expect "justfile Debian image vs Dockerfile glibc-sysroot base" "${debian_df}" "${debian_just}"
    # ARM64 native images are not supported yet; both Dockerfiles must say so plainly.
    for df in Dockerfile tools/blood/Dockerfile; do
        if ! grep -q 'linux/arm64 native images are not supported yet' "${df}"; then
            echo "error: ${df} must state that linux/arm64 native images are not supported yet" >&2
            fail=1
        fi
    done
    # Every external base image is pinned by digest; stage-to-stage references have no `:` or `/`.
    for df in Dockerfile tools/blood/Dockerfile; do
        while read -r image; do
            if [[ "${image}" == *[:/]* && "${image}" != *@sha256:* ]]; then
                echo "error: ${df} base image is not pinned by digest: ${image}" >&2
                fail=1
            fi
        done < <(sed -nE 's/^FROM[[:space:]]+([^[:space:]]+).*/\1/p' "${df}")
    done
    [[ "${fail}" -eq 0 ]] && echo "toolchain pins in sync (blood ${blood}, pnpm ${pnpm}, node ${node_version:-missing}, pagefind ${pagefind_version:-missing}, ${ubuntu_main})"
    exit "${fail}"

[private]
_deps:
    pnpm install --frozen-lockfile --config.confirmModulesPurge=false

[private]
_fe-deps-filtered:
    pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false

[private]
_website-deps:
    if [[ "${ZERODECK_DEPS_READY:-0}" != "1" ]]; then pnpm install --frozen-lockfile --filter zerodeck --filter ".>@biomejs/biome" --config.confirmModulesPurge=false; fi

[private]
_fe-knip:
    pnpm --dir frontend unused

[private]
_fe-arch:
    pnpm --dir frontend arch

[private]
_fe-governance: _fe-knip _fe-arch

[private]
_fe-lint: _fe-governance
    pnpm --dir frontend lint
    pnpm --dir frontend typecheck

[private]
_fe-fmt-check:
    pnpm --dir frontend format:check

[private]
_website-lint:
    pnpm exec biome check website

[private]
_website-check: _website-blood-build _website-blood-search _website-blood-check-dist _website-blood-probe

[private]
_website-test:
    node --test website/tests/dist.test.ts website/tests/brand.test.ts
    pnpm exec playwright test --config website/playwright.config.ts

[private]
_website-smoke:
    bash scripts/tests/website-smoke.sh

[private]
_fe-build:
    pnpm --dir frontend build

[private]
_fe-build-e2e:
    pnpm --dir frontend build:e2e

[private]
_browser-smoke base: _bench-build
    if [[ -z "${CHROME_PATH:-}" && -n "${PLAYWRIGHT_BROWSERS_PATH:-}" ]]; then chrome="$(find "${PLAYWRIGHT_BROWSERS_PATH}" -type f \( -name chrome -o -name headless_shell \) -print -quit 2>/dev/null || true)"; [[ -z "${chrome}" ]] || export CHROME_PATH="${chrome}"; fi
    ./.blood/bin/zerodeck-bench browser-smoke "{{ base }}"

[private]
_fe-test:
    pnpm --dir frontend test

[private]
_qam-probe *args:
    pnpm --dir frontend exec node scripts/qam-probe.ts {{args}}

[private]
_fuzz target seconds: _blood-build-policy
    {{ blood }} ./.blood/bin/zerodeck-policy fuzz-gate --label "{{ target }} (fuzz)" -- blood test --no-color --fuzz {{ seconds }}s "{{ target }}"

[private]
_fuzz-all seconds: _blood-build-policy
    #!/usr/bin/env bash
    set -euo pipefail
    # The pinned Blood release does not combine --seeds and --fuzz; targets with seed-only tests get a
    # --seeds START:COUNT lane alongside the VM --fuzz lane. Every lane runs independently so
    # a refusal or failure in one lane never hides the others.
    lanes=(
        "apps/cli|seeds|1:4"
        "apps/cli|fuzz|{{ seconds }}s"
        "apps/installer|seeds|1:4"
        "apps/installer|fuzz|{{ seconds }}s"
        "apps/policy|seeds|1:4"
        "apps/policy|fuzz|{{ seconds }}s"
        "packages/terminal|seeds|1:4"
        "packages/terminal|fuzz|{{ seconds }}s"
        "packages/platform/archives|seeds|1:8"
        "packages/platform/archives|fuzz|{{ seconds }}s"
        "packages/runtime/ws_session|fuzz|{{ seconds }}s"
    )
    failed=()
    passed=()
    for entry in "${lanes[@]}"; do
        IFS='|' read -r package mode arg <<< "${entry}"
        if [[ "${mode}" == "seeds" ]]; then
            flag="--seeds"
        else
            flag="--fuzz"
        fi
        label="${package} (${mode})"
        echo "::group::fuzz ${label}"
        if {{ blood }} ./.blood/bin/zerodeck-policy fuzz-gate --label "${label}" -- blood test --no-color "${flag}" "${arg}" "${package}"; then
            passed+=("${label}")
        else
            echo "error: fuzz lane failed: ${label}" >&2
            failed+=("${label}")
        fi
        echo "::endgroup::"
    done
    echo "fuzz-all summary: passed=${#passed[@]} failed=${#failed[@]}"
    if [[ ${#passed[@]} -gt 0 ]]; then
        echo "  passed: ${passed[*]}"
    fi
    if [[ ${#failed[@]} -gt 0 ]]; then
        echo "  failed: ${failed[*]}" >&2
        exit 1
    fi
