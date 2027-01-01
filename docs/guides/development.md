# Development guide

This page is the full contributor reference for running ZeroDeck locally, choosing Docker vs native
Blood `0.0.30`, running focused checks, using the Blood policy tools, regenerating DTO bindings,
probing Steam CEF, and testing plugins. If you only want a first local run, start with the
[Contributor quickstart](quickstart.md).

## Container vs native runtime matrix

By default, `just` runs recipes inside pinned containers; `./scripts/dev` auto-detects host Blood
`0.0.30` first and falls back to Docker.

| Mode | How to select | Toolchain / image | Typical use |
|---|---|---|---|
| Docker dev (full) | Default for `just <recipe>` | `zerodeck-dev:local` (root `Dockerfile` `dev` stage; see `docker image ls` for the current size) | Full local checks (`just check`, including `docs-links`) |
| Docker Blood-only | Default for `just check-blood` / `./scripts/dev --docker` | `zerodeck-blood-dev:0.0.30` (`tools/blood/Dockerfile`; see `docker image ls` for the current size) | Fast Blood checks, tests, builds, policy tools, release helpers |
| Native | `ZERODECK_NATIVE=1 just <recipe>` or `./scripts/dev --native` | Host Blood `0.0.30`, Clang >= 16, `lld`, `python3` >= 3.10, `pnpm@12.29.0` | Fastest loop when tools are installed locally |
| Inside container | `just shell` (sets `ZERODECK_IN_CONTAINER=1`) | `zerodeck-dev:local` | Interactive shell where `just` runs natively automatically |
| Privileged tests | `just test-privileged` (always Docker outside a container) | Compose `privileged-test` service (isolated cache volume) | Root-only privilege-drop and cwd-probe tests |

Key environment variables:

| Variable | Purpose | Default |
|---|---|---|
| `ZERODECK_NATIVE` | Set to `1`/`true`/`yes` to run `just` recipes natively | unset (Docker) |
| `ZERODECK_DEV_RUNTIME` | `./scripts/dev` runtime mode: `auto`, `native`, or `docker` | `auto` |
| `ZERODECK_BLOOD_CACHE` | Host Blood package/workspace cache directory used by `just` and `./scripts/dev` | `$HOME/.cache/blood` |
| `ZERODECK_BLOOD_IMAGE` | Override the Blood Docker image tag | `zerodeck-blood-dev:0.0.30` |
| `ZERODECK_FRONTEND_IMAGE` | Override the lightweight frontend Docker image tag | `zerodeck-frontend-build:local` |
| `ZERODECK_DEV_IMAGE` | Override the full dev Docker image tag | `zerodeck-dev:local` |
| `ZERODECK_READY_URL` | Loopback daemon base URL exported in `dev.env` and read by `zerodeck url`/`token`/`reset-cef` | `http://127.0.0.1:<port>` |
| `ZERODECK_DEV_PORT` | Fallback port read by `zerodeck url`/`token`/`reset-cef` when `ZERODECK_READY_URL` is unset | unset (`1337`) |
| `SERVER_PORT` | Default loopback port for `./scripts/dev` and `zerodeckd` | `1337` |
| `ZERODECK_PORT` | Port override for `just smoke` and `just check-runtime` | `1337` |
| `ZERODECK_WEBSITE_BLOOD_PORT` | Host port for `just website-blood-serve` and `just website` | `4322` |

Important notes:

- Both Blood Docker images (`zerodeck-dev:local` and `zerodeck-blood-dev:0.0.30`) are `linux/amd64`
  only and link against a pinned Debian bookworm glibc 2.36 sysroot.
