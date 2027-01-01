# Performance budgets

These are engineering budgets for the release candidate, not Steam Deck measurements. Any
numbers observed on a physical device are optional context for a pull request or release note; they
never gate a merge or a channel.

> **Historical pre-Blood baseline measurements (macOS arm64, not current runtime):** `zerodeckd`
> release binary **9.5 MiB**, startup to first `/healthz` **62 ms p95**, idle RSS **9.4 MiB**,
> measured on macOS arm64 with the removed pre-Blood perf script before the Blood rewrite. Treat
> these as historical development reference measurements only, not a device guarantee or a
> current-runtime result; capture a current baseline with `just bench-baseline`.

## Historical pre-Blood baseline measurements (macOS arm64, not current runtime)

| Metric | Measured | Context |
|---|---:|---|
| Release binary | **9.5 MiB** | pre-Blood baseline, release profile |
| Launch to first `/healthz` reply | **62 ms p95** | pre-Blood baseline, p95 over 20 runs, empty plugin directory |
| Idle memory (RSS) | **9.4 MiB** | pre-Blood baseline, no plugin workers, CEF disabled for isolation |

## Release binary sizes (Blood 0.0.30, Linux x86_64)

Current measurements. All seven release binaries built inside `zerodeck-blood-dev:0.0.30` with
`blood build --release --opt z <entry> -o <out>` at commit
`c62915233542cca2a0841b65011d74545a28f0a9` on 2027-01-01 (Linux x86_64, Ubuntu 26.04.1;
unstripped, matching `Dockerfile`). These baseline sizes are committed in
`bench/binary-size-budget.json` (`measured_with`, `binaries`, and `total`), which `just bench-gate`
enforces in the required `blood` CI job with a `+5%` or `+64 KiB` limit (whichever is larger). The
runtime baseline lives in `bench/baseline.json`.

| Binary | Blood 0.0.30 `--opt z` | Baseline bytes | Gate limit bytes |
|---|---:|---:|---:|
| `zerodeckd` | **1.90 MiB** | `1,994,824` | `2,094,566` |
| `zerodeckctl` | **1.79 MiB** | `1,876,480` | `1,970,304` |
| `zerodeck-release` | **2.22 MiB** | `2,324,360` | `2,440,578` |
| `zerodeck-install` | **1.24 MiB** | `1,298,136` | `1,363,672` |
| `zerodeck` | **0.73 MiB** | `760,824` | `826,360` |
| `zerodeck-recover` | **489 KiB** | `500,752` | `566,288` |
| `zerodeck-signer` | **459 KiB** | `469,544` | `535,080` |
| **Total** | **8.80 MiB** | **`9,224,920`** | **`9,686,166`** |

## Historical release binary sizes (Blood 0.0.29, Linux x86_64)

Historical record from the Blood 0.0.29 upgrade cycle. All seven release binaries built inside
`zerodeck-blood-dev:0.0.29` with `blood build --release --opt z <entry> -o <out>` at commit
`876c70d0afe209340242a78b3811d01926149c9f` on 2027-01-01 (Linux x86_64, Ubuntu 26.04.1;
unstripped, matching `Dockerfile`) using `just bench-baseline`.

| Binary | Blood 0.0.29 `--opt z` | Baseline bytes | Gate limit bytes |
|---|---:|---:|---:|
| `zerodeckd` | **1.89 MiB** | `1,978,328` | `2,077,245` |
| `zerodeckctl` | **1.78 MiB** | `1,861,632` | `1,954,714` |
| `zerodeck-release` | **2.20 MiB** | `2,310,376` | `2,425,895` |
| `zerodeck-install` | **1.22 MiB** | `1,283,352` | `1,348,888` |
| `zerodeck` | **0.71 MiB** | `747,160` | `812,696` |
| `zerodeck-recover` | **489 KiB** | `500,752` | `566,288` |
| `zerodeck-signer` | **459 KiB** | `469,544` | `535,080` |
| **Total** | **8.73 MiB** | **`9,151,144`** | **`9,608,702`** |

