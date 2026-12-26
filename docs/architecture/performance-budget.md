# Performance budgets

These are engineering budgets for the Phase 4 release candidate, not Steam Deck measurements. Any
numbers observed on a physical device are optional context for a pull request or release note; they
never gate a merge or a channel.

> **Baseline at a glance:** `zerodeckd` release binary **9.5 MiB**, startup to first `/healthz`
> **62 ms p95**, idle RSS **9.4 MiB** measured on macOS arm64 with `ZERODECK_NATIVE=1 just perf`.
> Treat these as a pre-Blood development baseline, not a device guarantee; Blood native
> measurements are recorded in [`docs/migration/perf-review.md`](../migration/perf-review.md).

## Measured baseline

| Metric | Measured | Context |
|---|---:|---|
| Release binary | **9.5 MiB** | release profile |
| Launch to first `/healthz` reply | **62 ms p95** | p95 over 20 runs, empty plugin directory |
| Idle memory (RSS) | **9.4 MiB** | no plugin workers, CEF disabled for isolation |

## Budgets

| Metric | Budget | Notes |
|---|---:|---|
| Daemon launch to first `/healthz` reply, p95 | **≤ 150 ms** | release build, empty plugin directory |
| Idle daemon RSS | **≤ 16 MiB** | no plugin workers, CEF disabled for isolation |
| Idle CPU | **≤ 1.0% of one core** | measured over 5 s after a 1 s settle |
| Release binary | **no regression without a recorded reason** | report bytes in the PR |
| CEF context change to confirmed QAM, p95 | **≤ 2 s** | controlled simulated CDP, not Steam startup time |
| First interactive panel with an active integration, p95 | **≤ 250 ms** | simulated host |
| 100 CEF reinjections | **no unbounded attempts, connections, listeners or memory growth** | supervisor soak test |
| QAM renderer discovery | **once per injection/context**, never per render | bridge budget and tests |
| QAM tab patch | **one owned wrapper per renderer**, idempotent by tab id | adapter tests |
| QAM closed | **no visual polling**; heartbeat and inventory events only; status reads root state without spawning a controller process | app/panel tests, `ControllerAdmin` status path |
| QAM open | the plugin tab polls CEF + system status; health/update are only fetched on the system tab | `QamApp` poll effect |
| Admin call deadlines | check 180 s, plan 120 s, apply 30 s, status 15 s; controller operations never race the 30 s default | `wsrouter` route deadlines, controller timeouts |
| Operation lease | a live operation blocks new plans for 15 min, then becomes a terminal failure instead of polling forever; `status` and `operation(id)` apply the same reconciliation | `AdminOperationStore::active` |
| Admin transaction | plan creation and claim/operation reservation share one execution lock; no second controller subprocess is spawned by status polling | `lock_admin_execution` |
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
| Calls per plugin | **16** concurrent; extra calls wait for a slot | `SupervisorConfig::max_concurrent_calls` |
| Queued caller IPC bytes per plugin | **8 MiB** | `SupervisorConfig::max_queued_call_bytes`; released when the writer dequeues the line |
| Calls per WebSocket connection | **64** in flight + **1024** queued | `ServerConfig::ws_max_in_flight_calls`, `ws_max_queued_calls` |
| Calls across all WebSocket connections | **256** | `ServerConfig::ws_max_in_flight_calls_global` |
| Inbound WebSocket message | **16 MiB** | `ServerConfig::ws_max_message_bytes` |
| IPC newline-delimited JSON line or call | **4 MiB** | `MAX_IPC_LINE_BYTES`, `IPC_READER_LIMIT` |
| Python worker concurrent dispatches | **32** | `DEFAULT_MAX_IN_FLIGHT`, `--max-in-flight` |

The server deadline (`ServerConfig::rpc_timeout`) and supervisor deadline
(`SupervisorConfig::call_timeout`) are both 60 s by default; they bound waiting and queueing, not
plugin work. A timed-out Python method still runs.

## Method

- Build the daemon natively with `blood build daemon.main -o /tmp/zd-daemon` and run
  `deploy/perf/measure.sh /tmp/zd-daemon`; running in Docker measures the container, not the host.
- `just perf-workload` runs the controlled fixture with a Python worker under 200 RPC calls and
  reports RPC latency percentiles, idle/peak RSS and file-descriptor counts. It does not fabricate a
  CEF panel: CEF bookkeeping is covered by the supervisor soak test, and panel rendering is only
  observable in Steam.
- The script starts the daemon with `ZERODECK_DISABLE_CEF=1`, a temporary home and an empty plugin
  directory. It reports startup p95 over 20 runs, idle RSS, idle CPU and binary size. Cold macOS
  process starts are visible in the samples; 20 runs keep one outlier from becoming the headline.
- Budget breaches warn by default. Set `ZERODECK_PERF_STRICT=1` to fail the run.
- CEF bookkeeping is covered by `packages/runtime/steam/machine_tests.blood` (`patch slot prevents
  duplicate wrapper and restores only owned reference`, `mount slot prevents duplicate root and
  ignores stale generation callbacks`, `repeated failures enter safe mode within the window`).
- CDP connection cleanup and WebSocket framing are covered by `packages/runtime/cef_cdp/cdp_tests.blood`
  (`WS client handles ping/pong, unsolicited events, fragments, and close`, `WS client enforces
  RFC 6455 security checks, allowlist, and handshake timeout`).
- The soak test exercises supervisor bookkeeping with a fake driver and counts descriptors; RSS
  under CEF is reported only where the fixture measures it.
- Compare like with like: same host, release profile, empty plugin directory and no concurrent
  builds. Record the host, commit and binary digest alongside any number used in a release note.

The budgets are deliberately not part of required CI: shared runners vary too much for stable
millisecond thresholds. A release candidate records the measurement in its notes; a regression must
be explained or fixed.