- Blood `0.0.30` stores its workspace cache under `v1/ws/<key>/f52/` (the `CACHE_FORMAT` 43 -> 47
  bump landed in `0.0.27`, and 47 -> 52 in `0.0.29`). Moving from a `0.0.28` cache ignores the old
  `f47` entries, so the first `blood check`, `blood test`, or release build after the upgrade is a
  cold rebuild: on the 2-vCPU benchmark host a `0.0.28` cold `daemon.main` release build took
  44.7 s and the warm rebuild 1.2 s (0.0.26 cold baseline: 45.8 s; see
  [performance budgets](../architecture/performance-budget.md)). Subsequent builds reuse `f52/`;
  delete stale `f43/` and `f47/` directories to reclaim disk once the new toolchain is validated.
- Blood `0.0.30` rejects a cache inside the checkout and refuses a cache owned by another UID.
  `./scripts/dev` honors `ZERODECK_BLOOD_CACHE`, then `${XDG_CACHE_HOME:-$HOME/.cache}/blood`,
  and takes a `flock` lock beside the cache (`${base}/zerodeck-dev.lock`) so concurrent dev builds
  do not race on the cache.
- Native prerequisites (when running with `ZERODECK_NATIVE=1` or `--native`): Blood `0.0.30` (with
  `BLOOD_STD_STORE`), Clang >= 16, `lld`, `libsodium-dev`, `libssl-dev`, `git`, `python3` >= 3.10,
  and Node >= 26 with `pnpm@12.29.0`. Native browser tests also require Chromium installed once
  with `pnpm --dir frontend exec playwright install chromium` (the dev Docker image already has
  it). `just` >= 1.59.0 is optional for `./scripts/dev` and required
  only for `just <recipe>`. Docker-only recipes (`lint-infra`,
  `py-test-on`, `py-matrix`, `smoke`, `up`, `dist`) still require Docker. See
  [`tools/blood/README.md`](../../tools/blood/README.md) for image details.

## `./scripts/dev` reference

`./scripts/dev` is the canonical local contributor entrypoint. Global options may appear before or
after the subcommand; flags that do not apply to the selected subcommand are rejected with exit
code 2.

> **Entrypoint:** `./scripts/dev` is the canonical command (a thin wrapper that `exec`s
> `scripts/dev.sh`, which bootstraps Blood if needed and hands off to the native Blood CLI
> `zerodeck-dev` built from `apps/dev`). Prefer `./scripts/dev` in all docs and scripts.

### Script layout

`./scripts/dev` is a thin wrapper around `scripts/dev.sh`, a minimal POSIX-compatible bootstrap
shim that resolves or installs the pinned Blood toolchain on bare hosts and then builds and
`exec`s `zerodeck-dev` from `apps/dev`. Run `./scripts/dev --help` for the complete subcommand and
flag reference; the `apps/dev` sources are the implementation reference.

| Component | Responsibility |
|---|---|
| `apps/dev` (`zerodeck-dev`) | Native Blood dev CLI: `args.blood`, `terminal.blood` (color policy, width, wrapping, timing, reuse summary), `paths.blood` (pins, `hash` SHA-256 fingerprints, `dev.env`/`zd`), `runtime.blood` (Blood/Docker/toolchain probes), `net_probe.blood` (`std.sys.Net` loopback HTTP), `build.blood` (preflight, `std.sys.Fs.lock`, build plan, frontend staging), `doctor.blood` (grouped report, `fix:` lines, `Next step`, color-TTY `Start here` block on failing runs; plain/pipe output keeps the summary only and omits that block), `lifecycle.blood` (`check`, launch, `logs`, `clean`, `sha256`, `http-get`) |
| `scripts/dev` + `scripts/dev.sh` | Thin bootstrap shim: reads `tools/blood/toolchain.env` and `tools/node-toolchain.env`, handles `--help` and bare-host diagnostics, builds/caches `zerodeck-dev` and `exec`s it |
| `scripts/lib/dev-bootstrap.sh` | Cache/lock helpers, checksum-verified downloads with TTY timing/spinner, user-space Blood/Node/pnpm installs, and bootstrap runtime resolution on hosts without Blood or Docker |

### Subcommands