## Historical release build flags and binary sizes (Blood 0.0.28, Linux x86_64)

Historical record from the Blood 0.0.28 upgrade cycle. Release builds use
`blood build --release --opt z` in `Dockerfile` and the release lanes of `justfile`. The flag
matrix below selected `--opt z` (`--release` alone is `--opt 3`): it shrank the seven shipped
binaries by 30.4% and idle PSS by 14% with no reproducible benchmark regression, while LTO and
PGO did not prove a win in that toolchain/image.

All seven release binaries built inside `zerodeck-blood-dev:0.0.28` with
`blood build --release --opt z <entry> -o <out>` at commit
`f324d22cb938a060604a3b84cdd12497cda7b5e5` on 2026-12-31 (Linux x86_64, Ubuntu 26.04.1,
kernel `7.0.0-48-generic`, 2 vCPU, 8,126,108 KiB RAM; unstripped, matching `Dockerfile`):

| Binary | Blood 0.0.28 `--opt z` | Bytes |
|---|---:|---:|
| `zerodeckd` | **2.10 MiB** | `2,201,320` |
| `zerodeckctl` | **2.16 MiB** | `2,262,992` |
| `zerodeck-release` | **2.65 MiB** | `2,777,904` |
| `zerodeck-install` | **1.52 MiB** | `1,595,624` |
| `zerodeck` | **0.95 MiB** | `994,504` |
| `zerodeck-recover` | **593 KiB** | `607,600` |
| `zerodeck-signer` | **553 KiB** | `566,544` |

`zerodeckd` SHA-256: `c4629227cc4ef8918568bbdf2459dd724ede69d0d85d11a6db1a7d9ca025d76e`.
With the previous `--release` (`--opt 3`) flags at the same commit, `zerodeckd` was 3,210,176
bytes and all seven binaries totaled 15,821,000 bytes versus 11,006,488 bytes with `--opt z`.

### Build-flag matrix (B28-E-14)

Method: each variant built all seven release binaries sequentially in `zerodeck-blood-dev:0.0.28`
on the host above with `BLOOD_JOBS=2` and a fresh per-variant workspace cache seeded from the same
`v1/pkgs`/`git`/`toolchain` state (2026-12-31, commit `f324d22`). Runtime columns are medians of
three `zerodeck-bench run --profile smoke --targets zerodeck --scenario all` runs with
`ZERODECK_BENCH_IDLE_PLUGINS=0` against the variant `zerodeckd`, using the same baseline-built
`zerodeck-bench` binary. The host is a shared 2-vCPU VPS without a delegated cgroup
(`cpu_percent=N/A`), and the smoke profile has only 10 RPC samples, so latency/throughput values
are noisy; finalist choices were confirmed with five quick-profile RPC runs (below).

| Variant | Flags | All-7 build | All-7 bytes | `zerodeckd` bytes | Startup p50 | Idle PSS | Echo p50 | Throughput | Decision |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| baseline | `--release` | 119.1 s | 15,821,000 | 3,210,176 | 125.4 ms | 6,600 KiB | 2.48 ms | 626 req/s | reference (`--release` = `--opt 3`) |
| LTO thin | `--release --lto thin` | 358.1 s | 16,414,408 | 3,350,200 | 114.2 ms | 6,728 KiB | 2.36 ms | 869 req/s | rejected: 3.0x build, binaries 4-5% larger, no stable runtime win |
| LTO full | `--release --lto full` | 394.7 s | 15,949,688 | 3,155,664 | 130.6 ms | 6,442 KiB | 2.62 ms | 667 req/s | rejected: 3.3x build, <=1.7% smaller, no runtime win |
| `--opt 2` | `--release --opt 2` | 197.0 s | 15,273,400 | 3,088,048 | 117.5 ms | 6,448 KiB | 1.69 ms | 699 req/s | rejected: ~3% smaller, slower build, no clear win |
| `--opt 3` | `--release --opt 3` | 114.1 s | 15,821,000 | 3,210,176 | 120.2 ms | 6,584 KiB | 2.46 ms | 758 req/s | byte-identical to baseline |
| `--opt s` | `--release --opt s` | 223.7 s | 12,590,328 | 2,540,952 | 123.6 ms | 5,970 KiB | 2.41 ms | 924 req/s | rejected: 20% smaller but quick RPC regresses (below) |
| `--opt z` | `--release --opt z` | 190.2 s | 11,006,488 | 2,201,320 | 141.1 ms | 5,522 KiB | 2.39 ms | 826 req/s | **adopted**: -30.4% bytes, -14% PSS, no measured RPC regression |

