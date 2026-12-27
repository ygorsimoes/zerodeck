# ZeroDeck task runner. Run `just` to list recipes.
#
# Docker is the default: each recipe below runs inside the pinned `dev` container (see compose.yaml
# and the `dev` stage in the Dockerfile) or, for Blood-only checks, the pinned
# `zerodeck-blood-dev:0.0.24` image (see tools/blood/Dockerfile). To run on this machine's own
# toolchain instead, set ZERODECK_NATIVE=1 (e.g. `ZERODECK_NATIVE=1 just check`).
#
# Each public recipe forwards to a private `_recipe` that holds the actual commands, so the logic is
# written once and runs identically in the container, natively, and in CI.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Build the dev image as the host user, so files written into the checkout keep their owner.
export DEV_UID := `id -u`
export DEV_GID := `id -g`

# `true` when recipes must run here: opted in, or already inside the dev container.
native := if env("ZERODECK_NATIVE", "") =~ '^(1|true|yes)$' { "true" } else if env("ZERODECK_IN_CONTAINER", "") != "" { "true" } else { "false" }

# Prefix that runs a command in the dev container (`-T` without a terminal, as in CI).
dev := if native == "true" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) dev" }

# Prefix that runs a command in the root `privileged-test` container (`-T` without a terminal, as
# in CI). Root-only suites always use Docker outside a container, even with ZERODECK_NATIVE=1.
prv := if env("ZERODECK_IN_CONTAINER", "") != "" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) privileged-test" }

# Prefix that runs a Blood command in the pinned Blood dev image (`tools/blood/Dockerfile`).
# The image has no `just`, so the wrapper calls `docker run` directly. Inside the dev container
# (`ZERODECK_IN_CONTAINER=1`) or with ZERODECK_NATIVE=1 the local Blood toolchain is used.
blood_image := env("ZERODECK_BLOOD_IMAGE", "zerodeck-blood-dev:0.0.24")
# The wrapper creates the host cache directory (owned by the invoking user) before Docker binds
# it; otherwise Docker creates a missing bind source as root and Blood rejects it for `--user`.
blood := if native == "true" { "" } else { "bash -c 'mkdir -p \"$0\" && exec docker run --rm --user \"${DEV_UID}:${DEV_GID}\" -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -e GH_TOKEN -e GITHUB_TOKEN -e GITHUB_REPOSITORY -e GITHUB_API_URL -e IMMUTABLE_RELEASES_CONFIRMED -e ZERODECK_API_BASE -e ZERODECK_UPLOAD_BASE -e ZERODECK_PREVIEW_PUBLIC_KEY -e GH_BIN -e ZERODECK_LIFECYCLE_MANUAL -e ZERODECK_LIFECYCLE_MANAGED -e ZERODECK_LIFECYCLE_MANUAL_SHA256 -e ZERODECK_LIFECYCLE_MANAGED_SHA256 -e ZERODECK_LIFECYCLE_PROFILE -e ZERODECK_LIFECYCLE_TAG -e ZERODECK_LIFECYCLE_RESULT_DIR -e ZERODECK_LIFECYCLE_ALLOW_NON_X86_64 -v \"$PWD:/workspace\" -v \"${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood\" -w /workspace " + blood_image + " \"$@\"' \"${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}\"" }

# Python versions the worker host supports: 3.10 is the `requires-python` floor; the rest cover
# SteamOS and newer hosts.
python_versions := "3.10 3.11 3.12 3.13"

[private]
default:
    @just --list --unsorted

# ─── Everyday ────────────────────────────────────────────────────────────────────────────────────

# Build the dev images and install workspace dependencies (rerun after toolchain changes)
[group('dev')]
setup:
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    {{ if native == "true" { "true" } else { "docker compose build dev" } }}
    {{ if native == "true" { "true" } else { "docker build --build-arg DEV_UID=\"${DEV_UID}\" --build-arg DEV_GID=\"${DEV_GID}\" -t " + blood_image + " -f tools/blood/Dockerfile tools/blood" } }}
    {{ dev }} just _deps

# Core checks before a PR: Blood checks/tests/builds, lints, Python/frontend/website (CI jobs blood/python/frontend/website)
[group('dev')]
check:
    {{ dev }} just _check