| Subcommand | Description |
|---|---|
| `./scripts/dev [run] [options]` | Build, prepare the dev home, run CEF preflight, and launch `zerodeckd` |
| `./scripts/dev bootstrap [options]` | Resolve or install a runtime without root (checks compiler prereqs, SHA-256-verified Blood and optional `--native` Node/pnpm), then build and run |
| `./scripts/dev setup [options]` | Prepare cache, binaries, frontend, demo plugin, `dev.env`, and `bin/zd` without launching |
| `./scripts/dev doctor` | Print a grouped diagnostics report (`[ok]`/`[warn]`/`[fail]`/`[info]` with `fix:` lines; non-zero exit on `[fail]`) |
| `./scripts/dev logs [-f]` | Show the last 100 lines of `<home>/logs/daemon.log` (or `-f` to follow) |
| `./scripts/dev clean [--yes]` | Stop any running `zerodeckd` recorded in `daemon.pid` and remove `<home>` (keeps the shared Blood cache) |
| `./scripts/dev check` | Run `blood pkg fetch`, `blood check`, `zerodeck-policy graph`, `zerodeck-policy license`, and `zerodeck-release versions check` |
| `./scripts/dev --help` | Print usage |

### Flags

| Flag | Applies to | Effect |
|---|---|---|
| `--port N` | `run`, `setup`, `bootstrap`, `doctor` | Loopback port for `zerodeckd` (`1`–`65535`, default `1337` or `$SERVER_PORT`) |
| `--home DIR` | all | Dev home directory (default: `<repo>/.dev-home` when writable, otherwise `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/workspaces/<id>/dev-home`, where `<id>` hashes the canonical checkout path) |
| `--root DIR` | all | Repository root containing `workspace.blood` (default: script parent) |
| `--no-frontend` | `run`, `setup`, `bootstrap` | Skip building `frontend/dist` |
| `--no-demo-plugin` | `run`, `setup`, `bootstrap` | Do not install `ci-echo` into `<home>/plugins` |
| `--no-cef-check` | `run`, `setup`, `bootstrap` | Skip the Steam/CEF preflight line before launch |
| `--build-only` | `run`, `bootstrap` | Prepare everything and exit without launching `zerodeckd`; does not require a free port |
| `--force-rebuild`, `--rebuild` | `run`, `setup`, `bootstrap` | Rebuild binaries and frontend even when timestamps look up to date |
| `--docker` | `run`, `setup`, `bootstrap`, `check`, `doctor` | Use `zerodeck-blood-dev:0.0.30` even if host Blood exists |
| `--native` | `run`, `setup`, `bootstrap`, `check`, `doctor` | Use host/user-space Blood `0.0.30` and never start Docker |
| `--yes`, `-y` | `run`, `bootstrap`, `clean` | Non-interactive (bootstrap downloads, clean removal) |
| `--no-color` | all | Disable developer terminal styling and export `NO_COLOR=1` (colors are also off when piped, in `CI`, for `TERM=dumb`, or when `NO_COLOR` is set) |
| `--color` | all | Force developer terminal styling even when stdout is not a terminal |
| `-f`, `--follow` | `logs` | Follow `<home>/logs/daemon.log` |
| `-h`, `--help` | all | Show help |

The loopback port is checked before builds only when `run` or `bootstrap` will launch
`zerodeckd`; `--build-only` never binds or probes the port.

## Dev home layout

`./scripts/dev` creates `./.dev-home/` (gitignored):