Five-run quick-profile RPC medians confirmed the size flags: baseline (`--opt 3`) / `--opt s` /
`--opt z` gave `echo_ms_p50` 2.698 / 2.609 / 2.591 ms, `pipeline_echo_ms_p50` 2.840 / 2.976 /
2.870 ms, and `throughput_rps` 2623 / 2470 / 2561 req/s. `--opt s` shows a ~5% pipeline/throughput
regression; `--opt z` stays within noise and is faster on ping/echo, so `--opt z` was adopted.
The CLI also exposes `--opt 0` and `--opt 1`; they are unoptimized debug tiers dominated by
`--opt 3` and were not release candidates. PGO is exposed by `blood build --pgo=generate|use`, but
the pinned image lacks both `libclang_rt.profile.a` (instrumented link fails:
`ld.lld-21: error: cannot open /usr/lib/llvm-21/lib/clang/21/lib/x86_64-pc-linux-gnu/libclang_rt.profile.a`)
and `llvm-profdata` (required to merge `.profraw` into `.profdata`), so it could not be measured or
adopted without changing the image.

## Historical measured baseline (Blood 0.0.28 vs 0.0.26, Linux x86_64)

Measured on 2026-12-31 on the host above in `zerodeck-blood-dev:0.0.28` as uid 1000, using the
current release `zerodeck-bench` (in-process `pkg/http` transport, `native-pkg-http`), profile
`quick`, `ZERODECK_BENCH_IDLE_PLUGINS=0`, three runs per row and medians. `cpu_percent` is `N/A`
(no delegated cgroup); runs were sequential on a shared host, so individual startup/idle/RPC runs
have host noise (observed startup p50 spread roughly 125-200 ms; one p95 outlier above 750 ms).
The 0.0.28 daemon is commit `f324d22` (`--release --opt z`, SHA-256
`c4629227cc4ef8918568bbdf2459dd724ede69d0d85d11a6db1a7d9ca025d76e`); the 0.0.26 daemon is
`origin/main` commit `8906fe0` built in `zerodeck-blood-dev:0.0.26` with `--release` (SHA-256
`b764c917caa9e0cc68ed2a9150e3b2eb6f76354ca8ffbc2239a404af2aebe8ac`).

| Metric | 0.0.28 `--opt z` | 0.0.28 baseline `--opt 3` | 0.0.26 (current bench, same harness) | 0.0.26 own `zerodeck-bench` |
|---|---:|---:|---:|---:|
| Startup p50 / p95 (ms) | 135.3 / 155.3 | 137.3 / 149.0 | 142.2 / 157.6 | 232.3 / 263.1 |
| Idle PSS p50 / max (KiB) | 5,608 / 5,608 | 6,516 / 6,516 | 6,330 / 6,330 | 6,358 / 6,358 |
| `ping_ms` p50 / p95 / p99 | 0.192 / 1.349 / 2.389 | 0.163 / 1.176 / 1.809 | timeout (`/readyz`) | 10.851 / 12.189 / 13.041 |
| `echo_ms` p50 / p95 / p99 | 2.623 / 4.152 / 5.740 | 2.590 / 3.937 / 4.716 | timeout (`/readyz`) | 17.674 / 19.434 / 20.453 |
| `pipeline_echo_ms` p50 / p95 / p99 | 2.777 / 5.102 / 6.821 | 2.766 / 3.788 / 4.896 | timeout (`/readyz`) | 19.548 / 22.437 / 23.951 |
| `throughput_rps` | 2,560 req/s | 2,699 req/s | N/A | 418 req/s |
| `errors_total` | 0 | 0 | 1 (RPC timeout) | 0 |

