# Blood Migration CI Status

- **Date:** 2026-12-24
- **Tree audited:** `f019ec7` (`ygorsimoes/zd-hygiene-wip`, hygiene audit on top of `1811733`,
  PR #127)
- **Container image:** built from `tools/blood/Dockerfile` (digest-pinned `ubuntu:24.04`)
- **Tree shape:** 37 Blood manifests — 7 `apps/*`, 29 `packages/**`, 1 `tools/dto-gen`;
  42 `*_tests.blood` files. `packages/terminal` is a reserved README-only directory.
  See `docs/migration/layout.md` for the full map.

## Image Toolchain

| Component | Version |
| --- | --- |
| Blood | `0.0.22 (#22a8a91f, store vintage #97d9c993)` |
| Clang | `Ubuntu clang version 18.1.3 (1ubuntu1)` |
| LLD | `Ubuntu LLD 18.1.3 (compatible with GNU linkers)` |
| Python | `Python 3.12.3` |
| glibc (image) | `ldd (Ubuntu GLIBC 2.39-0ubuntu8.14) 2.39` |
| git | `git version 2.43.0` |

## Verification Summary

Commands run on 2026-12-24 in `zerodeck-blood-dev:0.0.22` with the host package cache
mounted at `/root/.cache/blood` and `--user 0:0` (the image does not bake
`$HOME/.cache/blood`; `blood` needs `blood pkg fetch` without the mount).

| Check | Result | Notes |
| --- | --- | --- |
| `./tools/check-version.sh` | pass | `check-version: ok (0.1.7)` |
| `./tools/check-graph.sh` | **fail** | Fails on `std.crypto` references outside the allowlisted `trust_crypto.blood` adapter: `packages/runtime/cef_cdp/transport.blood`, `apps/installer/host_install.blood`, `apps/release/archive.blood`. The container run reported 1 issue (`cef_cdp`); the host run reported all 3 because the `grep -vE ...` piped to `grep -qE ...` under `pipefail` can lose matches to SIGPIPE. Reserved areas; see Known Issues. |
| `blood pkg fetch` (clean `HOME`) | pass (historical) | `pkg: 4 verified dependencies`; requires `git` in `tools/blood/Dockerfile` |
| `blood check` | pass | `ok: check` (with package cache mounted; without it fails `run blood pkg fetch`) |
| `blood test --list` | pass | `listed=394 picked=394` workspace tests across 42 test files; no tests executed by `--list` |
| `blood test --engine native` | not re-run in this audit | Latest tree has 394 listed tests; earlier `cc4d5bf` snapshot passed 115/115 before later merges |
| `blood build` (7 apps) | historical pass | 7 apps built cleanly at `cc4d5bf`; `apps/cli` entrypoint is `zerodeck_cli.main` |
| `blood lint` | not re-run in this audit | Earlier snapshot had 28 `needless_clone` items fixed and 34 repo items + 28 upstream `http`/`tls` advice items remaining |

## Test Counts by Package (`blood test --list`)

Workspace run: `listed=394 picked=394 executed=0 passed=0 failed=0 skipped=0 refused=0`.
Per-package counts are namespace-prefix counts from the same list. 42 test files total.

| Package | Test files | Listed tests | Notes |
| --- | ---: | ---: | --- |
| `apps/cli` (`zerodeck_cli`) | 2 | 36 | `cli_tests.blood`, `exec_tests.blood` |
| `apps/controller` | 0 | 0 | Bootstrap shell; no tests yet |
| `apps/daemon` | 2 | 9 | `daemon_tests.blood`, `vertical_slice_tests.blood` |
| `apps/installer` | 1 | 5 | `installer_tests.blood` |
| `apps/recover` | 1 | 12 | `recover_tests.blood` |
| `apps/release` | 3 | 17 | `archive_tests.blood`, `doctor_tests.blood`, `version_tests.blood` |
| `apps/signer` | 0 | 0 | Bootstrap shell; no tests yet |
| `packages/contracts` | 1 | 11 | `contracts_tests.blood` |
| `packages/lifecycle/activation` | 1 | 18 | `activation_tests.blood` |
| `packages/lifecycle/admin` | 1 | 11 | `window_tests.blood` |
| `packages/lifecycle/backup` | 1 | 10 | `manifest_tests.blood` |
| `packages/lifecycle/boot_fs` | 1 | 4 | `boot_fs_tests.blood` |
| `packages/lifecycle/host` | 1 | 12 | `host_tests.blood` |
| `packages/lifecycle/host_fs` | 1 | 7 | `host_fs_tests.blood` |
| `packages/lifecycle/journal` | 1 | 6 | `journal_tests.blood` |
| `packages/lifecycle/journal_fs` | 1 | 7 | `journal_fs_tests.blood` |
| `packages/lifecycle/recover_reader` | 1 | 5 | `recover_reader_tests.blood` |
| `packages/lifecycle/selection` | 1 | 11 | `selection_tests.blood` |
| `packages/lifecycle/staging` | 1 | 6 | `staging_tests.blood` |
| `packages/lifecycle/trust` | 1 | 9 | `trust_tests.blood` |
| `packages/lifecycle/trust_crypto` | 1 | 9 | `trust_crypto_tests.blood` |
| `packages/platform/archives` | 2 | 12 | `tar_reader_tests.blood`, `zip_reader_tests.blood` |
| `packages/platform/network/policy` (`network_policy`) | 1 | 9 | `policy_tests.blood` |
| `packages/platform/notify` | 1 | 4 | `notify_tests.blood` |
| `packages/platform/processes` | 1 | 10 | `spawn_tests.blood`; includes root-only `drop_privs` test |
| `packages/platform/storage` | 4 | 26 | `durable_tests.blood`, `layout_tests.blood`, `ownership_tests.blood`, `safe_path_tests.blood` |
| `packages/platform/storage/pure` (`storage_pure`) | 0 | 0 | Covered indirectly by `storage`/`host_fs` tests |
| `packages/runtime/cef_cdp` | 1 | 6 | `cdp_tests.blood` |
| `packages/runtime/gateway_fetch` | 1 | 6 | `fetch_tests.blood` |
| `packages/runtime/gateway_http` | 1 | 13 | `gateway_tests.blood` |
| `packages/runtime/inventory` | 1 | 5 | `inventory_tests.blood` |
| `packages/runtime/plugins` | 1 | 20 | `plugins_tests.blood` |
| `packages/runtime/replay` | 1 | 12 | `replay_tests.blood` |
| `packages/runtime/steam` | 1 | 43 | `machine_tests.blood` |
| `packages/runtime/steam_bundle` | 1 | 6 | `bundle_tests.blood` |
| `packages/runtime/ws_session` | 1 | 12 | `session_tests.blood` |
| `tools/dto-gen` (`dto_gen`) | 1 | 5 | `dto_gen_tests.blood` |
| **Total** | **42** | **394** | **7 apps total; 5 apps with tests (controller/signer are shells)** |

> `packages/terminal` has no manifest or tests yet (reserved for block 16 — tui/dashboard).

## Built Binaries (historical snapshot)

Sizes, SHA-256 digests and max `GLIBC_` symbol floor measured at earlier commit `cc4d5bf`
before lint-only `needless_clone` cleanup. Not re-measured in this hygiene audit.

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

## Earlier Verification Pass Fixes (historical)

- `tools/blood/Dockerfile`: added `git` to `apt-get install` so `blood pkg fetch` works inside
  clean containers without a pre-populated host cache.
- `tools/blood/Dockerfile`: replaced `| head -n 1` with `| sed -n '1p'` under `pipefail` to avoid
  intermittent SIGPIPE (`exit code: 141`) during image builds.
- `tools/blood/README.md`: documented `git` and mounting `$HOME/.cache/blood` (or running
  `blood pkg fetch`).
- Removed 28 `advice lint[needless_clone]` findings across `gateway_http`, `notify`,
  `processes`, `steam`.

## Known Issues & Open Gaps

- **`check-graph.sh` fails on `std.crypto` outside `trust_crypto`:** `std.crypto.sha1` is
  called in `packages/runtime/cef_cdp/transport.blood` (reserved for the CEF worker) and
  `std.crypto.sha256` in `apps/installer/host_install.blood` and `apps/release/archive.blood`
  (release is reserved). The script's `grep -vE ...` piped to `grep -qE ...` under `pipefail` can
  under-report (1 issue in container vs 3 on host); fix the script's pipeline and/or route
  hashing through an allowlisted adapter in a follow-up.
- **`check-graph.sh` permission matrix is still partial:** it validates caps presence,
  `pkg/http`/crypto references and `allow_ffi` location, but does not parse the full §5.2
  dependency/capability matrix or transitive grants.
- **Bootstrap shells:** `apps/controller` and `apps/signer` are minimal placeholders with zero
  tests; `apps/installer` and other apps have narrower coverage than the pure packages.
- **`packages/platform/storage/pure` has no own test file:** its rules are covered indirectly
  through `storage` and `host_fs` tests.
- **`packages/terminal` is reserved only:** `README.md` placeholder; dashboard/TUI package is
  block 16 work and has no manifest or tests yet.
- **`pkg/verify` offline models absent:** no property/model-checking proofs are checked in yet;
  `TODO(verify)` markers remain in activation/admin tests because `pkg/verify` is not cached in
  the pinned offline dev image.
- **Query auth (`?auth=`) & HTTP route parity:** `gateway_http/auth.blood` restricts `?auth=`
  strictly to `/ws` and `/fetch` (`is_query_auth_path`); full route parity (all 18 HTTP routes,
  `/methods`, streaming `/fetch`) is not yet wired into `apps/daemon`.
- **Entrypoint naming:** `apps/cli/package.blood` declares `zerodeck_cli.main` while package
  name is `cli`; `blood build cli.main` fails with `expected exactly one build entry: cli.main`.
  See naming deviations in `docs/migration/layout.md`.
- **Offline package cache:** `tools/blood/Dockerfile` does not bake `$HOME/.cache/blood` into
  the image; offline runs must mount the host cache or run `blood pkg fetch` once with network
  access.
- **Transitive `pkg/http` capabilities:** `workspace.blood` grants `.Clock`, `.Fs` and `.Net`
  transitively for `schedule`, `tls` and `tls.io`; `tools/check-graph.sh` blocks direct
  `tls`/`tls.io` dependencies and TLS references inside `packages/runtime/gateway*`.
- **Root-only test gating:** `processes.spawn drop_privs` returns early when `euid != 0`; run
  with `--user 0:0` to exercise credential dropping.
- **Tooling gaps:** Blood 0.0.22 has no line-coverage tool equivalent to `llvm-cov`, and
  `blood test --fuzz` runs on the VM rather than libFuzzer.
- **No Steam Deck / Game Mode hardware run** has been performed yet.