| Path | Contents |
|---|---|
| `.dev-home/bin/` | Built `zerodeckd`, `zerodeck`, `zerodeckctl`, and the generated `zd` wrapper |
| `.dev-home/dev.env` | Generated env exports (`ZERODECK_DEV_HOME`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `DECKY_USER_HOME`, `ZERODECK_PYTHON_HOST`, `PYTHONPATH`, `ZERODECK_PYTHON_BIN`, `ZERODECK_CONTROLLER`, `ZERODECK_UPDATE_ROOT`, `ZERODECK_READY_URL`, `PYTHONDONTWRITEBYTECODE`, and `ZERODECK_FRONTEND_DIR` when built) |
| `.dev-home/bin/zd` | Sources `../dev.env` and `exec`s `zerodeck` with all arguments |
| `.dev-home/logs/daemon.log` | Foreground daemon stdout/stderr written directly by `zerodeckd` |
| `.dev-home/plugins/` | Local plugin directories (includes `ci-echo/` unless `--no-demo-plugin`) |
| `.dev-home/data/`, `settings/` | Plugin runtime data and settings |
| `.dev-home/update-root/` | Dev update root passed as `ZERODECK_UPDATE_ROOT` |
| `.dev-home/daemon.pid` | PID file written while `./scripts/dev` is running |
| `.dev-home/frontend-dist/` | Built frontend when `--home` is set or the checkout root is read-only (temporary `frontend-src/` staging is removed) |

Note the difference between local workflows:

- `./scripts/dev` and `just dev` both use `./.dev-home/`.
- `just up` and `just smoke` run the hardened `zerodeck:runtime` compose service, which mounts
  `./.dev-homebrew/`.
- `just logs` follows the compose `zerodeckd` runtime container (`just up`), **not**
  `./scripts/dev`; use `./scripts/dev logs -f` for a dev run, and `zerodeck logs` for a
  managed systemd install (`journalctl`).
- `just clean` runs `./scripts/dev clean --yes`, stops compose services/volumes, and removes
  `.blood` and `.dev-homebrew`.

## Frontend build path

`./scripts/dev` builds the React/QAM bundle into `frontend/dist` (or `<home>/frontend-dist` when
`--home` is set or the checkout is read-only):

1. If host `node` and exact `pnpm@12.29.0` are installed, it runs
   `pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false`
   (only if `frontend/node_modules` is missing) followed by `pnpm --dir frontend build` (staging
   into `<home>/frontend-src` when building outside the checkout).
2. Otherwise, if a matching user-space Node.js/pnpm toolchain already exists under
   `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`, it activates and reuses it.
3. Otherwise, in `--native` mode, it downloads the SHA-256-verified Node.js tarball pinned in
   `tools/node-toolchain.env` (`26.15.1`) and installs `pnpm@12.29.0` via its npm into user space
   (requires `--yes` non-interactively; never invokes Docker).
4. Otherwise (Docker mode), it builds or reuses the lightweight `zerodeck-frontend-build:local`
   image (`Dockerfile` target `frontend-build`; see `docker image ls` for its size), stages
   frontend sources into `<home>/frontend-src`, runs `/usr/local/bin/frontend-build`
   (`tools/frontend-build.sh`) with a persistent pnpm store mounted at
   `${XDG_CACHE_HOME:-$HOME/.cache}/pnpm`, copies `dist/` to the output directory, and removes the
   temporary staging tree.

At runtime, `zerodeckd` resolves the frontend directory in `apps/daemon/config.blood`:

1. `ZERODECK_FRONTEND_DIR` if set — if it does not point to an existing directory, resolution
   returns `None` (it does **not** fall back).
2. Otherwise `frontend/dist`.
3. Otherwise `/workspace/frontend/dist`.

To rebuild manually or run frontend checks:

```bash
pnpm --dir frontend build   # inside `just shell` or with host pnpm@12.29.0
just check-frontend         # knip, depcruise, oxlint, oxfmt, tsc, build, build:e2e, vitest
just fe-knip                # Knip unused files, exports, types and dependencies only
just fe-arch                # dependency-cruiser architecture boundaries only
just browser-smoke          # runs in the dev container (exits 77 when Chrome is absent)
just browser-e2e            # Playwright suite in the dev container
```

## Focused checks and `just` recipes

Run `just --list` (or `just` with no arguments) for the complete recipe inventory; the recipe
comments and implementations in [`justfile`](../../justfile) are the source of truth. The most
common contributor commands:

| Recipe | What it runs |
|---|---|
| `just setup` | Creates `${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}`, builds `zerodeck-dev:local` and `zerodeck-blood-dev:0.0.30`, installs workspace deps |
| `just doctor` | Grouped environment diagnostics (same as `./scripts/dev doctor`) |
| `just graph [args]` | Print the workspace package graph JSON from `zerodeck-policy` (extra args are forwarded) |
| `just check` | Local `_check` subset: Blood lint/tests/DTO/builds/release-security, Python lint/tests, frontend and website lint/build/tests, release-script checks, `docs-links`; excludes `lint-infra`, `py-matrix`, Docker/lifecycle/clean-host and privileged checks |
| `just ci` | `check` + `py-matrix` + `lint-infra` + `smoke` + `test-privileged` (a local subset; `.github/workflows/ci.yml` is authoritative and adds Docker `check-runtime`, lifecycle/recovery/qualification, clean-host, bench-smoke and bench-gate) |
| `just check-blood` | `_blood-lint` (`zerodeck-policy graph`, `zerodeck-policy license`, `zerodeck-policy symbol-floor`, `zerodeck-release versions check`, `blood check`), `_blood-test` (native + `BLOOD_TEST_VM=1` `zerodeck-policy test-gate`, which runs pure packages under `blood test --engine vm`), `_dto-check`, `_blood-build` (all 7 shipped app binaries; `apps/policy` is built in `_policy-check`), `_release-security-check` |
| `just check-policy` | `_policy-check` + `zerodeck-release website badge --check` |
| `just docs-links` | Check Markdown relative links, bare `#anchor` fragments and required pages |