# Everything CI runs except fuzzing and coverage: check + Python matrix + infra lint + smoke +
# root-only tests
[group('dev')]
ci: check py-matrix lint-infra test-lifecycle test-recovery smoke test-privileged

# Format frontend code
[group('dev')]
fmt:
    {{ dev }} just _fmt

# Lint everything without running tests
[group('dev')]
lint:
    {{ dev }} just _blood-lint _py-lint _deps _fe-lint

# Run every test suite (Blood native + VM, Python worker host, frontend)
[group('dev')]
test:
    {{ dev }} just _blood-test _py-test _fe-test

# QAM unit and contract tests
[group('checks')]
test-qam:
    {{ dev }} just _test-qam

# Lifecycle: installer, host transaction, recovery journal and activation Blood suites
[group('checks')]
test-lifecycle:
    {{ dev }} just _test-lifecycle

# Qualify exact packaged archives (set ZERODECK_LIFECYCLE_MANUAL/MANAGED to /workspace paths).
# The packaged lifecycle harness requires root, so it runs in the compose privileged-test service.
[group('checks')]
test-qualification:
    {{ prv }} just _test-qualification

# Independent recovery journal and zerodeck-recover tests
[group('checks')]
test-recovery:
    {{ dev }} just _test-recovery

# Run zerodeckd from source on 127.0.0.1:1337, using ./.dev-homebrew as its home
[group('dev')]
dev:
    {{ if native == "true" { "UNPRIVILEGED_PATH=\"$PWD/.dev-homebrew\" PYTHONPATH=hosts/python ZERODECK_FRONTEND_DIR=\"$PWD/frontend/dist\" blood run daemon.main" } else { "docker compose run --rm --service-ports daemon" } }}

# Probe Steam's loopback CEF targets (development only; not part of the release)
[group('dev')]
qam-probe *args:
    {{ dev }} just _qam-probe {{args}}

# Open a shell in the dev container (`just` works inside it, natively)
[group('dev')]
shell:
    docker compose run --rm dev bash

# Remove dev containers and their cached volumes (Blood, node_modules)
[group('dev')]
clean:
    docker compose --profile dev --profile fuzz --profile privileged down --volumes --remove-orphans

# ─── Focused checks (one per CI job) ─────────────────────────────────────────────────────────────

# Blood: workspace check, graph/version policy, DTO parity, native/VM tests and 7 app builds
[group('checks')]
check-blood:
    just _blood-lint
    just _blood-test
    just _dto-check
    just _blood-build
    just _release-security-check

# Protocol DTO bindings: regenerate 44 TS files and compare byte-for-byte with the committed goldens
[group('checks')]
check-protocol:
    just _dto-check

# Regenerate committed TypeScript bindings from contracts/dto/*.json
[group('checks')]
update-protocol:
    just _dto-update

# Package graph, capabilities, FFI/license policy, declared version markers and badge check
[group('checks')]
check-policy:
    {{ dev }} just _check-policy

# Python worker host: ruff, strict pyright, unit tests
[group('checks')]
check-python:
    {{ dev }} just _py-lint _py-test

# Frontend: biome, tsc, build, tests (isolated install for CI jobs)
[group('checks')]
check-frontend:
    {{ dev }} just _fe-deps-filtered _fe-lint _fe-build _fe-build-e2e _fe-test

# Website: typecheck, build, unit/E2E tests (isolated install for CI jobs)
[group('checks')]
check-website:
    {{ dev }} just _website-deps _website-lint _website-check _website-build _website-test

# Run the official website dev server
[group('dev')]
website:
    {{ if native == "true" { "pnpm --dir website dev" } else { "docker compose run --rm -p 127.0.0.1:${ZERODECK_WEBSITE_PORT:-4321}:4321 dev just _website-dev" } }}

[private]
_website-dev:
    pnpm --dir website dev

# Build the static website
[group('portal')]
website-build:
    {{ dev }} just _website-deps _website-build

# Preview the built website
[group('portal')]
website-preview:
    {{ dev }} just _website-preview

[private]
_website-preview:
    pnpm --dir website preview --port 4321

# Run website unit and browser tests against the static build
[group('portal')]
test-website:
    {{ dev }} just _website-deps _website-build _website-test

