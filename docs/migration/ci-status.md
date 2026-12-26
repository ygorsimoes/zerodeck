# Blood Migration CI Status

- **Date:** 2026-12-26
- **Branch:** `refactor/zerodeck-blood` (PR #127, wave 4 close-out @ `4db64e6` after P0-02 probe fix `8741877`; wave 3 close-out was `2c7e734`)
- **Packages:** **43** workspace manifests (`7` `apps/*`, `35` `packages/**`, `1` `tools/dto-gen`)
- **Tests:** **778** native tests (`picked=778 executed=778 passed=778 failed=0 skipped=0 refused=0`, wave 4 close-out with `BLOOD_TEST_TIMEOUT_MS=60000`; wave 3 close-out was 750)
- **Container image:** `zerodeck-blood-dev:0.0.22`, built from `tools/blood/Dockerfile`
  (digest-pinned `ubuntu:26.04`); the repository `Dockerfile` pins the same Ubuntu digest, Blood
  version, and SHA-256 for its `blood` / `dev` / `blood-builder` stages.

## Pipeline after wave 3 (what re-enabled CI runs)

### `.github/workflows/ci.yml`

The required job ids `rust`, `deny`, `python`, `frontend` and `docker` stay stable for branch
protection: `rust` runs the Blood verification and `deny` runs the package graph, version markers
and lock license/source policy (`tools/check-graph.sh`, `tools/check-version.sh`,
`tools/check-license.sh`). The remaining jobs are `python-tests`, `website`, `lifecycle` and
`privileged`. The release, qualification, channel and preview workflows are active: every
workflow gate is enabled after `apps/release` gained `cut`/`plan`/`body`/`package`/
`assets`/`manifest`/`publish`/`promote-image-aliases` (D1) and `provenance`/`qualify`/
`verify-predicate`/`verify-channel`/`sign-channel`/`update-channels`/`preview-*` plus the Blood
packaged lifecycle harness (D2). The online `install.sh` channel/preview installer is active (D3):
it uses the runtime DNS resolver and pinned HTTPS transport, verifies signed channel/exact-release
metadata, streams bounded SHA-256-checked downloads through `copy_verified`, and records monotonic
trust state. Its shell entry-point contract is exercised by
`deploy/update/tests/install-local-e2e.sh` in `_release-scripts` (`5d690d0`).

The `rust` job:

1. checks out the repository with `persist-credentials: false`;
2. installs `just@1.59.0`;
3. restores and prepares `~/.cache/blood`;
4. builds `zerodeck-blood-dev:0.0.22` from `tools/blood/Dockerfile`;
5. runs `just check-blood`.

`just check-blood` expands to `_blood-lint`, `_blood-test`, `_dto-check`, and `_blood-build`
(each Blood command runs inside `zerodeck-blood-dev:0.0.22`, or directly inside the dev container
/ with `ZERODECK_NATIVE=1`):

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
`check-python`, `check-frontend`, `check-website`, `check-release`, `test-lifecycle`,
`test-recovery`, `test-qualification`, `test-privileged`, `py-matrix`, `py-test-on`, `lint-infra`,
`smoke`, `check-runtime`, `build-browser-harness`, ...). Blood verification recipes are
`check-blood`, `check-protocol`, `update-protocol`, `deny`, `fuzz` and `fuzz-all`.

### Repository `Dockerfile` and `compose.yaml`

- `blood` stage: digest-pinned `ubuntu:26.04` + Clang/lld 21.1.8 + `libsodium-dev` + `libssl-dev`
  (OpenSSL 3.5.5) + Blood `0.0.22` downloaded with fail-closed SHA-256 verification.
- `toolchain` / `dev` stage: derived from `blood`; keeps Node/pnpm `12.29.0`, Python 3.14,
  `ruff`, `pyright`, `just 1.59.0`, `git-cliff 2.14.2`, `gh 2.106.1` and Playwright Chromium.
- `fuzz` stage: same dev image; seeded fuzz campaigns use `blood test --fuzz`.
- `blood-builder` stage: runs `blood pkg fetch` and `blood build --release` for the five runtime
  binaries (`zerodeckd`, `zerodeck`, `zerodeckctl`, `zerodeck-install`, `zerodeck-recover`).
