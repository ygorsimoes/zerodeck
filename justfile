# ZeroDeck task runner. Run `just` to list recipes.
#
# Docker is the default: each recipe below runs inside the pinned `dev` container (see compose.yaml
# and the `dev` stage in the Dockerfile), the same image CI uses. To run on this machine's own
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

# Python versions the worker host supports: 3.10 is the `requires-python` floor; the rest cover
# SteamOS and newer hosts.
python_versions := "3.10 3.11 3.12 3.13"

[private]
default:
    @just --list --unsorted

# ─── Everyday ────────────────────────────────────────────────────────────────────────────────────

# Build the dev image and install workspace dependencies (rerun after toolchain changes)
[group('dev')]
setup:
    {{ if native == "true" { "true" } else { "docker compose build dev" } }}
    {{ dev }} just _deps

# Core checks before a PR: formatting, lints, tests, licenses (CI jobs rust/deny/python/frontend/website)
[group('dev')]
check:
    {{ dev }} just _check
# Everything CI runs except fuzzing and coverage: check + Python matrix + infra lint + smoke +
# root-only tests
[group('dev')]
ci: check py-matrix lint-infra test-lifecycle test-recovery smoke test-privileged

# Format Rust and frontend code
[group('dev')]
fmt:
    {{ dev }} just _fmt

# Lint everything without running tests
[group('dev')]
lint:
    {{ dev }} just _fmt-check _clippy _doc _py-lint _deps _fe-lint

# Run every test suite (Rust, Python worker host, frontend)
[group('dev')]
test:
    {{ dev }} just _cargo-test _py-test _fe-test

# QAM unit and contract tests
[group('checks')]
test-qam:
    {{ dev }} just _test-qam

# Packaged lifecycle: real bootstrap/controller install in a disposable redirected root
[group('checks')]
test-lifecycle:
    {{ dev }} just _test-lifecycle

# Qualify exact packaged archives (set ZERODECK_LIFECYCLE_MANUAL/MANAGED to /workspace paths)
[group('checks')]
test-qualification:
    {{ dev }} just _test-qualification

# Independent recovery journal and binary tests
[group('checks')]
test-recovery:
    {{ dev }} just _test-recovery

# Run zerodeckd from source on 127.0.0.1:1337, using ./.dev-homebrew as its home
[group('dev')]
dev:
    {{ if native == "true" { "UNPRIVILEGED_PATH=\"$PWD/.dev-homebrew\" PYTHONPATH=hosts/python cargo run --bin zerodeckd" } else { "docker compose run --rm --service-ports daemon" } }}

# Probe Steam's loopback CEF targets (development only; not part of the release)
[group('dev')]
qam-probe *args:
    {{ dev }} just _qam-probe {{args}}

# Open a shell in the dev container (`just` works inside it, natively)
[group('dev')]
shell:
    docker compose run --rm dev bash

# Remove dev containers and their cached volumes (target, cargo, node_modules)
[group('dev')]
clean:
    docker compose --profile dev --profile fuzz --profile privileged down --volumes --remove-orphans

# ─── Focused checks (one per CI job) ─────────────────────────────────────────────────────────────

# Rust: rustfmt, clippy (-D warnings), rustdoc (-D warnings), tests
[group('checks')]
check-rust:
    {{ dev }} just _fmt-check _clippy _doc _cargo-test _protocol-contracts

# Protocol DTO bindings, fixtures and feature-gated Rust contract tests
[group('checks')]
check-protocol:
    {{ dev }} just _protocol-contracts

# Regenerate committed TypeScript bindings and Rust-serialized fixtures
[group('checks')]
update-protocol:
    ZERODECK_UPDATE_TS_BINDINGS=1 cargo test -p zerodeck-protocol --features ts --test ts_bindings --locked
    ZERODECK_UPDATE_PROTOCOL_FIXTURES=1 cargo test -p zerodeck-protocol --test wire_dto --locked

# Rust test coverage report (HTML + lcov) into ./coverage (open coverage/html/index.html)
[group('checks')]
coverage:
    {{ dev }} just _coverage

# Licenses, advisories and sources (deny.toml)
[group('checks')]
deny:
    {{ dev }} just _deny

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

# Release tooling tests: packaging, publish, channel signing, installer and release planning
[group('checks')]
check-release:
    {{ dev }} just _release-scripts