# Python worker host tests on one interpreter, in the official python image (e.g. `just py-test-on 3.10`)
[group('checks')]
py-test-on version:
    docker run --rm --read-only --tmpfs /tmp --user "$DEV_UID:$DEV_GID" \
        -e PYTHONDONTWRITEBYTECODE=1 -e PYTHONPATH=/src/hosts/python \
        -v "$PWD/hosts/python:/src/hosts/python:ro" -w /src \
        "python:{{ version }}-slim-bookworm" \
        python -m unittest discover -s hosts/python/tests -v

# Python worker host tests on every supported interpreter
[group('checks')]
py-matrix:
    for v in {{ python_versions }}; do just py-test-on "$v"; done

# Documentation links: relative paths, local anchors and required pages (also checks the archive set)
[group('checks')]
docs-links:
    {{ dev }} just _docs-links

# Release tooling: install/uninstall entrypoints, git-cliff baseline and Blood apps/release tests
[group('checks')]
check-release:
    {{ dev }} just _release-scripts

# Release shell scripts: install/uninstall entrypoints and git-cliff baseline (CI python job; the
# blood job already runs the Blood apps/release suite natively)
[group('checks')]
check-release-scripts:
    {{ dev }} just _release-script-checks

# Browser smoke against a running daemon with headless Chrome in the dev container (exits 77 if Chrome is absent)
[group('checks')]
browser-smoke base="http://127.0.0.1:1337":
    {{ dev }} just _browser-smoke "{{ base }}"

# Packaged Playwright suite against a running daemon, run in the dev container
[group('checks')]
browser-e2e base="http://127.0.0.1:1337":
    {{ dev }} env ZERODECK_E2E_URL="{{ base }}" pnpm --dir frontend exec playwright test

# Declared version markers across VERSION, Blood manifests, Python and frontend
[group('checks')]
check-release-versions:
    {{ dev }} just _check-release-versions

# After a manual version change: rewrite the declared version markers via Blood `apps/release`.
[group('checks')]
sync-release-locks:
    just _sync-release-locks

# Run the Blood release tool (`apps/release`, `.blood/bin/zerodeck-release`) in the pinned Blood dev image.
# Implemented commands: `versions check|sync|bump`, `archive validate|identity|mutate|pack`,
# `assets`, `body`, `package`, `manifest`, `plan`, `cut`, `candidate`, `tag`, `publish`,
# `attest`, `verify`, `verify-descriptor`, `verify-channel`, `sign-channel`, `update-channels`,
# `provenance verify-build|verify-qualification`, `qualify`, `verify-predicate`,
# `preview-prepare|preview-publish|preview-revoke|sign-preview-index|verify-preview-index`,
# `promote-image-aliases`, `docs-links`, `doctor`.
[group('runtime')]
[positional-arguments]
release *args:
    #!/usr/bin/env bash
    set -euo pipefail
    just _blood-build-release
    exec {{ blood }} ./.blood/bin/zerodeck-release "$@"

# Publish a Managed (or `--full`) preview for one approved same-repository PR.
[group('checks')]
preview pr *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    scope="managed"
    if [[ "{{ flags }}" == *"--full"* ]]; then scope="full"; fi
    gh workflow run preview.yml -f pr="{{ pr }}" -f scope="${scope}"
    gh run list --workflow preview.yml --limit 1

# Prepare/sign a preview descriptor or publish it (runs in the pinned Blood dev image). The private
# key is mounted read-only at a fixed container path; it never enters the workspace.
[group('runtime')]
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

[group('runtime')]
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

# Build release-qualification/v2 evidence from exact archives. The lifecycle harness must run from
# protected main and write the scenarios file; never pass arbitrary caller strings.
[group('checks')]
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

# Lint the infrastructure: version pins and sysroot sync, compose, workflows (actionlint, zizmor), Dockerfile (hadolint)
[group('checks')]
lint-infra: _toolchain-sync
    bash tools/check-sysroot-sync.sh
    docker compose config --quiet
    # actionlint 1.7.12 does not recognize GitHub's concurrency queue key (rhysd/actionlint#746).
    docker run --rm -v "$PWD:/repo:ro" -w /repo rhysd/actionlint:1.7.12 -color \
        -ignore 'unexpected key "queue" for "concurrency" section'
    docker run --rm -v "$PWD:/repo:ro" -w /repo ghcr.io/zizmorcore/zizmor:1.33.1 --offline --no-progress .
    docker run --rm -i -v "$PWD/.hadolint.yaml:/hadolint.yaml:ro" hadolint/hadolint:v2.15.1 \
        hadolint --config /hadolint.yaml - < Dockerfile