- `runtime` stage: `debian:bookworm-slim`, non-root user `zerodeck`, `/homebrew`, `EXPOSE 1337`,
  `STOPSIGNAL SIGTERM`, `HEALTHCHECK ["/usr/local/bin/zerodeckd", "--healthcheck"]`, runtime libs
  `libsodium23` and `libssl3`, plus `hosts/python/zerodeck_py_host` and `frontend/dist`.
- `compose.yaml`: mounts `.blood/`, the Blood package cache and pnpm store; `privileged-test`
  keeps separate root-owned Blood volumes and minimal capabilities.

Rust manifests, `crates/`, `fuzz/*.rs`, `rust-toolchain.toml`, `rustfmt.toml` and `deny.toml` were
removed in block 15 (see [`rust-removal.md`](rust-removal.md)).

## Image Toolchain

| Component | Version / package |
| --- | --- |
| Blood | `0.0.22 (#22a8a91f, store vintage #97d9c993)` |
| Base image (`tools/blood/Dockerfile`) | `ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd` |
| Clang / LLD | Clang 21.1.8 / LLD 21.1.8 |
| Python | Python 3.14 |
| libsodium | `libsodium-dev` (build/dev stages), `libsodium23` (`runtime` stage) — backs `packages/lifecycle/trust_crypto/sodium_ed25519.c` |
| OpenSSL | `libssl-dev` 3.5.5 (build/dev stages), `libssl3` 3.0.22 (`runtime` stage, up to `OPENSSL_3.0.9`) — backs `packages/platform/tls_native/tls_native.c` |
| git | installed in `tools/blood/Dockerfile` (for `blood pkg fetch`) |

## Final verification (wave 3 close-out, `zerodeck-blood-dev:0.0.22-verify`)

| Check | Result | Output |
| --- | --- | --- |
| `blood --version` | pass | `blood 0.0.22 (#22a8a91f, store vintage #97d9c993)` |
| `blood check` | pass | `ok: check` |
| `BLOOD_OFFLINE=1 BLOOD_TEST_TIMEOUT_MS=60000 blood test --engine native` | pass | `ok listed=0 picked=750 executed=750 passed=750 failed=0 skipped=0 refused=0` |
| `BLOOD_OFFLINE=1 BLOOD_TEST_TIMEOUT_MS=60000 blood test --engine vm` | pass | `ok listed=0 picked=750 executed=372 passed=372 failed=0 skipped=0 refused=378` (host-effect refusals expected) |
| `./tools/check-graph.sh` | pass | `check-graph: ok (43 pacotes)` |
| `./tools/check-version.sh` | pass | `check-version: ok (0.1.7)` |
| `./tools/check-license.sh` | pass | `check-license: ok (5 dependencias travadas, licencas e origens verificadas)` |
| `python3 tools/test-check-graph.py` | pass | `test-check-graph: ok (6/6)` |
| `blood build dto_gen.main` + byte comparison | pass | `golden=44 generated=44` — `dto-parity: ok (44/44 identical)` |

## Package and test inventory (wave 3 baseline: 750 tests / 43 packages)

Static count of `test "..."` declarations across all 43 workspace packages at the wave 3 close-out
(matches the wave 3 native workspace run total of **750**; wave 4 adds 28 tests for the final
**778** total above, including new daemon/installer/gateway validation and lifecycle-recovery
suites plus the post-fix P0-02 probe policy regressions):

