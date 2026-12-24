# Blood Migration CI Status

- **Date:** 2026-12-24
- **Base branch commit tested:** `cc4d5bf` (`refactor/zerodeck-blood`, PR #127)
- **Container image:** built from `tools/blood/Dockerfile` (digest-pinned `ubuntu:24.04`)

## Image Toolchain

| Component | Version |
| --- | --- |
| Blood | `0.0.22 (#22a8a91f, store vintage #97d9c993)` |
| Clang | `Ubuntu clang version 18.1.3 (1ubuntu1)` |
| LLD | `Ubuntu LLD 18.1.3 (compatible with GNU linkers)` |
| Python | `Python 3.12.3` |
| glibc (image) | `ldd (Ubuntu GLIBC 2.39-0ubuntu8.14) 2.39` |
| git | `git version 2.43.0` (added in this pass) |

## Verification Summary

| Check | Result | Notes |
| --- | --- | --- |
| `./tools/check-version.sh` | pass | `check-version: ok (0.1.7)` |
| `./tools/check-graph.sh` | pass | `check-graph: ok (14 pacotes)` |
| `blood pkg fetch` (clean `HOME`) | pass | `pkg: 4 verified dependencies` (required adding `git` to `tools/blood/Dockerfile`) |
| `blood check` | pass | `ok: check` |
| `blood test --engine native` | pass | `115/115` executed and passed (`--user 0:0`, `0` failed, `0` skipped, `0` refused) |
| `blood build` (7 apps) | pass | All 7 apps built cleanly; `apps/cli` entrypoint is `zerodeck_cli.main` |
| `blood lint` | exit 1 (warnings) | 28 `needless_clone` items fixed; 34 repo items remain (plus 28 upstream `http`/`tls` advice items) |

## Native Test Counts by Package

Executed at workspace root with `docker run --rm --user 0:0` and `blood test --engine native`.
Per-package counts match `blood test --list` (`115` total).

| Package | Passed | Refused | Notes |
| --- | ---: | ---: | --- |
| `apps/cli` (`zerodeck_cli`) | 22 | 0 | Contract-only phase (block 09a) |
| `apps/controller` | 0 | 0 (1 when targeted) | Bootstrap shell; `blood test --list apps/controller` refuses with `no matching tests` |
| `apps/daemon` | 0 | 0 (1 when targeted) | Bootstrap shell; no tests yet |
| `apps/installer` | 0 | 0 (1 when targeted) | Bootstrap shell; no tests yet |
| `apps/recover` | 0 | 0 (1 when targeted) | Bootstrap shell; no tests yet |
| `apps/release` | 0 | 0 (1 when targeted) | Bootstrap shell; no tests yet |
| `apps/signer` | 0 | 0 (1 when targeted) | Bootstrap shell; no tests yet |
| `packages/lifecycle/journal` | 6 | 0 | Pure journal parser/reconciler |
| `packages/lifecycle/recover_reader` | 5 | 0 | Independent recovery reader vs shared corpus |
| `packages/platform/notify` | 4 | 0 | `sd_notify` Unix/abstract socket tests |
| `packages/platform/processes` | 10 | 0 | Includes root-only `drop_privs` test (executed under `--user 0:0`) |
| `packages/runtime/gateway_http` | 13 | 0 | Loopback HTTP/WS adapter over `pkg/http` |
| `packages/runtime/steam` | 43 | 0 | Pure CEF state machine and QAM mode rules |
| `packages/runtime/ws_session` | 12 | 0 | Pure RFC 6455 session codec and state machine |
| **Total** | **115** | **0** | Workspace run: `executed=115 passed=115 failed=0 skipped=0 refused=0` |

## Built Binaries

Sizes, SHA-256 digests, and max `GLIBC_` symbol floor (`objdump -T`) for the binaries built at commit `cc4d5bf` before lint-only `needless_clone` cleanup:

| Entry | Output | Size (bytes) | `GLIBC_` floor | SHA-256 |
| --- | --- | ---: | --- | --- |
| `daemon.main` | `/tmp/zd-daemon` | 113344 | `GLIBC_2.34` | `4289c91e048260967a57d4c54a8231a8734d9faca37bc631b9d220d4932de919` |
| `zerodeck_cli.main` | `/tmp/zd-cli` | 212224 | `GLIBC_2.34` | `70cd554134925f4994bbd70ab7ce440256799f8ace3e058805b140d80127b865` |
| `controller.main` | `/tmp/zd-controller` | 113344 | `GLIBC_2.34` | `574157cb0c083252f892a9015d33cfb788c2d67b21fb3ad9eb485516f01a7a2e` |
| `installer.main` | `/tmp/zd-installer` | 113344 | `GLIBC_2.34` | `06476fb77f47c69d0180b0c54a7d75f4d167056389c10c47f032b8fee9498638` |
| `recover.main` | `/tmp/zd-recover` | 113344 | `GLIBC_2.34` | `a8fca136f750d4e02df779dbef7af1ff2d244d0381b0542f5963fef38b4491d` |
| `release.main` | `/tmp/zd-release` | 113344 | `GLIBC_2.34` | `219cfca3c4d0eef686ec5923bbcf542cecb498a0dff30c1969facf01872013bb` |
| `signer.main` | `/tmp/zd-signer` | 113344 | `GLIBC_2.34` | `c721b66d664ff4db23b2a307c4ef558a4b0096256bc88ab85c51c258061e6530` |

`ldd /tmp/zd-daemon` (and `/tmp/zd-cli`) links only `libc.so.6`:

```text
linux-vdso.so.1
libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6
/lib64/ld-linux-x86-64.so.2
```

## Fixes Applied in This Verification Pass

- `tools/blood/Dockerfile`: added `git` to `apt-get install` so `blood pkg fetch` works inside clean containers without a pre-populated host cache.
- `tools/blood/Dockerfile`: replaced `| head -n 1` with `| sed -n '1p'` under `pipefail` to avoid intermittent SIGPIPE (`exit code: 141`) during image builds.
- `tools/blood/README.md`: documented `git` and mounting `$HOME/.cache/blood` (or running `blood pkg fetch`).
- Removed 28 `advice lint[needless_clone]` findings across:
  - `packages/runtime/gateway_http/gateway.blood` (1)
  - `packages/platform/notify/notify_tests.blood` (7)
  - `packages/platform/processes/spawn_tests.blood` (5)
  - `packages/runtime/steam/qam_mode.blood` (2)
  - `packages/runtime/steam/machine.blood` (4)
  - `packages/runtime/steam/machine_tests.blood` (9)

## Known Issues & Open Gaps

- **Remaining `blood lint` findings (34 repo items; 28 upstream `http`/`tls` advice items):**
  - `24 warning lint[unwired_export]` in `apps/cli`: expected during contract-only phase (block 09a) until block 09b wires the controller executor.
  - `2 warning lint[empty_catch_swallow]`: `apps/cli/main.blood:14` (`write_stdout_line`) and `packages/platform/processes/spawn_tests.blood:77` (`pdeath_aux_parent` best-effort error-path write).
  - `1 warning lint[sleep_in_test]`: `packages/platform/processes/spawn_tests.blood:267` (real `pdeathsig` delivery wait after parent `SIGKILL`).
  - `2 advice lint[large_copy_struct]`: `notify.UnixSockAddr` (110 B) and `processes.SpawnReq` (96 B), kept as-is for FFI/ABI layout.
  - `2 advice lint[bool_param_flag]`: `steam.make_qam` and `zerodeck_cli.qam_status_json` (public signatures kept unchanged).
  - `1 advice lint[swappable_str_params]`: `steam.decide_bootstrap_reuse` (public signature kept unchanged).
  - `2 advice lint[silent_try_discard]`: `packages/runtime/gateway_http/ws_loop.blood:584` and `:854` (teardown deregister/close).
- **`pkg/verify` offline models absent:** no property/model-checking proofs are checked in yet.
- **Query auth (`?auth=`) & HTTP route parity:** `gateway_http/auth.blood` restricts `?auth=` strictly to `/ws` and `/fetch` (`is_query_auth_path`); full route parity (all 18 HTTP routes, `/methods`, streaming `/fetch`) is not yet wired into `apps/daemon`.
- **Entrypoint naming:** `apps/cli/package.blood` declares `zerodeck_cli.main`; `blood build cli.main` fails with `error: expected exactly one build entry: cli.main`.
- **Offline package cache:** `tools/blood/Dockerfile` does not bake `$HOME/.cache/blood` into the image; offline runs must mount the host cache or run `blood pkg fetch` once with network access.
- **Bootstrap shells:** `controller`, `daemon`, `installer`, `recover`, `release`, and `signer` are still minimal placeholders with zero tests.
- **Transitive `pkg/http` capabilities:** `workspace.blood` grants `.Clock`, `.Fs`, and `.Net` transitively for `schedule`, `tls`, and `tls.io`; `tools/check-graph.sh` blocks direct `tls`/`tls.io` dependencies and TLS references inside `packages/runtime/gateway*`.
- **Root-only test gating:** `processes.spawn drop_privs` returns early when `euid != 0`; run with `--user 0:0` to exercise credential dropping.
- **Tooling gaps:** Blood 0.0.22 has no line-coverage tool equivalent to `llvm-cov`, and `blood test --fuzz` runs on the VM rather than libFuzzer.
- **No Steam Deck / Game Mode hardware run** has been performed yet.