# Root-only tests (`privileged_*`: privilege drop, parent-death signal) in the root container
# (always Docker, even with ZERODECK_NATIVE=1; inside a container it runs directly and needs root)
[group('checks')]
test-privileged:
    {{ prv }} just _test-privileged

# Fuzz one package's seeded roots, e.g. `just fuzz packages/runtime/ws_session 120`
[group('checks')]
fuzz target="packages/runtime/ws_session" seconds="60":
    just _fuzz {{ target }} {{ seconds }}

# Fuzz every seeded package for the given number of seconds each
[group('checks')]
fuzz-all seconds="30":
    just _fuzz-all {{ seconds }}

# ─── Runtime image (what ships) ──────────────────────────────────────────────────────────────────

# Build the hardened runtime image (zerodeck:runtime)
[group('runtime')]
build:
    docker compose build zerodeckd

# Start the runtime container in the background on 127.0.0.1:1337
[group('runtime')]
up:
    mkdir -p .dev-homebrew
    docker compose up -d --build --wait zerodeckd

# Stop the runtime container
[group('runtime')]
down:
    docker compose down

# Follow the runtime container's logs
[group('runtime')]
logs:
    docker compose logs -f zerodeckd
# Start the runtime image, wait until healthy, probe /healthz from the host, stop it
[group('runtime')]
smoke *flags="--build":
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p .dev-homebrew
    trap 'docker compose down --timeout 5 >/dev/null 2>&1 || true' EXIT
    if ! docker compose up -d {{ flags }} --wait --wait-timeout 60 zerodeckd; then
        docker compose logs zerodeckd
        exit 1
    fi
    curl -fsS --retry 5 --retry-connrefused --retry-delay 1 \
        "http://127.0.0.1:${ZERODECK_PORT:-1337}/healthz"
    echo
    echo "smoke: zerodeckd is healthy"

# Package the manual/diagnostic tarball, the managed generation archive and SHA256SUMS from one
# runtime image into dist/. Set ZERODECK_BUILD_ID for a real release. Host-native: packaging pulls
# and inspects the runtime image through the host Docker daemon.
[group('runtime')]
dist tag image="zerodeck:runtime":
    just _dist all "{{ tag }}" "{{ image }}"

# Measure release startup, idle RSS/CPU and binary size against the documented budgets.
# Run with ZERODECK_NATIVE=1 for host-representative numbers.
[group('runtime')]
perf:
    just _perf

# Measure a controlled workload: one Python worker under repeated RPCs (latency, RSS, descriptors).
# Run with ZERODECK_NATIVE=1 for host-representative numbers.
[group('runtime')]
perf-workload:
    just _perf-workload
# Package only the managed generation archive (archive root: release.json, bin, python, frontend)
[group('runtime')]
dist-managed tag image="zerodeck:runtime":
    just _dist managed "{{ tag }}" "{{ image }}"

# Smoke the packaged runtime image (frontend, Python worker, authenticated endpoints) and validate
# the release archives built from that same image
[group('runtime')]
check-runtime tag image="zerodeck:runtime":
    just _check-runtime "{{ tag }}" "{{ image }}"

# Export only the browser test assets using the runtime build's pinned frontend dependencies.
[group('runtime')]
[positional-arguments]
build-browser-harness out_dir:
    just _build-browser-harness "$1"

[private]
[positional-arguments]
_build-browser-harness out_dir:
    docker buildx build --target browser-harness --output "type=local,dest=$1" .

# Validate the exact bytes of a release archive, its checksums and the failure/retry boundaries
[group('runtime')]
test-release-package archive:
    just _test-release-package "{{ archive }}"

# Re-sign the stable/beta/testing channel documents when a release changed or one is close to
# expiry. Runs in the pinned Blood dev image; the private key is mounted read-only at a fixed path.
[group('runtime')]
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