| Package | Tests | Notes |
| --- | ---: | --- |
| `apps/cli` (`zerodeck_cli`) | 44 | CLI parser, completions, command execution |
| `apps/controller` | 56 | `zerodeckctl` state, status, doctor, admin, network & split `operations_*` |
| `apps/daemon` | 68 | `zerodeckd` unit + wiring + vertical-slice loopback HTTP/WS/worker tests |
| `apps/installer` | 21 | Host transaction CLI parser/plan/install/host (local archive mode, `statvfs`, packaged lifecycle harness) + online channel/exact/preview installer |
| `apps/recover` | 20 | Independent recovery binary, reader integration, strict `.modes` & `normalized_abs` |
| `apps/release` | 52 | Version/archive/parity/doctor/release/signing/attestation, channels, previews and qualification tests |
| `apps/signer` | 4 | Offline Ed25519 signer (`zerodeck-sign`) backed by `trust_crypto` |
| `packages/contracts` | 26 | DTO contracts, wire codecs, parity properties |
| `packages/lifecycle/activation` | 18 | Ten activation checkpoints and rollback |
| `packages/lifecycle/admin` | 19 | Admin plan/lease/window/authorization |
| `packages/lifecycle/backup` | 12 | Backup manifest (v1/v2) and restore validation |
| `packages/lifecycle/boot_fs` | 5 | Boot state adapter |
| `packages/lifecycle/host` | 15 | Host install decisions and rooted trust-path checks |
| `packages/lifecycle/host_fs` | 12 | Host filesystem adapter and strict `.modes` manifest |
| `packages/lifecycle/journal` | 7 | Recovery journal parser/reconciler |
| `packages/lifecycle/journal_fs` | 9 | Journal filesystem adapter and rooted trust-path checks |
| `packages/lifecycle/recover_reader` | 9 | Independent recovery reader and rooted trust-path checks |
| `packages/lifecycle/selection` | 13 | Channel/pin/downgrade/preview selection |
| `packages/lifecycle/staging` | 6 | Staging limits and validation |
| `packages/lifecycle/state` | 19 | Shared `UpdateState` codec, strict JSON & SemVer 2.0.0 validation |
| `packages/lifecycle/trust` | 16 | Monotonic trust floor and expiry |
| `packages/lifecycle/trust_crypto` | 14 | Audited `libsodium` Ed25519 `verify_strict` boundary (`sodium_ed25519.c`) |
| `packages/platform/archives` | 19 | Zip/tar safety, path guard, seeded fuzz |
| `packages/platform/dns_native` | 4 | POSIX `getaddrinfo` DNS resolution shim (`dns_native.c`) |
| `packages/platform/hash` | 4 | SHA-256 vectors |
| `packages/platform/network/policy` | 9 | SSRF/redirect/header policy |
| `packages/platform/notify` | 4 | `sd_notify` socket tests |
| `packages/platform/processes` | 14 | Spawn/FFI/privilege drop/`PDEATHSIG`/pgroup kill (`spawn.c`) |
| `packages/platform/storage` | 35 | `SafePath`, durable writes, ownership, `statvfs`, layout (`safe_open.c`) |
| `packages/platform/storage/pure` | 0 | Pure decisions exercised via `storage` and `host_fs` suites |
| `packages/platform/tls_native` | 4 | OpenSSL 3 client TLS boundary (`tls_native.c`, TLS 1.2+, `BIO_NOCLOSE`) |
| `packages/runtime/cef_cdp` | 9 | CDP transport/codec |
| `packages/runtime/gateway_fetch` | 6 | Streaming `/fetch`, SSRF/limits, `FetchTls` port over `tls_native` |
| `packages/runtime/gateway_http` | 30 | HTTP/1.1 + WS reactor, auth, CORS, limits |
| `packages/runtime/http_policy` | 0 | Policy helpers exercised via gateway suites |
| `packages/runtime/inventory` | 5 | Settings/plugin inventory |
| `packages/runtime/plugins` | 20 | Preflight, jail, lifecycle, rollback |
| `packages/runtime/replay` | 19 | Replay cache/state/TTL/quotas |
| `packages/runtime/steam` | 44 | CEF state machine and QAM mode rules |
| `packages/runtime/steam_bundle` | 7 | Loopback/TLS/userinfo policy and `BOOTSTRAP_PAGE_JS` |
| `packages/runtime/ws_session` | 20 | RFC 6455 codec/state machine/seeded fuzz |
| `packages/terminal` | 21 | Pure dashboard state machine, input parser, renderer & theme |
| `tools/dto-gen` | 11 | Golden 44-file parity, determinism, property tests |
| **Total** | **750** | `picked=750 executed=750 passed=750 failed=0 skipped=0 refused=0` |

## Build Entry Points

| App | Package entry | Output binary |
| --- | --- | --- |
| `apps/daemon` | `daemon.main` | `zerodeckd` |
| `apps/cli` | `zerodeck_cli.main` | `zerodeck` |
| `apps/controller` | `controller.main` | `zerodeckctl` |
| `apps/installer` | `installer.main` | `zerodeck-install` |
| `apps/recover` | `recover.main` | `zerodeck-recover` |
| `apps/release` | `release.main` | `zerodeck-release` |
| `apps/signer` | `signer.main` | `zerodeck-signer` |

## Known Issues & Open Gaps