# Browser E2E: load the packaged frontend in headless Chrome against a running daemon. The daemon
# must serve the production bundle plus `harness.js` and `e2e.html` (see docs/guides/steamdeck.md).
# Exits 77 when no Chrome/Chromium is available; set CHROME_PATH to point at a specific build.
[group('checks')]
browser-smoke base="http://127.0.0.1:1337":
    just _browser-smoke "{{ base }}"

# Packaged Playwright suite: exercises the production bundle and a real worker RPC through the daemon
# serving `e2e.html`/`harness.js`. Requires a running daemon and `playwright install chromium`.
[group('checks')]
browser-e2e base="http://127.0.0.1:1337":
    ZERODECK_E2E_URL="{{ base }}" pnpm --dir frontend exec playwright test

# Release version markers: manifests, Dockerfile, Python, frontend and both Rust lockfiles agree
[group('checks')]
check-release-versions:
    {{ dev }} just _check-release-versions

# After a manual version change: rewrite local crate versions in Cargo.lock and fuzz/Cargo.lock
[group('checks')]
sync-release-locks:
    {{ dev }} just _sync-release-locks

# Run the release tool in the pinned dev image.
[group('runtime')]
[positional-arguments]
release *args:
    exec {{ dev }} cargo run --locked -p zerodeck-release -- "$@"

# Publish a Managed (or `--full`) preview for one approved same-repository PR.
[group('checks')]
preview pr *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    scope="managed"
    if [[ "{{ flags }}" == *"--full"* ]]; then scope="full"; fi
    gh workflow run preview.yml -f pr="{{ pr }}" -f scope="${scope}"
    gh run list --workflow preview.yml --limit 1

# Prepare/sign a preview descriptor or publish it (runs in the pinned dev image). The private key
# is mounted read-only at a fixed container path; it never enters the workspace.
[group('runtime')]
[positional-arguments]
preview-prepare key *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    if [[ "{{ native }}" == "true" ]]; then
        exec cargo run --locked -p zerodeck-release -- preview-prepare "$@" --key "{{ key }}"
    fi
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/preview-signing-key"
    exec docker compose run --rm -T \
        -v "${key_path}:${container_key}:ro" \
        dev cargo run --locked -p zerodeck-release -- preview-prepare "$@" --key "${container_key}"

[group('runtime')]
[positional-arguments]
preview-publish key *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    if [[ "{{ native }}" == "true" ]]; then
        exec cargo run --locked -p zerodeck-release -- preview-publish "$@" --key "{{ key }}"
    fi
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/preview-signing-key"
    exec docker compose run --rm -T \
        -v "${key_path}:${container_key}:ro" \
        dev cargo run --locked -p zerodeck-release -- preview-publish "$@" --key "${container_key}"

# Build release-qualification/v2 evidence from exact archives. The lifecycle harness must run from
# protected main and write the scenarios file; never pass arbitrary caller strings.
[group('checks')]
[positional-arguments]
qualify-release dist tag profile source_sha source_ref release_id run_id run_attempt harness_sha manual_sha256 managed_sha256 scenarios_file:
    {{ dev }} just _qualify-release "$@"

[private]
[positional-arguments]
_qualify-release dist tag profile source_sha source_ref release_id run_id run_attempt harness_sha manual_sha256 managed_sha256 scenarios_file:
    cargo run --locked -p zerodeck-release -- qualify \
        --dist "{{ dist }}" --tag "{{ tag }}" --profile "{{ profile }}" \
        --source-sha "{{ source_sha }}" --source-ref "{{ source_ref }}" \
        --release-id "{{ release_id }}" --run-id "{{ run_id }}" \
        --run-attempt "{{ run_attempt }}" --harness-sha "{{ harness_sha }}" \
        --expected-manual-sha256 "{{ manual_sha256 }}" \
        --expected-managed-sha256 "{{ managed_sha256 }}" \
        --scenarios-file "{{ scenarios_file }}" \
        --output "{{ dist }}/release-qualification.json"