# Tag the image after the release workflow publishes it. Host-native on purpose: the command calls
# `docker buildx imagetools`, and the unprivileged dev container has no Docker socket.
[group('runtime')]
[positional-arguments]
promote-image-aliases repository tag digest image_version:
    just _promote-image-aliases "$@"

[private]
[positional-arguments]
_promote-image-aliases repository tag digest image_version: _blood-build-release
    ./.blood/bin/zerodeck-release --repo "{{ repository }}" promote-image-aliases --tag "{{ tag }}" --digest "{{ digest }}" --image-version "{{ image_version }}"

# Unpack a managed archive and require the packaged daemon to accept its embedded identity and
# importable Python worker host
[group('runtime')]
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
    mkdir -p .blood/bin
    {{ blood }} blood build --release daemon.main -o .blood/bin/zerodeckd
    bash deploy/perf/measure.sh .blood/bin/zerodeckd

[private]
_perf-workload:
    mkdir -p .blood/bin
    {{ blood }} blood build --release daemon.main -o .blood/bin/zerodeckd
    python3 deploy/perf/workload.py .blood/bin/zerodeckd

[private]
_test-release-package archive:
    bash deploy/update/tests/release.sh "{{ archive }}"

# The image must already be built and tagged; CI builds it in the required `docker` job.
[private]
_check-runtime tag image:
    #!/usr/bin/env bash
    set -euo pipefail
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
    cleanup() {
        local status=$?
        set +e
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
    # Run the pinned Node from the same Dockerfile line the build uses, in the daemon's network
    # namespace, so the smoke talks to the real loopback service without a host Node install.
    smoke() {
        local network="container:$(docker compose ps -q zerodeckd)"
        docker run --rm --network "${network}" \
            --mount "type=bind,source=${PWD}/deploy/update/tests,target=/smoke,readonly" \
            --entrypoint node "${node_image}" /smoke/runtime-smoke.mjs "${base}" "${expected}" "$1"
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
        ZERODECK_BROWSER_REQUIRED=1 node deploy/update/tests/browser-smoke.mjs "${base}"
    }
    node_image="$(awk '/^FROM node:/ { print $2; exit }' Dockerfile)"
    [[ -n "${node_image}" ]] || { echo "error: no pinned Node image in the Dockerfile" >&2; exit 1; }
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
    mkdir -p "${work}/symbol-bins"
    docker run --rm --entrypoint bash "{{ image }}" -c \
        'tar -C / -cf - usr/local/bin/zerodeckd usr/local/bin/zerodeck usr/local/lib/zerodeck/bin/zerodeckctl usr/local/lib/zerodeck/bin/zerodeck-install usr/local/lib/zerodeck/bin/zerodeck-recover' \
        | tar -C "${work}/symbol-bins" -xf -
    if [[ "{{ native }}" == "true" ]]; then
        just _check-symbol-floor \
            "${work}/symbol-bins/usr/local/bin/zerodeckd" \
            "${work}/symbol-bins/usr/local/bin/zerodeck" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeckctl" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-install" \
            "${work}/symbol-bins/usr/local/lib/zerodeck/bin/zerodeck-recover"
    else
        docker run --rm \
            -v "${PWD}/tools/check-symbol-floor.sh:/check-symbol-floor.sh:ro" \
            -v "${work}/symbol-bins:/symbol-bins:ro" \
            --entrypoint /check-symbol-floor.sh "{{ blood_image }}" \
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
_check: _blood-lint _blood-test _dto-check _blood-build _release-security-check _py-lint _py-test _deps _fe-lint _fe-build _fe-build-e2e _fe-test _website-lint _website-check _website-build _website-test _release-scripts _check-release-versions

[private]
_fmt: _deps
    pnpm exec biome format --write frontend website

[private]
_blood-lint: _policy-check
    {{ blood }} blood check

[private]
_blood-test:
    {{ blood }} blood pkg fetch
    {{ blood }} python3 tools/test-harness.py --engine native
    # `blood test --engine vm` across the whole workspace refuses the 277 host-effect tests and
    # 4 tests that hit Blood's 64 MiB VM byte cap (exit 2). `BLOOD_TEST_VM=1` runs the VM
    # lane for pure tests while keeping host-effect/native-only tests executed instead of refused.
    {{ blood }} env BLOOD_TEST_VM=1 python3 tools/test-harness.py

[private]
_blood-build-release:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build release.main -o .blood/bin/zerodeck-release

[private]
_blood-build-signer:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build signer.main -o .blood/bin/zerodeck-signer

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
    {{ blood }} bash -lc 'set -euo pipefail; golden="$(find frontend/src/protocol/generated -maxdepth 1 -type f -name "*.ts" | wc -l | tr -d " ")"; generated="$(find .blood/dto-gen-out -maxdepth 1 -type f -name "*.ts" | wc -l | tr -d " ")"; test "${golden}" = 44; test "${generated}" = 44; diff -ru frontend/src/protocol/generated .blood/dto-gen-out'

[private]
_dto-update:
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} rm -rf .blood/dto-gen-out
    {{ blood }} blood build dto_gen.main -o .blood/bin/zerodeck-dto-gen
    {{ blood }} ./.blood/bin/zerodeck-dto-gen
    {{ blood }} bash -lc 'set -euo pipefail; find frontend/src/protocol/generated -maxdepth 1 -type f -name "*.ts" -delete; cp .blood/dto-gen-out/*.ts frontend/src/protocol/generated/'