- **Release workflows:** every workflow gate is enabled after D1–D3. `release.yml:cut`,
  `release-pipeline.yml:prepare/build/qualify/publish/channels/aliases/verify`,
  `qualify-release.yml:qualify`, `channels.yml:sign` and `preview.yml:publish` are wired to
  `apps/release`. The `ci.yml` `docker` job packages the PR archives with `just check-runtime`
  and uploads the `ci-package` artifact with 14-day retention; the `lifecycle` job downloads and
  checksum-verifies that exact artifact and runs `just test-qualification` against it, linking the
  preview artifact to the tested `ci-<run>-<sha>` build identity. `qualify-release.yml` still
  consumes the release candidate archives via the Blood harness
  (`apps/installer/qualification_tests.blood`) and writes `dist/lifecycle-result.json`. The
  `justfile` recipes `_test-qualification` and `_docs-links` are wired, and `_release-scripts` runs
  `deploy/update/tests/install-local-e2e.sh`.
- **Online `install.sh` mode:** active through `deploy/update/install.sh` and
  `apps/installer/online.blood`. Channel, exact-version and preview selection verify signed
  metadata against the trusted root, enforce monotonic sequences/expiry/revocations, resolve hosts
  through `dns_native`/`SystemResolver`, stream bounded SHA-256-checked downloads and hand them to
  the `copy_verified` host transaction. Local signed archive installs remain supported. Wave 3
  covers it with `apps/installer/online_tests.blood` (loopback + injected DNS) and
  `install-local-e2e.sh` (shell flag forwarding); no real network/GitHub/production key run is
  part of local verification.
- **Wave 3 review closure:** per-finding verdicts, fix commits and exact regression tests are in
  [`notes/wave3-review-response.md`](../../notes/wave3-review-response.md) (20 findings confirmed
  and fixed, `/fetch` 1 MiB claim refuted). The five validation reports are under `notes/`.
- **Wave 4 review closure:** per-finding verdicts, fix commits and exact regression tests/scripts
  are in [`notes/wave4-review-response.md`](../../notes/wave4-review-response.md) (Deep Review v2
  on `71a3562`: 20/20 findings confirmed and fixed across four fix blocks plus three integration
  ports). The four validation reports are under `notes/validation-w4-*.md`.
- **`TODO(tls_native)` blockers closed:** `apps/controller/network.blood`, the release HTTP client
  and `gateway_fetch` use `tls_native`/`SystemResolver`; `apps/controller/network_tests.blood`
  asserts HTTPS no longer reports a `TODO(tls_native)` stub message.
- **Other Blood TODOs:** `TODO(verify)` in `packages/lifecycle/admin/window_tests.blood:5`,
  `packages/lifecycle/activation/package.blood:6` and `activation_tests.blood:6` (`pkg/verify` not
  cached in the offline image).
- **Offline Blood package cache:** `tools/blood/Dockerfile` does not bake `$HOME/.cache/blood`;
  CI caches/restores it and `blood pkg fetch` populates it (requires `git`).
- **Not exercised in waves 3/4 (see [`final-report.md`](final-report.md) §4):** no physical Steam
  Deck / Gaming Mode / real Steam client run, no new RSS/CPU/latency measurement on Deck, no
  automated Rust×Blood differential suite (Rust tree removed in block 15), and no architectural
  split of `apps/daemon` into `runtime/plugins/cef/admin/gateway/replay`.


## Wave 4 close-out (Deep Review v2 on `71a3562`)

- **Head and integration:** `4db64e6`, after four fix blocks, three integration ports and the
  P0-02 probe policy fix (`8741877`): S/FS security/distribution (`e17a6de`, `7e8d8e0`, `3c951c8`),
  RX unified RPC (`1e49bdb`), FR runtime resources/harness (`aba5282`, `0c3de54`, `ccb2e91`,
  `0a54bfc`, `f37e77c`), LC async plugin lifecycle/recovery (`9915812`), ports `0dd30dc`,
  `c7bfbac`, `c340dad`, and merge `4db64e6`.
- **Validation:** **20/20 confirmed** across the four independent Docker reports
  [`notes/validation-w4-security-dist.md`](../../notes/validation-w4-security-dist.md),
  [`notes/validation-w4-rpc.md`](../../notes/validation-w4-rpc.md),
  [`notes/validation-w4-lifecycle.md`](../../notes/validation-w4-lifecycle.md) and
  [`notes/validation-w4-resources.md`](../../notes/validation-w4-resources.md); per-finding
  matrix in [`notes/wave4-review-response.md`](../../notes/wave4-review-response.md).
