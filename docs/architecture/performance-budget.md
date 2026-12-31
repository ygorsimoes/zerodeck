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

## Current release binary sizes (Blood 0.0.28, Linux x86_64)

All seven release binaries built inside `zerodeck-blood-dev:0.0.28` with
`blood build --release <entry> -o <out>` (unstripped, matching `Dockerfile`) at commit
`7d9749e0f362e85aaae315f41aa2c8997e887351` (previous Blood 0.0.26 measurements shown for reference):

| Binary | Blood 0.0.28 | Bytes | Blood 0.0.26 (prior) |
|---|---:|---:|---:|
| `zerodeckd` | **3.04 MiB** | `3,192,112` | 3.02 MiB |
| `zerodeckctl` | **3.04 MiB** | `3,185,168` | 2.62 MiB |
| `zerodeck-release` | **3.70 MiB** | `3,876,128` | 2.39 MiB |
| `zerodeck-install` | **2.12 MiB** | `2,223,832` | 1.63 MiB |
| `zerodeck` | **1.30 MiB** | `1,359,672` | 991 KiB |
| `zerodeck-recover` | **827 KiB** | `846,880` | 426 KiB |
| `zerodeck-signer` | **747 KiB** | `765,040` | 337 KiB |

Stripping `zerodeckd` changes its size only from `3,192,112` to `3,192,104` bytes. Smoke-profile
benchmark numbers (`startup`, `idle` with 1 echo plugin, `rpc`) run via `just bench-smoke`;
capture matched multi-run baselines on the same host/cgroup with `just bench-baseline` (see Method)
and commit only measured values with their recorded commit, binary digest and host fields.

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
  `ps %cpu`). Always build with `--release`; a debug binary is not comparable. Running inside
  Docker measures the container, not the host.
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
  seven release binary sizes plus SHA-256 digests to `binary-sizes.txt`. The run artifacts include
  host fields (`/proc` kernel/OS/arch/CPUs/memory/hostname), source commit, measured daemon path
  and BLAKE3 binary digest, so results are reproducible. To compare Blood 0.0.26 with 0.0.28, run
  the same recipe on each respective checkout/toolchain image on the same host/cgroup with the
  same `profile`, `ZERODECK_BENCH_IDLE_PLUGINS` and `ZERODECK_BENCH_CGROUP`; set
  `ZERODECK_BENCH_LABEL=0.0.26` / `0.0.28` and pass `ZERODECK_BENCH_COMMIT` if `.git` is not
  mounted in the build container. To measure a previously built 0.0.26 daemon with the current
  bench binary, place it under the workspace and set `ZERODECK_BENCH_DAEMON` plus the matching
  `ZERODECK_BENCH_LABEL`/`ZERODECK_BENCH_COMMIT`. Do not copy numbers across hosts or plugin
  counts.
- Budget breaches are reviewed manually from the report; the benchmark suite has no threshold
  gate, no warning/strict environment switch, no composite score and no historical mixing. The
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

The budgets are deliberately not part of required CI: shared runners vary too much for stable
millisecond thresholds. A release candidate records the measurement in its notes; a regression must
be explained or fixed.
