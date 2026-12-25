# Blood Migration CI Status

- **Date:** 2026-12-24
- **Branch:** `refactor/zerodeck-blood` (PR #127, `ygorsimoes/zd-ci3`)
- **Container image:** `zerodeck-blood-dev:0.0.22`, built from `tools/blood/Dockerfile`
  (digest-pinned `ubuntu:24.04`); the repository `Dockerfile` pins the same Blood version and
  SHA-256 for its `blood` / `dev` / `blood-builder` stages.

## Pipeline after block 14

### `.github/workflows/ci.yml`

The required job ids `rust`, `deny`, `python`, `frontend` and `docker` stay stable for branch
protection: `rust` runs the Blood verification and `deny` runs the package graph, version markers
and lock license/source policy. The remaining jobs are `python-tests` / `python`, `website`,
`lifecycle` and `privileged`. Release/preview/channel/qualification jobs whose Blood subcommands
are not yet ported are gated with `if: ${{ false }}` and `TODO(#17)` comments in their workflows.

The `rust` job:

1. checks out the repository with `persist-credentials: false`;
2. installs `just@1.59.0`;
3. restores and prepares `~/.cache/blood`;
4. builds `zerodeck-blood-dev:0.0.22` from `tools/blood/Dockerfile`;
5. runs `just check-blood`.

`just check-blood` expands to the following exact commands (each Blood command runs through
`docker run --rm --user 0:0 -e HOME=/root -v "$PWD:/workspace" -v "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/root/.cache/blood" -w /workspace zerodeck-blood-dev:0.0.22`,
or directly when already inside the dev container / with `ZERODECK_NATIVE=1`):

```sh
blood pkg fetch
blood check
./tools/check-graph.sh
./tools/check-license.sh
./tools/check-version.sh
blood pkg fetch
blood test --engine native
blood test --engine vm
blood pkg fetch
mkdir -p .blood/bin
rm -rf .blood/dto-gen-out
blood build dto_gen.main -o .blood/bin/zerodeck-dto-gen
./.blood/bin/zerodeck-dto-gen
diff -ru frontend/src/protocol/generated .blood/dto-gen-out   # after asserting 44 + 44 TS files
blood pkg fetch
mkdir -p .blood/bin
blood build daemon.main -o .blood/bin/zerodeckd
blood build zerodeck_cli.main -o .blood/bin/zerodeck
blood build controller.main -o .blood/bin/zerodeckctl
blood build installer.main -o .blood/bin/zerodeck-install
blood build recover.main -o .blood/bin/zerodeck-recover
blood build release.main -o .blood/bin/zerodeck-release
blood build signer.main -o .blood/bin/zerodeck-signer
```

`just` keeps the CI-used recipe names (`ci`, `check`, `test`, `lint`, `fmt`, `dev`,
`check-python`, `check-frontend`, `check-release`, `test-lifecycle`, `test-recovery`,
`test-qualification`, `test-privileged`, `py-matrix`, `py-test-on`, `lint-infra`, `smoke`,
`check-runtime`, `build-browser-harness`, …). Frontend and Python recipes are unchanged.
Blood verification recipes are `check-blood` (with `check-rust` kept as an alias), `check-protocol`,
`update-protocol`, `deny`, `fuzz` and `fuzz-all`.

### Repository `Dockerfile` and `compose.yaml`

- `blood` stage: pinned `ubuntu:24.04` + Clang/lld 18 + Blood `0.0.22` downloaded with the
  fail-closed SHA-256 check.
- `toolchain` / `dev` stage: derived from `blood`; keeps Node 26 / pnpm 12.29.0, Python 3.12,
  ruff, pyright, just 1.59.0, git-cliff 2.14.2, gh 2.106.1 and Playwright Chromium. Cargo,
  cargo-deny, cargo-llvm-cov, cargo-fuzz and the nightly toolchain are gone.
- `fuzz` stage: same dev image; seeded fuzz campaigns use `blood test --fuzz`.
- `blood-builder` stage: copies `apps/`, `packages/`, `tools/`, `contracts/`, `workspace.blood`,
  `package.lock` and `VERSION`, runs `blood pkg fetch`, then `blood build --release` for the five
  runtime binaries (`daemon.main` → `zerodeckd`, `zerodeck_cli.main` → `zerodeck`,
  `controller.main` → `zerodeckctl`, `installer.main` → `zerodeck-install`,
  `recover.main` → `zerodeck-recover`).
- `runtime` stage: still `debian:bookworm-slim`, non-root user `zerodeck`, `/homebrew` working
  directory, `EXPOSE 1337`, `STOPSIGNAL SIGTERM`, and the same
  `HEALTHCHECK ["/usr/local/bin/zerodeckd", "--healthcheck"]`; copies the Blood binaries,
  `hosts/python/zerodeck_py_host` and `frontend/dist`. `ZERODECK_BUILD_ID` / `ZERODECK_VERSION`
  are passed through as runtime environment values (with the existing
  `ZERODECK_REQUIRE_BUILD_ID=1` guard for real releases) and
  `ZERODECK_FRONTEND_DIR=/opt/zerodeck/frontend` exposes the packaged frontend.
- `compose.yaml`: the dev volume mounts hold `.blood/`, the Blood package cache and the pnpm
  store instead of Cargo `target/` / `.cargo`; the `daemon` service runs `blood run daemon.main`;
  the `privileged-test` service keeps its separate root-owned Blood volumes and capabilities.

`rust-toolchain.toml`, `rustfmt.toml` and `deny.toml` were removed in block 15 (see
[`rust-removal.md`](rust-removal.md)).

## Image Toolchain

| Component | Version |
| --- | --- |
| Blood | `0.0.22 (#22a8a91f, store vintage #97d9c993)` |
| Clang | `Ubuntu clang version 18.1.3 (1ubuntu1)` |
| LLD | `Ubuntu LLD 18.1.3 (compatible with GNU linkers)` |
| Python | `Python 3.12.3` |
| glibc (image) | `ldd (Ubuntu GLIBC 2.39-0ubuntu8.14) 2.39` |
| OpenSSL | `libssl-dev` (build/dev stages), `libssl3` (`runtime` stage) — required by `packages/platform/tls_native` |
| git | `git version 2.43.0` |

## Local verification (working tree)

| Check | Result | Output / notes |
| --- | --- | --- |
| `bash -n deploy/update/tests/release.sh deploy/update/tests/release-fixture.sh deploy/update/tests/entrypoints.sh deploy/update/tests/git_cliff_baseline.sh` | pass | modified release script syntax-checked |
| `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml')); yaml.safe_load(open('.github/actions/dev-image/action.yml'))"` | pass | both YAML files parse |
| `just --list` / `just --evaluate` | pass | recipes parse; Blood wrapper resolves |
| `./tools/check-version.sh` | pass | `check-version: ok (0.1.7)` |
| `./tools/check-graph.sh` | pass | `check-graph: ok (40 pacotes)` |
| `blood check` | pass | `ok: check` (container `--user 0:0` with host package cache mounted) |
| `blood test --engine native` | pass | `ok listed=0 picked=538 executed=538 passed=538 failed=0 skipped=0 refused=0` |
| `blood test --engine vm` | pass (refusals expected) | measured at 538 tests: `picked=483 executed=327 passed=327 refused=156` — VM refuses tests with host-only effects; the native lane covers them (not re-measured after the lifecycle/cli merges) |
| `blood build` (7 apps) | pass | `daemon.main`, `zerodeck_cli.main`, `controller.main`, `installer.main`, `recover.main`, `release.main`, `signer.main` |
| `blood build dto_gen.main` + byte comparison | pass | generator emits 44 TS files matching `frontend/src/protocol/generated/` (also covered by `tools/dto-gen` golden tests) |

The full 7-app build was executed in `zerodeck-blood-dev:0.0.22-verify` (the same Blood `0.0.22`
toolchain plus `git`) with the host package cache mounted read-only at `/root/.cache/blood`;
counts above are for the current tree (commit `30ecac9` plus the block 14 tooling changes).

## Coverage Highlights

Current tree: **483** tests across **38** package directories (`blood test --list`: `listed=483`).
The per-package table is the static `test "..."` inventory (matches the workspace total and the
previous `test-inventory.md` package matter); packages with zero own tests are exercised through
their callers' suites or remain bootstrap shells.

| Package | Tests | Notes |
| --- | ---: | --- |
| `apps/cli` (`zerodeck_cli`) | 36 | CLI parser, completions, command execution |
| `apps/controller` | 0 | Bootstrap shell |
| `apps/daemon` | 20 | Unit + vertical-slice loopback HTTP/WS/worker tests |
| `apps/installer` | 5 | Host transaction CLI parser/plan/install/host |
| `apps/recover` | 12 | Independent recovery binary and reader integration |
| `apps/release` | 22 | Version/archive/parity/doctor/release tests |
| `apps/signer` | 0 | Bootstrap shell |
| `packages/contracts` | 26 | DTO contracts, wire codecs, parity properties |
| `packages/lifecycle/activation` | 18 | Ten activation checkpoints and rollback |
| `packages/lifecycle/admin` | 18 | Admin plan/lease/window/authorization |
| `packages/lifecycle/backup` | 10 | Backup manifest/restore validation |
| `packages/lifecycle/boot_fs` | 4 | Boot state adapter |
| `packages/lifecycle/host` | 12 | Host install decisions |
| `packages/lifecycle/host_fs` | 7 | Host filesystem adapter |
| `packages/lifecycle/journal` | 7 | Recovery journal parser/reconciler |
| `packages/lifecycle/journal_fs` | 8 | Journal filesystem adapter |
| `packages/lifecycle/recover_reader` | 7 | Independent recovery reader |
| `packages/lifecycle/selection` | 13 | Channel/pin/downgrade/preview selection |
| `packages/lifecycle/staging` | 6 | Staging limits and validation |
| `packages/lifecycle/trust` | 10 | Monotonic trust floor and expiry |
| `packages/lifecycle/trust_crypto` | 14 | Isolated audited libsodium Ed25519 boundary (`sodium_ed25519.c`) |
| `packages/platform/archives` | 17 | Zip/tar safety, path guard, fuzz seed |
| `packages/platform/hash` | 2 | SHA-256 vectors |
| `packages/platform/network/policy` | 9 | SSRF/redirect/header policy |
| `packages/platform/notify` | 4 | `sd_notify` socket tests |
| `packages/platform/processes` | 12 | Spawn/FFI/privilege drop/pdeathsig |
| `packages/platform/storage` | 33 | SafePath, durable writes, ownership, layout |
| `packages/platform/storage/pure` | 0 | Pure decisions exercised via `storage` and `host_fs` suites |
| `packages/runtime/cef_cdp` | 7 | CDP transport/codec |
| `packages/runtime/gateway_fetch` | 6 | Fetch/SSRF/limits |
| `packages/runtime/gateway_http` | 23 | HTTP/WS reactor, auth, CORS, limits |
| `packages/runtime/http_policy` | 0 | Policy helpers exercised via gateway suites |
| `packages/runtime/inventory` | 5 | Settings/plugin inventory |
| `packages/runtime/plugins` | 20 | Preflight, jail, lifecycle, rollback |
| `packages/runtime/replay` | 18 | Replay cache/state/TTL/quotas |
| `packages/runtime/steam` | 44 | CEF state machine and QAM mode rules |
| `packages/runtime/steam_bundle` | 7 | Loopback/TLS/userinfo policy |
| `packages/runtime/ws_session` | 19 | RFC 6455 codec/state machine/fuzz seed |
| `tools/dto-gen` | 7 | Golden 44-file parity, determinism, property tests |
| **Total** | **483** | Workspace native run: `executed=483 passed=483 failed=0 refused=0` |

## Build Entry Points

| App | Package entry | Output binary in `just` / container |
| --- | --- | --- |
| `apps/daemon` | `daemon.main` | `zerodeckd` |
| `apps/cli` | `zerodeck_cli.main` | `zerodeck` |
| `apps/controller` | `controller.main` | `zerodeckctl` |
| `apps/installer` | `installer.main` | `zerodeck-install` |
| `apps/recover` | `recover.main` | `zerodeck-recover` |
| `apps/release` | `release.main` | `zerodeck-release` |
| `apps/signer` | `signer.main` | `zerodeck-signer` |

`apps/cli` keeps the `zerodeck_cli.main` entrypoint because its package name is `cli`; the
Dockerfile and CI build commands use the exact declared entry names.

## Known Issues & Open Gaps

- **Left for block 14b (release/qualify):** the release-tooling recipes
  (`release`, `preview-prepare`, `preview-publish`, `update-channels`, `promote-image-aliases`,
  `qualify-release`, `_qualify-release`, `_dist`, `_test-qualification`, `_docs-links`,
  `sync-release-locks`, and the `release-fixture.sh` archive CLI cases) and the
  release/qualify/preview/channels workflows still drive the legacy Rust `zerodeck-release`
  commands that are not wired into `apps/release` yet (network/GitHub/Ed25519/docs-links/
  qualification subcommands; `apps/release/main.blood` also needs its argument-offset fix).
  `check-release` runs the Blood `apps/release` suite plus `entrypoints.sh` and
  `git_cliff_baseline.sh`; the `check-runtime` Docker smoke therefore still depends on the
  legacy archive packager until 14b replaces it with the Blood release tool; the Blood runtime
  image itself is built by the new `blood-builder` stage.
- **`just test-qualification` / lifecycle job:** preserved verbatim during this block because the
  packaged lifecycle harness in `crates/zerodeck-updater` is the protected qualification harness
  (AGENTS invariant: never weaken lifecycle tests); 14b owns its release/qualify migration.
- **`apps/release` coverage:** `versions check|sync|bump` and `archive validate|identity|mutate|pack`
  are wired; GitHub/network/signing/qualification subcommands remain for 14b.
- **`just docs-links`:** still uses the legacy Rust test; 14b ports it with the release tool.
- **`blood test --engine vm`:** executes 327 of 538 tests; 156 tests with host effects
  (filesystem, process, sockets, CLI execution) are refused by the VM engine as expected. Native
  runs execute all 483.
- **`blood lint`:** not part of the required CI job; remaining warnings include the expected
  `apps/cli` contract-only `unwired_export` entries and upstream `http`/`tls` advice items.
- **`apps/controller` and `apps/signer`:** still bootstrap shells with zero tests.
- **`rust-toolchain.toml`, `rustfmt.toml`, `deny.toml`, `crates/`, `Cargo.toml`, `Cargo.lock`:**
  removed in block 15 — see [`rust-removal.md`](rust-removal.md).
- **Native libsodium dependency:** `tools/blood/Dockerfile` and the `Dockerfile` `blood` stage
  install `libsodium-dev`, and the `Dockerfile` `runtime` stage installs `libsodium23`, backing
  `packages/lifecycle/trust_crypto/sodium_ed25519.c` so `std.crypto` is completely banned from the
  workspace graph.
- **Offline Blood package cache:** `tools/blood/Dockerfile` does not bake `$HOME/.cache/blood`;
  CI caches/restores it and `blood pkg fetch` seeds it when missing (requires `git`, included in the
  image).
- **No Steam Deck / Game Mode hardware run** has been performed yet.