The 0.0.26 own-bench column is context only: its `python-stdlib-websocket` transport adapter adds
~10 ms per ping/echo and is not comparable to the 0.0.28 `native-pkg-http` backend per the bench
comparability rules. The 0.0.26 daemon does not complete the current bench RPC scenario (the
current echo fixture/worker host never reaches `/readyz` within 30 s), so 0.0.26 RPC is not
comparable with the same harness; startup and idle PSS in the third column ran with the same
`zerodeck-bench` binary and empty plugin directory. With the default `bench-baseline` idle setting
(`ZERODECK_BENCH_IDLE_PLUGINS=1`), 0.0.28 `--opt z` measured 25,852 KiB idle PSS across 2
processes (daemon + one echo worker) and `echo_ms_p50` 2.793 ms / `pipeline_echo_ms_p50` 3.234 ms /
2,257 req/s (three quick runs; startup was noisy at 178.9 ms p50 / 206.9 ms p95).

Build-cache cold rebuild (`CACHE_FORMAT` 43 -> 47 in 0.0.27, kept in 0.0.28): on the same host a
fresh `f47` cache with only `v1/pkgs`/`git`/`toolchain` populated built `daemon.main --release --opt z`
in 44.7 s cold and 1.2 s warm (identical bytes, 307 MiB cache), versus 45.8 s cold for the 0.0.26
daemon in `zerodeck-blood-dev:0.0.26`. Subsequent builds reuse `f47`.

## Budgets

| Metric | Budget | Notes |
|---|---:|---|
| Daemon launch to first `/healthz` reply, p95 | **≤ 150 ms** | release build, empty plugin directory |
| Idle daemon PSS | **≤ 16 MiB** | `ZERODECK_BENCH_IDLE_PLUGINS=0` (no plugin workers), CEF disabled for isolation; with plugin workers record `idle_plugin_count` and `pss_processes_max` alongside the PSS |
| Idle CPU | **≤ 1.0% of one core** | validated dedicated cgroup v2 `cpu.stat` delta over the idle window; otherwise reported `N/A` with a reason |
| Release binary | **no regression without a recorded reason** | report bytes in the PR |
| CEF context change to confirmed QAM, p95 | **≤ 2 s** | controlled simulated CDP, not Steam startup time |
| First interactive panel with an active integration, p95 | **≤ 250 ms** | simulated host |
| 100 CEF reinjections | **no unbounded attempts, connections, listeners or memory growth** | supervisor soak test |
| QAM renderer discovery | **once per injection/context**, never per render | bridge budget and tests |
| QAM tab patch | **one owned wrapper per renderer**, idempotent by tab id | adapter tests |
| QAM closed | **no visual polling**; heartbeat and inventory events only; status reads root state without spawning a controller process | app/panel tests, controller status path |
| QAM open | the plugin tab polls CEF + system status; health/update are only fetched on the system tab | `QamApp` poll effect |
| Admin call deadlines | check 180 s, plan 120 s (page grace +5 s), other admin routes 65 s page budget; controller command subprocesses cap at 10 s | `DEFAULT_ROUTE_TIMEOUTS_MS` (`frontend/src/wsrouter.ts:375-389`), `ADMIN_COMMAND_DEADLINE_NS` (`apps/daemon/admin_runtime.blood:783`) |
| Operation lease | a live operation blocks new plans for 15 min, then becomes a terminal failure instead of polling forever; `status` and `operation(id)` apply the same reconciliation | `admin.is_active` (`packages/lifecycle/admin/decision.blood:51`), `admin.window` (`packages/lifecycle/admin/window.blood:100`), `admin_reconciled_operation` (`apps/daemon/admin_runtime.blood:573`) |
| Admin transaction | plan creation and claim/operation reservation coordinate via persisted state; status polling reads state without spawning a controller subprocess | `admin_status_json` (`apps/daemon/admin_runtime.blood:683`), `admin_start_apply_job` (`apps/daemon/admin_runtime.blood:1130`); note: `maintenance.lock` is acquired in `host_acquire_lock` (`apps/installer/host_install.blood:124`) |
| QAM reinjections | **no duplicate roots, tabs, listeners or patches** | regression/adapter tests |