[private]
_test-qam:
    node --test frontend/tests/qam-*.test.ts frontend/tests/steam-*.test.ts

[private]
_test-lifecycle:
    {{ blood }} blood pkg fetch
    {{ blood }} blood test --engine native \
        apps/installer apps/recover \
        packages/lifecycle/activation packages/lifecycle/admin \
        packages/lifecycle/backup packages/lifecycle/boot_fs \
        packages/lifecycle/host packages/lifecycle/host_fs \
        packages/lifecycle/journal packages/lifecycle/journal_fs \
        packages/lifecycle/recover_reader packages/lifecycle/selection \
        packages/lifecycle/staging packages/lifecycle/trust \
        packages/lifecycle/trust_crypto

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
    {{ blood }} blood test --engine native apps/recover packages/lifecycle/recover_reader packages/lifecycle/journal packages/lifecycle/journal_fs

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
    bash deploy/update/tests/git_cliff_baseline.sh
    bash deploy/update/tests/release.sh --self-test

[private]
_docs-links: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release docs-links check . --require README.md --require docs/README.md --require docs/guides/steamdeck.md

[private]
_sync-release-locks: _blood-build-release
    {{ blood }} ./.blood/bin/zerodeck-release versions sync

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
_policy-check: _blood-build-release
    {{ blood }} blood pkg fetch
    {{ blood }} mkdir -p .blood/bin
    {{ blood }} blood build policy.main -o .blood/bin/zerodeck-policy
    {{ blood }} ./.blood/bin/zerodeck-policy graph
    {{ blood }} ./.blood/bin/zerodeck-policy license
    {{ blood }} ./.blood/bin/zerodeck-release versions check
    {{ blood }} python3 tools/test-check-symbol-floor.py

[private]
_check-policy: _policy-check
    node website/scripts/generate-badge.mjs --check

[private]
[positional-arguments]
_check-symbol-floor *args:
    {{ blood }} ./tools/check-symbol-floor.sh "$@"