- **Final test count:** **778** native tests (`picked=778 executed=778 passed=778 failed=0
  skipped=0 refused=0`) with `BLOOD_TEST_TIMEOUT_MS=60000` in
  `zerodeck-blood-dev:0.0.22-verify`; passes with a root-owned worktree and in the CI scenario with
  `chown -R 1001:1001`.
- **Security and distribution (S/FS):**
  - **P0-01 installer elevation and confirmation:** `zerodeck-install install` verifies its own
    running `/proc/self/exe` SHA-256 and keyring digest, copies both into a root-only `/run` directory
    under `sudo`, re-hashes them before re-executing the verified helper, and rejects missing sudo
    with a clear authorization error. Interactive TTY runs present the verified plan and ask
    `[y/N]`; non-interactive stdin without `--yes` fails with an explanatory `--yes` error; `--yes`
    and `--no-sudo` remain explicit.
  - **P0-02 privileged Python isolation:** when running as root, `python_host_dir` and its
    ancestors are classified into three classes: `RootSafe` (root-owned, non-symlink, not
    group/other-writable → root-only probe), `OwnerOnly { uid, gid }` (single non-root owner,
    only the owner writes, non-symlink → probe and re-check dropped to that uid/gid with
    `probe_from_root=0`; a `root` plugin in that tree is still refused) and `Unsafe`
    (group/other-writable, symlink or mixed owner → fail-closed exit 126). Fix `8741877` (merge
    `4db64e6`) replaces the earlier "refuse any non-root dir" policy that broke CI/dev/Steam Deck
    checkouts owned by the regular user while the daemon ran as root (`python_host_ready=false`).
    The probe runs with `-I -s`, `HOME=/` and `cwd=/`; the Python worker bootstrap uses the same
    isolated startup with controlled `HOME` (`/root` for root plugins), explicit `sys.path` and
    `cwd=plugin.dir`. `deploy/systemd/zerodeck.service` now uses `WorkingDirectory=/`.
  - **P0-03 PR preview artifact:** restored the `ci-package` upload (`14`-day retention) from the
    `docker` job and the `lifecycle` job downloading, checksum-verifying and qualifying it;
    `preview.yml` consumes the same SHA-bound artifact as before.
  - **P1-11 trust transaction:** online installs commit `state/trust.json` under the root
    `maintenance.lock` inside the host transaction before the commit marker, revalidating the
    monotonic sequence/floor against the latest on-disk trust state; a trust write failure rolls the
    host transaction back and a concurrent higher floor is never overwritten.
  - **P1-12 local manifest binding:** `deploy/update/install.sh` local verified mode delegates to
    `zerodeck-install install` so explicit `--sha256`/`--generation-sha256` are compared with the
    signed manifest and any divergence is rejected before the host transaction.
- **RPC (RX):** legacy HTTP RPC admitted asynchronously via `PendingRpcQueue` (no reactor sleep);
  explicit `CallOrigin` routes replies/errors/timeouts/discards between WS and HTTP;
  `CallCoordinator` is the single source of truth for the 16-call cap; `DISCARD` frames are
  delivered on upgrade/disable/uninstall/reload/watch/rollback/reconcile; O(1) coordinator
  indexing and drained `take_events()`.
- **Runtime resources and harness (FR):** bounded DNS resolver pool (4 workers / 64 queue) with
  cooperative cancellation and `.Resolve` deadline; disconnected `/fetch` cancel, `max_conns` cap
  and fast-poll backoff; supervised admin process groups on timeout/cancel/shutdown; periodic
  single-pass debug watcher; `tools/test-harness.py` reports runtime environmental skips.
- **Async plugin lifecycle (LC):** streaming private `0600` downloads and bounded reactor steps
  for installs/remote_binary; `start_plugin_worker`/`poll_worker_startup` startup state machine
  (boot starts workers in parallel but still waits initial readiness up to 12 s before `READY`);
  private verified archive copy before extraction; convergent journal/legacy-tree recovery.
- **Final verification (wave 4, `zerodeck-blood-dev:0.0.22-verify`, `BLOOD_TEST_TIMEOUT_MS=60000`):**
  `blood check` → `ok: check`; `blood test --engine native` → `ok listed=0 picked=778 executed=778
  passed=778 failed=0 skipped=0 refused=0`; `./tools/check-graph.sh` → `ok (43 pacotes)`;
  `./tools/check-version.sh` → `ok (0.1.7)`; `./tools/check-license.sh` → `ok (5 dependencias
  travadas, licencas e origens verificadas)`; `python3 tools/test-check-graph.py` → `ok (6/6)`.