# Lint the infrastructure: version pins in sync, compose, workflows (actionlint, zizmor), Dockerfile (hadolint)
[group('checks')]
lint-infra: _toolchain-sync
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
    {{ if env("ZERODECK_IN_CONTAINER", "") != "" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) privileged-test" } }} just _test-privileged

# Fuzz one target, e.g. `just fuzz zip_extract 120` (targets: fuzz/fuzz_targets/)
[group('checks')]
fuzz target seconds="60":
    {{ if native == "true" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) fuzz" } }} just _fuzz {{ target }} {{ seconds }}

# Fuzz every target for the given number of seconds each
[group('checks')]
fuzz-all seconds="30":
    {{ if native == "true" { "" } else { "docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) fuzz" } }} just _fuzz-all {{ seconds }}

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
# expiry. Runs in the pinned dev image; the private key is mounted read-only at a fixed path.
[group('runtime')]
update-channels repository channels_dir key:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "{{ native }}" == "true" ]]; then
        cargo run --locked -p zerodeck-release -- --repo "{{ repository }}" update-channels \
            --directory "{{ channels_dir }}" --key "{{ key }}"
        exit 0
    fi
    key_path="$(cd "$(dirname "{{ key }}")" && pwd)/$(basename "{{ key }}")"
    [[ -f "${key_path}" ]] || { echo "signing key not found: ${key_path}" >&2; exit 1; }
    container_key="/run/zerodeck/channel-signing-key"
    exec docker compose run --rm -T \
        -v "${key_path}:${container_key}:ro" \
        dev cargo run --locked -p zerodeck-release -- --repo "{{ repository }}" \
        update-channels --directory "{{ channels_dir }}" --key "${container_key}"

# Tag the image after the release workflow publishes it. Host-native on purpose: the command calls
# `docker buildx imagetools`, and the unprivileged dev container has no Docker socket.
[group('runtime')]
[positional-arguments]
promote-image-aliases repository tag digest image_version:
    just _promote-image-aliases "$@"

[private]
[positional-arguments]
_promote-image-aliases repository tag digest image_version:
    cargo run --locked -p zerodeck-release -- --repo "{{ repository }}" promote-image-aliases \
        --tag "{{ tag }}" --digest "{{ digest }}" --image-version "{{ image_version }}"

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
    docker run --rm --platform "linux/${image_arch}" -v "${generation}:/generation:ro" \
        -e UNPRIVILEGED_PATH=/homebrew -e PRIVILEGED_PATH=/homebrew -e PYTHONPATH= \
        --entrypoint /generation/bin/zerodeckd "{{ image }}" \
        --managed-generation /generation --check-config

[private]
_dist mode tag image:
    cargo run --locked -p zerodeck-release -- package --mode "{{ mode }}" --tag "{{ tag }}" \
        --image "{{ image }}" --outdir dist

[private]
_perf:
    cargo build --release --locked -p zerodeckd
    bash deploy/perf/measure.sh target/release/zerodeckd

[private]
_perf-workload:
    cargo build --release --locked -p zerodeckd
    python3 deploy/perf/workload.py target/release/zerodeckd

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
_check: _fmt-check _clippy _doc _cargo-test _protocol-contracts _py-lint _py-test _deny _deps _fe-lint _fe-build _fe-build-e2e _fe-test _website-lint _website-check _website-build _website-test _release-scripts _check-release-versions

[private]
_fmt: _deps
    cargo fmt --all
    pnpm exec biome format --write frontend website

[private]
_fmt-check:
    cargo fmt --all --check

[private]
_clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings

[private]
_doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked

[private]
_protocol-contracts:
    cargo test -p zerodeck-protocol --features ts --locked
    cargo clippy -p zerodeck-protocol --all-targets --features ts --locked -- -D warnings

[private]
_cargo-test:
    cargo test --workspace --locked

[private]
_test-qam:
    node --test frontend/tests/qam-*.test.ts frontend/tests/steam-*.test.ts