# Versions that must agree across files (Dependabot and humans only ever bump one of them).
[private]
_toolchain-sync:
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
    blood="$(sed -n 's/.*toolchain: "\(.*\)".*/\1/p' workspace.blood | head -n1)"
    expect "Dockerfile BLOOD_VERSION vs workspace.blood toolchain" "${blood}" \
        "$(sed -n 's/^ARG BLOOD_VERSION=//p' Dockerfile | head -n1)" \
        "$(sed -n 's/^ARG BLOOD_VERSION=//p' tools/blood/Dockerfile | head -n1)"
    expect "Dockerfile BLOOD_SHA256_AMD64 vs tools/blood/Dockerfile" \
        "$(sed -n 's/^ARG BLOOD_SHA256_AMD64=//p' tools/blood/Dockerfile | head -n1)" \
        "$(sed -n 's/^ARG BLOOD_SHA256_AMD64=//p' Dockerfile | head -n1)"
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
    pnpm="$(sed -n 's/.*"packageManager": "pnpm@\([^"]*\)".*/\1/p' package.json)"
    expect "Dockerfile pnpm vs package.json packageManager" "${pnpm}" \
        $(grep -oE 'pnpm@[0-9][0-9.]*' Dockerfile | cut -d@ -f2) \
        "$(sed -n 's/^ARG PNPM_VERSION=//p' Dockerfile)"
    expect "just in workflows vs Dockerfile JUST_VERSION" "$(sed -n 's/^ARG JUST_VERSION=//p' Dockerfile)" \
        $(grep -rhoE 'just@[0-9][0-9.]*' .github | cut -d@ -f2)
    playwright="$(sed -n 's/^ARG PLAYWRIGHT_VERSION=//p' Dockerfile)"
    expect "website @playwright/test catalog vs Dockerfile PLAYWRIGHT_VERSION" "${playwright}" \
        "$(sed -n 's/^  "@playwright\/test": \^//p' pnpm-workspace.yaml)"
    expect "git-cliff in workflows vs Dockerfile GIT_CLIFF_VERSION" "$(sed -n 's/^ARG GIT_CLIFF_VERSION=//p' Dockerfile)" \
        $(grep -rhoE 'git-cliff@[0-9][0-9.]*' .github | cut -d@ -f2)
    # Every external base image is pinned by digest; stage-to-stage references have no `:` or `/`.
    for df in Dockerfile tools/blood/Dockerfile; do
        while read -r image; do
            if [[ "${image}" == *[:/]* && "${image}" != *@sha256:* ]]; then
                echo "error: ${df} base image is not pinned by digest: ${image}" >&2
                fail=1
            fi
        done < <(sed -nE 's/^FROM[[:space:]]+([^[:space:]]+).*/\1/p' "${df}")
    done
    [[ "${fail}" -eq 0 ]] && echo "toolchain pins in sync (blood ${blood}, pnpm ${pnpm}, ${ubuntu_main})"
    exit "${fail}"

[private]
_deps:
    pnpm install --frozen-lockfile --config.confirmModulesPurge=false

[private]
_fe-deps-filtered:
    pnpm install --frozen-lockfile --filter @zerodeck/frontend... --filter ".>@biomejs/biome" --config.confirmModulesPurge=false

[private]
_website-deps:
    if [[ "${ZERODECK_DEPS_READY:-0}" != "1" ]]; then pnpm install --frozen-lockfile --filter @zerodeck/website... --filter ".>@biomejs/biome" --config.confirmModulesPurge=false; fi

[private]
_fe-lint:
    pnpm --dir frontend lint
    pnpm --dir frontend typecheck

[private]
_website-lint:
    pnpm --dir website lint

[private]
_website-check:
    pnpm --dir website check

[private]
_website-build:
    pnpm --dir website build

[private]
_website-test:
    pnpm --dir website test

[private]
_fe-build:
    pnpm --dir frontend build

[private]
_fe-build-e2e:
    pnpm --dir frontend build:e2e

[private]
_browser-smoke base:
    if [[ -z "${CHROME_PATH:-}" && -n "${PLAYWRIGHT_BROWSERS_PATH:-}" ]]; then chrome="$(find "${PLAYWRIGHT_BROWSERS_PATH}" -type f \( -name chrome -o -name headless_shell \) -print -quit 2>/dev/null || true)"; [[ -z "${chrome}" ]] || export CHROME_PATH="${chrome}"; fi
    node deploy/update/tests/browser-smoke.mjs "{{ base }}"

[private]
_fe-test:
    node --test frontend/tests/

[private]
_qam-probe *args:
    pnpm --dir frontend exec node scripts/qam-probe.ts {{args}}

[private]
_fuzz target seconds:
    {{ blood }} blood pkg fetch
    {{ blood }} blood test --fuzz {{ seconds }}s {{ target }}

[private]
_fuzz-all seconds:
    #!/usr/bin/env bash
    set -euo pipefail
    {{ blood }} blood pkg fetch
    for package in packages/platform/archives packages/runtime/ws_session; do
        echo "::group::fuzz ${package}"
        {{ blood }} blood test --fuzz {{ seconds }}s "${package}"
        echo "::endgroup::"
    done