Steam startup, plugin import time and the device's thermal state are external to these budgets.
The QAM discovery/patch/reinjection rows are structural budgets enforced by tests; physical QAM
latency is recorded only by the hardware QA in `qam-qa.md`.

## Concurrency budgets

These caps bound resource use so one plugin or client cannot exhaust the daemon. They are
correctness guards, not performance targets: hitting one queues, rejects or times out work, and is
not a latency or throughput regression.

| Guard | Default | Setting |
|---|---:|---|
| Calls per plugin | **16** concurrent; extra calls wait for a slot | `contracts.limits.WORKER_MAX_CONCURRENT_CALLS` |
| Queued caller IPC bytes per plugin | **8 MiB** | `contracts.limits.WORKER_MAX_QUEUED_CALL_BYTES`; released when the writer dequeues the line |
| Calls per WebSocket connection | **64** in flight + **1024** queued | `contracts.limits.WS_MAX_IN_FLIGHT_CALLS`, `WS_MAX_QUEUED_CALLS` |
| Calls across all WebSocket connections | **256** | `contracts.limits.WS_MAX_IN_FLIGHT_CALLS_GLOBAL` |
| Inbound WebSocket message | **16 MiB** | `contracts.limits.WS_MAX_MESSAGE_BYTES` |
| IPC newline-delimited JSON line or call | **4 MiB** | `contracts.limits.WORKER_MAX_IPC_LINE_BYTES` |
| Python worker concurrent dispatches | **32** | `contracts.limits.WORKER_MAX_IN_FLIGHT`, `--max-in-flight` |

The shared server/supervisor deadline (`contracts.limits.RPC_TIMEOUT_NS`) is 60 s by default; it
bounds waiting and queueing, not plugin work. A timed-out Python method still runs.

## Method

- One measurement path: the native `zerodeck-bench` binary built by `just bench`,
  `just bench-smoke` and `just perf`. It uses a Blood `pkg/http` HTTP/WebSocket client over
  loopback (no adapter process or JSON-Lines hop), measures RPC latency at the socket, reads PSS
  from `/proc/<pid>/smaps_rollup` over the validated target process tree, and reports CPU only from
  a validated dedicated cgroup v2 `cpu.stat` delta (otherwise `N/A` with a reason, never
  `ps %cpu`). Always build with `--release --opt z`; a debug binary or a different build-flag
  variant is not comparable. Running inside Docker measures the container, not the host.
- `just perf` and `just perf-workload` are compatibility aliases for the smoke benchmark profile
  (`all` and `rpc` respectively). The legacy `deploy/perf/measure.sh` and `workload.py` were
  retired instead of kept as a second implementation: they clocked Python startup inside startup
  samples, used RSS and decaying `ps %cpu`, and opened a new HTTP connection per workload call.
  Their methodology is replaced by `bench`'s monotonic in-process measurement, PSS attribution,
  validated cgroup CPU policy and persistent WebSocket pipeline.
- `just bench-smoke` runs the smoke profile (startup, idle, RPC) with no thresholds. Startup is
  measured through the complete readiness probe (`/healthz`, `/auth/token`, `/readyz` waiting for
  the Python host probe and expected workers, WebSocket open, `utilities/ping`,
  `loader/get_plugins`, fixture echo when expected); the additive `startup_phases` raw samples and
  `startup_phase_*` / `startup_daemon_*` metrics break that down per repetition. The startup
  scenario installs no plugin fixture (empty-plugin startup), while the idle scenario installs
  `ZERODECK_BENCH_IDLE_PLUGINS` echo fixtures (`0..=20`, default `1`) and waits for those workers
  so idle PSS covers the validated daemon + worker process tree.