See [CONTRIBUTING § CI](../../CONTRIBUTING.md#ci) for the authoritative job list and
`.github/workflows/ci.yml` for the exact commands each job runs.

`just check-runtime <tag> [image]` validates a prebuilt `zerodeck:runtime` image and its archives;
you must export `ZERODECK_EXPECTED_BUILD_ID` matching the `ZERODECK_BUILD_ID` baked into that image.
See [Troubleshooting](troubleshooting.md#just-check-runtime-asks-for-zerodeck_expected_build_id).

## Packaged runtime and release archives

```bash
just up / just down / just logs   # hardened container on 127.0.0.1:1337
just smoke                        # build, wait until healthy, probe /healthz, stop
ZERODECK_BUILD_ID="local-$(git rev-parse --short HEAD)"
docker build --target runtime -t zerodeck:runtime \
  --build-arg ZERODECK_BUILD_ID="${ZERODECK_BUILD_ID}" \
  --build-arg ZERODECK_REQUIRE_BUILD_ID=1 .
ZERODECK_EXPECTED_BUILD_ID="${ZERODECK_BUILD_ID}" just check-runtime v0.1.0  # smoke + both release archives
just dist v0.1.0                  # release tarballs + SHA256SUMS into dist/
just dist-managed v0.1.0          # managed generation archive + SHA256SUMS only into dist/
```

Note that `blood lint` is advisory only on Blood `0.0.30` (exits non-zero on style advisories) and
is not part of any gate.

In Blood `0.0.30`, `--seeds START:COUNT` and `--fuzz <sec>s` cannot be combined in a single
`blood test` invocation: `(seed: u64)` tests are seed-only (`--seeds`), while `(seed: u64, word: u64)`
/ `(seed: u64, mut t: std.Tape)` tests run under VM `--fuzz` (and `--seeds` for fixed seeds).
`just fuzz-all` therefore runs both lanes for `packages/platform/archives` (which includes both
seed-only and `(seed: u64, word: u64)` tape-fuzzed zip tests) and the `--fuzz` lane for
`packages/runtime/ws_session` (including its `(seed: u64, word: u64)` frame split round-trip test)
independently, using `zerodeck-policy fuzz-gate` to fail closed if any lane exits non-zero or reports
`executed=0`, `failed>0`, or `refused>0`.

For benchmarks, the `blood` CI job runs `just bench-smoke` (threshold-free; appends the latest
`report.md` when present to the GitHub step summary and uploads `bench/results/**` as the
`bench-smoke-results` artifact with `if: always()` and 14-day retention) and `just bench-gate` with
`ZERODECK_BENCH_RUNNER_CLASS=github-ubuntu-latest`, which enforces the hard binary-size, error and
runner-class idle-PSS gates (timing stays advisory); see `bench/README.md`.
The pure-function microbenchmark lane is separate and also non-gating: `just bench-save baseline`
records a `blood bench` baseline for the `bench_*` functions in `bench/benchmarks.blood`, and
`just bench-compare baseline` re-runs them against it (pass extra `blood bench` flags such as
`--samples` or `-k` after the baseline name). `just bench-profile` wraps `blood profile` with
`--release --alloc` on a Blood entry (default `bench.main -- --version`); pass another entry plus
`-- <program args>` to profile it, or add `--sample`/`--lines` in an environment that provides
`perf` (the pinned image has no `perf` or `libprof.so`, so the default uses static/alloc analysis).

## Policy and version tools (Blood binaries)

Workspace policy and version verification are implemented directly in Blood; the legacy shell
wrappers (`check-graph.sh`, `check-license.sh`, `check-version.sh`, `gen-version.sh`) have been
removed.

| Tool | Commands | Purpose |
|---|---|---|
| `zerodeck-policy` (`apps/policy`) | `zerodeck-policy graph [--root <DIR>] [--json]` | Verifies the acyclic Blood package graph, `caps`, FFI/C-shim allowlist, `std.crypto` ban, and workspace policy; `--json` (or `just graph`) emits the package map (`nodes` with `dir`/`name`/`caps`/`test_caps`/`deps`/`doc`, plus `edges`) |
| `zerodeck-policy` (`apps/policy`) | `zerodeck-policy license [--root <DIR>] [--lock <PATH>] [--licenses <PATH>] [--json]` | Verifies `package.lock` and `package-licenses.json` against the SPDX license and pinned-origin policy (fail closed) |
| `zerodeck-policy` (`apps/policy`) | `zerodeck-policy symbol-floor [--max-glibc X.Y] [--max-openssl X.Y.Z] [--max-glibcxx X.Y.Z\|none] <binary>...` | Enforces the ELF64 `GLIBC`/`OPENSSL`/`GLIBCXX` symbol-version ABI floor |
| `zerodeck-policy` (`apps/policy`) | `zerodeck-policy sysroot-sync [--root <DIR>]` | Ensures the `glibc-sysroot` stage in `Dockerfile` and `tools/blood/Dockerfile` stay identical (run by `just lint-infra`) |
| `zerodeck-policy` (`apps/policy`) | `zerodeck-policy test-gate ...` / `fuzz-gate ...` | Runs `blood test` lanes (reporting `BLOOD_TEST_SKIP_V1` skips) and fuzz/seed campaigns fail-closed |
| `zerodeck-release` (`apps/release`) | `zerodeck-release versions check [root]` | Verifies declared version markers across `VERSION`, Blood manifests, Python, and frontend |
| `zerodeck-release` (`apps/release`) | `zerodeck-release versions sync [root]` | Rewrites declared version markers from `VERSION` (`just sync-release-locks`) |
| `zerodeck-release` (`apps/release`) | `zerodeck-release versions bump <root> <version>` | Bumps declared version markers (used by release automation) |

Run them via `just check-policy`, `just check-release-versions`, `just sync-release-locks`, or
`./scripts/dev check` (which builds `zerodeck-policy` and `zerodeck-release` into
`<home>/bin` and runs the graph, license, and version checks).

## Protocol DTO regeneration

`frontend/src/protocol/generated/` holds 44 generated TypeScript files (43 DTO modules plus
`index.ts`) emitted by `tools/dto_gen` from `contracts/dto/*.json`:

```bash
just check-protocol    # regenerate into .blood/dto-gen-out and diff byte-for-byte against goldens
just update-protocol   # regenerate and copy .blood/dto-gen-out/*.ts into frontend/src/protocol/generated/
```

Prefix with `ZERODECK_NATIVE=1` when using host Blood `0.0.30`. See
[`frontend/src/protocol/README.md`](../../frontend/src/protocol/README.md) for runtime validation
details.

## Steam CEF and QAM probe

Inspect or manage the user-owned Steam CEF marker as your desktop user (never as root):

```bash
./.dev-home/bin/zerodeckctl steam-preflight
./.dev-home/bin/zerodeckctl steam-preflight --enable-marker
./.dev-home/bin/zerodeckctl steam-preflight --disable-marker
```

On a managed install, the binary lives at `/home/.zerodeck/bin/zerodeckctl`. Restart Steam after
changing the marker.

To run the development-only CDP probe against host Steam CEF, run it **on the host** and **without**
a literal `--` separator:

```bash
pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive
pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode active --out ./qam-report.json
```

Notes:

- Some Steam Deck client builds listen on port `8081`; pass `--port 8081` if needed.
- `compose.yaml`'s `dev` service does not use `network_mode: host`, so `127.0.0.1:8080`/`8081`
  inside the container cannot reach host Steam CEF.
- If you do run `just qam-probe` inside Docker, omit `--` (`just qam-probe --mode passive`) and
  write `--out` under `/workspace/...` rather than `/tmp` (the container runs with `--rm`).

See [QAM probe](../architecture/qam-probe.md) and [QAM physical QA](../architecture/qam-qa.md) for
the safety contract and hardware acceptance matrix.

## Local plugin testing

By default, `./scripts/dev` installs the `ci-echo` fixture into `.dev-home/plugins/ci-echo/`.
Available test fixtures under `deploy/update/tests/fixtures/`:

- `ci-echo` — minimal Python backend answering echo RPCs.
- `ci-echo-ui` — includes a frontend panel bundle plus a Python backend.
- `ci-echo-failing` — backend whose handler raises an exception (for error-path testing).

To test another fixture or your own plugin:

1. Copy the plugin directory into `.dev-home/plugins/<name>/` (or pass `--no-demo-plugin` if you do
   not want `ci-echo`).
2. Restart `./scripts/dev` (or call `loader/reload_plugin` over WebSocket).
3. Inspect `./scripts/dev logs -f` to verify discovery and Python worker startup.

Useful HTTP vs WebSocket note: `/healthz`, `/readyz`, `/auth/token`, `/cef/status`, and
`POST /cef/reset` are HTTP endpoints on `127.0.0.1:<port>`. Update status (`zerodeck/update_status`)
and plugin RPCs (`loader/*`) are WebSocket routes. Direct `zerodeckd` flags (see
`./.dev-home/bin/zerodeckd --help`): `--host`, `--port`, `--python-host`, `--python-bin`,
`--safe-mode`, `--check-config`, `--healthcheck`.

## Documentation and website checks

```bash
just docs-links          # zerodeck-release docs-links check . --require README.md --require docs/README.md --require docs/guides/steamdeck.md
just check-website       # Biome, Blood static build, Pagefind index, dist checks, unit & Playwright tests
just test-website        # Blood static build, dist checks and tests without Biome lint
just website-blood-build # build website/dist-blood and its Pagefind index
just website-blood-serve # serve website/dist-blood at http://127.0.0.1:4322/zerodeck/
just website-smoke       # Docker preview smoke: host serve binding, /zerodeck/ and /zerodeck/docs/
```

`apps/website/meta.blood` defines the explicit allowlist of canonical Markdown files read into the
Blood Web build (`docs/guides/quickstart.md`, `development.md`, `troubleshooting.md`, and
`steamdeck.md` are all included). Sidebar order is controlled by `docs/guides/meta.json` and
sibling `meta.json` files. The pinned Pagefind binary lives in `tools/website-assets/pagefind.env`
and is resolved by `tools/website-assets/pagefind.sh`. See
[Troubleshooting: `docs-links`](troubleshooting.md#docs-links-failures-or-ignored-paths) for what
the link checker skips.