[private]
_test-lifecycle:
    ZERODECK_BUILD_ID=test-build cargo build --locked -p zerodeckd -p zerodeck-recover
    ZERODECK_LIFECYCLE_ALLOW_NON_X86_64=1 ZERODECK_DAEMON_BIN="$PWD/target/debug/zerodeckd" \
        cargo test -p zerodeck-updater --test lifecycle --locked -- \
        --ignored --skip packaged_ --nocapture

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
    [[ -n "${ZERODECK_LIFECYCLE_MANUAL_SHA256:-}" && -n "${ZERODECK_LIFECYCLE_MANAGED_SHA256:-}" ]] || {
        echo "error: set ZERODECK_LIFECYCLE_MANUAL_SHA256 and ZERODECK_LIFECYCLE_MANAGED_SHA256 from signed evidence" >&2
        exit 1
    }
    ZERODECK_BUILD_ID=test-build cargo build --locked -p zerodeckd -p zerodeck-recover
    mkdir -p dist
    rm -rf dist/lifecycle-scenarios
    mkdir -p dist/lifecycle-scenarios
    ZERODECK_DAEMON_BIN="$PWD/target/debug/zerodeckd" \
        ZERODECK_LIFECYCLE_RESULT_DIR="$PWD/dist/lifecycle-scenarios" \
        cargo test -p zerodeck-updater --test lifecycle --locked -- \
        --ignored packaged_ --nocapture
    profile="${ZERODECK_LIFECYCLE_PROFILE:-full}"
    python3 - "${profile}" <<'PY'
    import json
    import pathlib
    import sys

    profile = sys.argv[1]
    required = {
        "pr": {"install", "confirm", "recovery", "negative-identity"},
        "full": {
            "install",
            "confirm",
            "baseline",
            "upgrade",
            "rollback",
            "recovery",
            "negative-identity",
        },
    }[profile]
    directory = pathlib.Path("dist/lifecycle-scenarios")
    reported = set()
    for path in directory.glob("*.json"):
        document = json.loads(path.read_text())
        if document.get("status") == "passed":
            reported.add(document["scenario"])
    missing = required - reported
    if missing:
        raise SystemExit(f"lifecycle harness did not run required scenarios: {sorted(missing)}")
    result = {
        "suite": "lifecycle-v2",
        "profile": profile,
        "scenarios": sorted(reported),
    }
    pathlib.Path("dist/lifecycle-result.json").write_text(json.dumps(result) + "\n")
    PY

[private]
_test-recovery:
    cargo test --locked -p zerodeck-recover
    cargo test --locked -p zerodeck-updater journal::tests

[private]
_test-privileged:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "$(id -u)" -ne 0 ]]; then
        echo "error: privileged tests require root; run \`just test-privileged\` from the host" >&2
        exit 1
    fi
    cargo test --workspace --locked -- --ignored privileged_

[private]
_release-scripts:
    bash deploy/update/tests/release-fixture.sh
    bash deploy/update/tests/git_cliff_baseline.sh
    cargo test --locked -p zerodeck-release
    bash deploy/update/tests/beta-version.sh
    bash deploy/update/tests/docs-links.sh

[private]
_docs-links:
    bash deploy/update/tests/docs-links.sh

[private]
_sync-release-locks:
    cargo run --locked -p zerodeck-release -- versions sync

[private]
_check-release-versions:
    cargo run --locked -p zerodeck-release -- versions check

[private]
_coverage:
    cargo llvm-cov --workspace --locked --html --output-dir coverage
    cargo llvm-cov report --lcov --output-path coverage/lcov.info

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
_deny:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v cargo-deny >/dev/null 2>&1; then
        cargo deny --locked check
    elif [[ -z "${ZERODECK_IN_CONTAINER:-}" ]]; then
        echo "warning: cargo-deny not found; skipping deny.toml checks (\`just check\` in Docker runs it)" >&2
    else
        echo "error: cargo-deny missing from the dev image" >&2
        exit 1
    fi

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
    rust="$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)"
    expect "Dockerfile rust image vs rust-toolchain.toml" "${rust}" \
        $(grep -oE '^FROM rust:[0-9.]+' Dockerfile | cut -d: -f2)
    expect "Cargo.toml rust-version vs rust-toolchain.toml" "${rust%.*}" \
        "$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)"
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
    while read -r image; do
        if [[ "${image}" == *[:/]* && "${image}" != *@sha256:* ]]; then
            echo "error: Dockerfile base image is not pinned by digest: ${image}" >&2
            fail=1
        fi
    done < <(sed -nE 's/^FROM[[:space:]]+([^[:space:]]+).*/\1/p' Dockerfile)
    [[ "${fail}" -eq 0 ]] && echo "toolchain pins in sync (rust ${rust}, pnpm ${pnpm})"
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
    node deploy/update/tests/browser-smoke.mjs "{{ base }}"

[private]
_fe-test:
    node --test frontend/tests/

[private]
_qam-probe *args:
    pnpm --dir frontend exec node scripts/qam-probe.ts {{args}}

[private]
_fuzz target seconds:
    cargo +nightly fuzz run --target "$(rustc +nightly -vV | sed -n 's/^host: //p')" {{ target }} -- -max_total_time={{ seconds }}

[private]
_fuzz-all seconds:
    #!/usr/bin/env bash
    set -euo pipefail
    host="$(rustc +nightly -vV | sed -n 's/^host: //p')"
    for target in $(cargo +nightly fuzz list); do
        echo "::group::fuzz ${target}"
        cargo +nightly fuzz run --target "${host}" "${target}" -- -max_total_time={{ seconds }}
        echo "::endgroup::"
    done