- `just bench-baseline` captures a comparable baseline under
  `bench/results/baseline-<label>/` (default label is the pinned Blood version) and writes the
  seven release binary sizes plus SHA-256 digests to `binary-sizes.txt`; those binaries use the
  release flags (`--release --opt z`). The run artifacts include
  host fields (`/proc` kernel/OS/arch/CPUs/memory/hostname), source commit, measured daemon path
  and BLAKE3 binary digest, so results are reproducible. To compare two Blood toolchain versions,
  run the same recipe on each respective checkout/toolchain image on the same host/cgroup with
  the same `profile`, `ZERODECK_BENCH_IDLE_PLUGINS` and `ZERODECK_BENCH_CGROUP`; set
  `ZERODECK_BENCH_LABEL` to each version and pass `ZERODECK_BENCH_COMMIT` if `.git` is not mounted
  in the build container. To measure a previously built daemon with the current bench binary,
  place it under the workspace and set `ZERODECK_BENCH_DAEMON` plus the matching
  `ZERODECK_BENCH_LABEL`/`ZERODECK_BENCH_COMMIT`. Do not copy numbers across hosts or plugin
  counts.
- Non-gating microbenchmark/profile lanes: `just bench-save [name]` and `just bench-compare
  [baseline]` wrap `blood bench --save`/`--compare` over the pure `bench_*` functions in
  `bench/benchmarks.blood`, and `just bench-profile` wraps `blood profile --release --alloc` over a
  Blood entry. They complement, and never replace, the end-to-end `zerodeck-bench` suite.
- `just bench-gate` runs in the required `blood` CI job (`.github/workflows/ci.yml`) and enforces
  the deterministic gates: shipped binary sizes against `bench/binary-size-budget.json` (`+5%` or
  `+64 KiB` headroom), idle PSS against `bench/baseline.json` (`+15%` with a 1 MiB floor), zero
  error counts and required metrics present. The idle-PSS baseline is runner-class aware:
  `bench/baseline.json` carries memory-only `runner_classes` overrides, the `blood` CI job sets
  `ZERODECK_BENCH_RUNNER_CLASS=github-ubuntu-latest` to select the calibrated GitHub runner
  baseline, and `local-docker` is the default elsewhere. `just bench-smoke` remains
  threshold-free and writes the report. Timing comparisons are CV-guarded and advisory on shared
  runners (noisy metrics with CV > 20% are skipped); `--strict-timing` promotes `+15%` timing
  regressions to hard failures, and the retry-confirmed catastrophe backstop (`+40%` latency or
  `-35%` throughput) is always hard. There is no composite score and no historical mixing; the
  `ZERODECK_PERF_STRICT` switch belonged to the retired script and is no longer read.
- CEF bookkeeping is covered by `packages/runtime/steam/machine_tests.blood` (`patch slot prevents
  duplicate wrapper and restores only owned reference`, `mount slot prevents duplicate root and
  ignores stale generation callbacks`, `repeated failures enter safe mode within the window`).
- CDP connection cleanup and WebSocket framing are covered by `packages/runtime/cef_cdp/cdp_tests.blood`
  (`WS client handles ping/pong, unsolicited events, fragments, and close`, `WS client enforces
  RFC 6455 security checks, allowlist, and handshake timeout`).
- The soak test exercises supervisor bookkeeping with a fake driver and counts descriptors; RSS
  under CEF is reported only where the fixture measures it.
- Compare like with like: same host, release profile, plugin count (`idle_plugin_count`), transport
  backend (`native-pkg-http`) and no concurrent builds. Record the host, commit and binary digest
  from `environment.json` alongside any number used in a release note.

The deterministic budgets (binary sizes, idle PSS and errors) are enforced in required CI by
`just bench-gate` in the `blood` job. Millisecond timing thresholds stay advisory on shared runners
because they vary too much for stable gates; only the retry-confirmed catastrophe backstop fails.
A release candidate records the measurement in its notes; a regression must be explained or fixed.
