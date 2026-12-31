# `bench` — ZeroDeck benchmark suite (v1)

`bench` is a small, reproducible benchmark harness for comparing ZeroDeck with alternative
loaders through their public interfaces. It is a non-shipped root workspace package (`bench`,
entry `bench.main`): its binary is `zerodeck-bench`, built only for development and reporting, and
it is never copied into the runtime image or release archives.

The v1 suite executes the `startup`, `idle` and `rpc` scenarios against the qualified ZeroDeck
target, writes `environment.json`, `results.json` and `report.md` under a unique run directory,
and keeps every unavailable metric explicit as `null`/`N/A` with a reason. There is no composite
score, no performance verdict, no threshold gate and no FPS/energy inference.

## V1 scope

In scope for v1:

- Scenarios: `startup`, `idle`, `rpc` (sequential latency and bounded-concurrency pipeline).
  Startup latency spans daemon spawn through the complete readiness probe (`/healthz`,
  `/auth/token`, `/readyz` waiting for the Python host probe and expected workers, WebSocket open,
  `utilities/ping`, `loader/get_plugins` and fixture echo when expected). The startup scenario
  installs no plugin fixture (empty-plugin startup); the idle scenario installs
  `ZERODECK_BENCH_IDLE_PLUGINS` echo fixtures (default `1`) and waits for their workers so PSS
  covers the daemon plus worker process tree. Per-repetition client and daemon phase breakdowns
  are recorded in the additive `startup_phases` raw fields and `startup_phase_*` /
  `startup_daemon_*` metrics.
- Profiles: `smoke` and `quick` only (exact numbers below).
- Qualified target: `zerodeck` only. The static registry also lists `decky` and `decky-rust`,
  but both are refused at preflight with exit `2` (`not qualified in v1: requires
  operator-provided release artifact and isolation; see bench/README.md`). Nothing is downloaded
  or simulated.
- Outputs: run-local raw JSON and Markdown report under `bench/results/<run-id>/`, ignored by git.
- Honest Linux metrics: PSS via `/proc/<pid>/smaps_rollup` only for a validated target process
  tree; CPU via a validated dedicated cgroup v2 only, otherwise `N/A` with an explicit reason.
- `just bench` / `just bench-smoke` recipes that build the release binaries and run them as a
  non-root container user, plus a `blood` CI smoke step with no thresholds.

Explicitly deferred (not in v1): `scale`, `soak`, the `full` profile, third-party target
qualification and adapters, remote downloads, Cloud/CEF/Game Mode, QAM, FPS/frame time/energy
measurements, composite scores and performance gates for merge/release. The legacy
`deploy/perf` shell/Python budget tooling has been retired; `just perf` and `just perf-workload`
now forward to this suite. `--scenario scale`,
`--scenario soak`, `--profile full`, and unknown targets/profiles/scenarios are usage errors
(exit `2`).

## CLI

```sh
zerodeck-bench run [--profile <smoke|quick>] [--targets <list>] \
    [--scenario <startup|idle|rpc|all>] [--output <dir>]
zerodeck-bench runtime-smoke <base-url> <build-id> [ok|fail]
zerodeck-bench browser-smoke <base-url> [chrome-path]
zerodeck-bench fake-daemon [--mode <MODE>] [--host <HOST>] [--port <PORT>]
zerodeck-bench --help
zerodeck-bench --version
zerodeck-bench --list-targets
```

- `runtime-smoke <base-url> <build-id> [ok|fail]`: exercises a packaged daemon over loopback HTTP
  and WebSocket (`bench/runtime_smoke.blood`).
- `browser-smoke <base-url> [chrome-path]`: drives the packaged frontend E2E harness in headless
  Chrome/Chromium over CDP (`bench/browser_smoke.blood`). Chromium stays external; exits `77` when
  absent (or `1` when `ZERODECK_BROWSER_REQUIRED=1`).
- `fake-daemon [--mode <mode>] [--host <host>] [--port <port>]`: tiny loopback listener fixture
  used by `bench/lifecycle_tests.blood` (`bench/fake_daemon.blood`). Modes: `graceful`
  (default), `ignore-term`, `orphan-leader`, `exit-early`, `no-listen`, and `sleep` (internal
  grandchild helper). `lifecycle_tests.blood` uses `ZERODECK_BENCH_BIN` or
  `.blood/bin/zerodeck-bench` when present and otherwise builds `bench.main` with
  `blood build --offline`.
- `run` is the default benchmark subcommand and must be explicit; omitting it is a usage error (exit `2`).
- `--profile`: `smoke` or `quick`; default `quick`.
- `--targets`: comma-separated ids `zerodeck`, `decky`, `decky-rust`; default `zerodeck`.
  Unqualified targets are refused during preflight with exit `2` before any directory is created.
- `--scenario`: `startup`, `idle`, `rpc` or `all`; default `all` (`all` excludes deferred soak).
- `--output`: non-empty output directory; default `bench/results` (empty/whitespace is exit `2`).
- `--list-targets`: prints the static registry with display name, protocol family, qualification
  status and refusal reason.
- Exit codes: `0` valid execution (including `N/A` metrics); `1` scenario or infrastructure
  errors (partial results are still written when execution produced them); `2` CLI usage or
  preflight refusal.

`bench/run.sh` is a thin bootstrap for local use: it resolves the repository root independently
of the caller's working directory, locates the binary from `ZERODECK_BENCH_BIN` or
`.blood/bin/zerodeck-bench`, prints the build command if the binary is missing, and `exec`s it
with the original arguments. Internal resources (fixture template, `VERSION`) are resolved from
`ZERODECK_BENCH_ROOT`, then by walking up from the real cwd, then by walking up from the
executable path (`/proc/self/exe`, argv[0] fallback), so the binary works from any cwd such as
`/tmp`. `--output` stays relative to the caller's cwd. Build the binary with:

```sh
blood build --release bench.main -o .blood/bin/zerodeck-bench
```

## `just` recipes

```sh
just bench                      # quick, zerodeck, all scenarios (defaults)
just bench smoke zerodeck rpc   # profile, comma-separated targets, scenario selector
just bench-smoke                # smoke, zerodeck, all scenarios (CI smoke)
just bench-baseline             # quick, zerodeck, all scenarios under bench/results/baseline-<label> + binary sizes
```

The public recipes forward to private helpers:

- `_bench-build` builds `bench.main` to `.blood/bin/zerodeck-bench` and the measured daemon
  `daemon.main` to `.blood/bin/zerodeckd` in `zerodeck-blood-dev:0.0.29` through the shared
  `blood` wrapper: `--user "${DEV_UID}:${DEV_GID}"` (the invoking caller, from `id -u`/`id -g`),
  `HOME=/home/dev`, `BLOOD_CACHE_DIR=/home/dev/.cache/blood`, and the cache directory
  (`ZERODECK_BLOOD_CACHE` or `~/.cache/blood`) is created as the caller before being
  bind-mounted at `/home/dev/.cache/blood`. Build artifacts and the mounted cache are therefore
  owned by the invoking user, never root, and the cache-ownership guard accepts the cache in both
  local and CI runs. With `ZERODECK_NATIVE=1` it uses the local Blood 0.0.29 toolchain.
- `_bench` creates `bench/results` as the invoking user with the caller's umask (no
  world-writable `chmod`) and runs the binary in the pinned container as the same
  `DEV_UID:DEV_GID` caller with the same `HOME=/home/dev`/cache mount conventions. The image
  provides Python 3.14 and glibc 2.43, satisfying the Python >= 3.10 / glibc >= 2.36
  requirements. Plugin workers refuse to load when the daemon runs as root, so the run step is
  never root. The repository is mounted at `/workspace`, results persist under
  `bench/results` on the host (owned by the caller), and
  `ZERODECK_BENCH_DAEMON`, `ZERODECK_BENCH_CGROUP`, `ZERODECK_BENCH_IDLE_PLUGINS`,
  `ZERODECK_BENCH_COMMIT`, `ZERODECK_BENCH_ROOT` and `ZERODECK_PYTHON_HOST` are forwarded when
  set. `_bench-baseline` also records the seven release binary sizes and SHA-256 digests under the
  baseline output directory.
- Native mode refuses to run as root for the same worker reason; run it as a normal user.

Typical local container run: `just bench-smoke` or `just bench quick zerodeck all`. `just perf`
and `just perf-workload` are compatibility aliases for `just bench smoke zerodeck all` and
`just bench smoke zerodeck rpc`.

Pure-function microbenchmarks live in `bench/benchmarks.blood` (`bench_*` entries for the `/ws`
client parser) and use Blood's own `blood bench` lane: `just bench-save [name]` records a baseline
and `just bench-compare [baseline]` compares against it; `just bench-profile` wraps
`blood profile --release --alloc` over a Blood entry. These lanes are non-gating and separate
from the v1 end-to-end suite and its comparability rules.

## Environment knobs

| Variable | Purpose |
|---|---|
| `ZERODECK_BENCH_DAEMON` | Path to the daemon binary to measure (container path when using `just`; default `.blood/bin/zerodeckd`, then `zerodeckd` on `PATH`) |
| `ZERODECK_BENCH_ROOT` | Explicit repository root containing `bench/fixtures/echo`; otherwise resolved from cwd ancestors then executable ancestors |
| `ZERODECK_BENCH_IDLE_PLUGINS` | Echo fixture workers installed for the idle scenario (`0..=20`, default `1`; `0` measures the empty daemon-only tree) |
| `ZERODECK_BENCH_COMMIT` | Optional commit override recorded in `environment.json` `build.commit` (useful when `.git` is not mounted inside the container); otherwise env `GITHUB_SHA` or the repository `.git` HEAD is read |
| `ZERODECK_BENCH_CGROUP` | Absolute path to a delegated dedicated cgroup v2 directory under `/sys/fs/cgroup` for CPU measurement (validated and membership-verified; unset/invalid yields `cpu_percent = N/A` with the reason) |
| `ZERODECK_BENCH_BIN` | Binary override used by `bench/run.sh` (default `.blood/bin/zerodeck-bench`) |
| `ZERODECK_BLOOD_CACHE` | Host Blood package cache mounted at `/home/dev/.cache/blood` by the bench recipes (default `~/.cache/blood`, created as the caller) |
| `ZERODECK_PYTHON_HOST` | Explicit Python host package directory forwarded to the launched daemon/plugin workers (overrides repo discovery) |

## V1 profile numbers

These values are compiled into `ProfileSpec` in `bench/types.blood`.

| Parameter | `smoke` | `quick` |
|---|---:|---:|
| Startup repetitions per target/config | 2 | 5 |
| Idle stabilization | 1 s | 5 s |
| Idle measurement duration | 3 s | 15 s |
| Independent idle sessions | 1 | 1 |
| RPC warm-up calls (excluded) | 5 | 50 |
| RPC calls per operation and session | 10 | 500 |
| Independent RPC sessions | 1 | 1 |
| RPC in-flight calls (pipeline phase) | 2 | 8 |
| Startup timeout | 30 s | 30 s |
| Per-call timeout | 5 s | 5 s |
| Stop timeout (above the 12 s drain budget) | 15 s | 15 s |

`smoke` and `quick` are not publication-grade populations. Quantiles use nearest-rank and report
sample count `n` and errors; high quantiles at small `n` are shown honestly as such.

## Output artifacts and schema

Each run creates `<output>/<run-id>/` where `run-id` is deterministic from the UTC start time,
profile, targets and scenario slug, e.g. `20261227T083015Z-quick-zerodeck-all`; if that directory
already exists a collision suffix (`-2`, `-3`, ...) is appended. Scenario scratch lives under
`<run-dir>/scratch` and is always removed after the run (including failures).

```text
bench/results/<run-id>/
├── environment.json   # schema_version: 1
├── results.json       # schema_version: 1
├── report.md          # derived from the same data as the JSON files
└── logs/              # sanitized retained failure logs (empty when none)
```

- `environment.json` records `run_id`, `created_at` (UTC ISO-8601), profile, scenarios, targets,
  mode (`headless-loopback`), scope (`single-target-isolated`), toolchain (`zerodeck_version`
  from `VERSION`, `zerodeck_bench_version`, `blood_version` when obtainable), host info
  (`hostname`, `kernel`, `os`, `arch`, `cpus`, `mem_total_kib`; missing fields are `null` with
  `missing` and `reason`), build metadata (`commit`, measured daemon `binary_path`, BLAKE3
  `binary_digest`, `binary_size_bytes`, `reason`), effective `uid`, `transport_backend`
  (`native-pkg-http`) with the in-process client description, cgroup validation (`available`,
  `path`, `reason`), fixture metadata (`name`, `template_version`, `count`, file names/byte
  lengths, a labelled non-cryptographic FNV-1a 32 fingerprint), execution order and notes
  (including that startup timing covers the in-process readiness probe). It never contains auth
  tokens or secrets.
- `results.json` references `environment.json`, echoes the comparability context, and serializes
  every scenario result: `target`, `scenario`, `profile`, `attempt`, `status`
  (`ok|error|unsupported|not_comparable`), `error_class`, `error_detail`, `metrics`
  (`name`, `unit`, `value|null`, `status`, `reason|null`, `n|null`) and `raw` (startup ns
  samples, per-repetition `startup_phases` client/daemon breakdowns, `idle_plugin_count`, PSS
  points in KiB with process count/completeness/missing PIDs, CPU windows, ping/echo/pipeline ns
  samples, pipeline window and success/error counts, warm-up calls, session id, readiness
  version/build id, error counts by class). Additive metrics include `startup_phase_*_ms_p50/p95`
  and `startup_daemon_*_ms_p50/p95`, `pss_processes_max`, and `idle_plugin_count`. Raw data is
  sufficient to recompute the reported statistics. Unavailable metrics are `value: null` with
  `unsupported` and a reason, never `0`.
  JSON and Markdown files are written atomically (durable sibling temp + rename) with mode `0644`.
- `report.md` has a header (run id, date, profile, targets, host/kernel/arch, transport backend,
  cgroup availability, fixture fingerprint, toolchain/ZeroDeck version), one section per
  scenario with a compact table (`metric | value | unit | n | status/notes`), error counts and
  scenario error classes, and a comparison table when a run contains multiple comparable rows.
  It contains no composite score, verdicts or FPS/energy inference.
- `logs/`: if a scenario fails, scratch daemon logs are copied into `logs/` after credential
  shapes (`auth=`, `token=`, `X-Decky-Auth:`, `Authorization:`, `api_key=`, `secret=`, and JSON
  `"token"`/`"auth"`/`"api_key"`/`"secret"` fields with optional spaces around `:`) are
  redacted case-insensitively. When nothing failed the directory stays empty.

### Comparisons

`delta_percent(reference, compared) = (compared - reference) / reference * 100` only when
`reference > 0`; otherwise the delta is `None` and the report marks the row `not_comparable`
(reference zero/non-positive) instead of dividing by zero. Two rows are comparable only when the
profile, transport backend, fixture (name/version/fingerprint), mode/scope and host context
(kernel, OS, arch, CPUs, memory) match; otherwise the report prints `not_comparable` with the
reason. Direction is explicit: lower is better for latency, memory, CPU, descriptor and error
metrics; higher is better for throughput; other counters are neutral. Results from different
runs are never mixed, and historical runs are never used as a baseline.

## Transport decision

The v1 RPC transport is a **native Blood client** built directly on `pkg/http` framing primitives
(`http.format_request_head`, `http.parse_reply`, `http.parse_reply_head`, `http.ws_encode_frame`,
`http.ws_decode_frame`, `http.websocket_accept_key`) over loopback TCP (`std.sys.Net` +
`std.sys.Poll`). There is no external adapter process, no JSON-Lines hop and no TLS.

Reasons:

- `bench` is a non-shipped workspace package; `zerodeck-policy graph` explicitly allows `pkg/http`
  (`allow_ffi: false`) for `bench` with the full mirrored capability set, keeping the shipped
  gateway rule (`packages/runtime/gateway*` only) intact for production packages.
- One shared native client is used for every target and records its backend identity
  (`native-pkg-http`) in the results. RPC latency is measured in-process at the socket around the
  CALL frame send and matching REPLY/ERROR/DISCARD receive; there is no Blood↔Python IPC or
  adapter startup inside any measured window.
- `pipeline()` measures `window_ns` from the monotonic timestamp immediately before the first CALL
  frame send to the last terminal reply/timeout, using bounded in-flight dispatch on one persistent
  WebSocket. It handles out-of-order replies, per-request deadlines, DISCARD frames (ACKing stale
  or unrelated ids), duplicate/unexpected ids and stream-level protocol/closed failures. A missing
  or invalid window fails closed as a protocol error.
- A daemon that exits during the idle window is reported as `status=error` with
  `error_class="daemon_exit"` (partial raw data preserved); `stop_target` verifies the process
  group is gone even when the leader exits before its orphan grandchildren, forcing group cleanup
  when needed.

## Honest metrics policy

- Never report an unavailable metric as `0`. Missing CPU/PSS data is `null`/`N/A` with a recorded
  reason, and optional unavailable metrics are not execution failures (exit code stays `0`).
- CPU is measured only from a validated dedicated cgroup v2 (`cpu.stat` `usage_usec` delta over
  monotonic elapsed time, 100% = one core). The path must be an absolute existing directory under
  `/sys/fs/cgroup` (canonicalized; the root cgroup itself is rejected) containing
  `cgroup.controllers`, `cpu.stat` and `cgroup.procs`; non-cgroup directories such as `/tmp/...`
  are rejected even if they contain look-alike files. The harness PID/cgroup must stay outside
  the target cgroup. Before the measurement window the daemon PID is written to
  `<cgroup>/cgroup.procs`, and membership of the root PID and all sampled target-tree PIDs is
  verified before and after the window; any validation, attach or membership failure yields
  `cpu_percent = N/A` (`unsupported`) with an explicit reason, never `0.0`. A verified window may
  report `0.0` only when the cgroup counter truly did not move. Without a validated dedicated
  cgroup, CPU is `N/A`; never fall back to container-wide `cpu.stat` or `ps %cpu`.
  - Operator setup: delegate a cgroup v2 subtree under `/sys/fs/cgroup` (for example with
    `systemd-run --user --scope -p Delegate=yes -- bash`, then create a child cgroup and enable
    the `cpu` controller in its parent's `cgroup.subtree_control`). The invoking user needs write
    access to the target child's `cgroup.procs` and read access to its `cgroup.procs` and
    `cpu.stat`; the benchmark harness itself must remain in the parent/other cgroup. Point
    `ZERODECK_BENCH_CGROUP` at that child directory (e.g. `.../bench-target`) and run
    `just bench-smoke` or `zerodeck-bench run`.
- PSS is measured from `/proc/<pid>/smaps_rollup` only for a validated target tree (PID +
  starttime, completeness/scope recorded). Incomplete attribution yields `N/A` rather than a
  misleading main-PID-only value. The idle scenario installs `ZERODECK_BENCH_IDLE_PLUGINS`
  echo fixtures (default `1`) and waits for their workers before sampling, so idle PSS includes
  Python worker memory; set the variable to `0` for the daemon-only empty-plugin baseline. Raw
  PSS points and `pss_processes_max`/`idle_plugin_count` prove the covered tree.
- Presentation rule: p95 is annotated as `(n=<n>, small sample — ≈max)` when `n < 20`, and p99
  is annotated the same way when `n < 100`, so high quantiles are never headlined as reliable on
  small samples.
- Statuses are `ok`, `error`, `unsupported` and `not_comparable`. There is no composite score,
  no historical mixing, no fabricated comparison, and no performance gate in CI or releases.
- Statuses and errors are data: failed scenarios still produce `results.json`/`report.md` (partial
  results) and the process exits `1`.

## CI smoke

The existing `blood` job in `.github/workflows/ci.yml` runs `just bench-smoke` after
`just check-blood`. It reuses the pinned Blood image already built by the workflow's Blood image
action, downloads no third-party binaries (only the cached workspace packages), runs the smoke
profile (`smoke`, `zerodeck`, `all`) as a non-root user, and enforces no performance thresholds;
only CLI/preflight/scenario success and artifact creation are checked. After the run, the job
appends the latest `report.md` (when present) to the GitHub step summary and uploads
`bench/results/**` as the `bench-smoke-results` artifact (`if: always()`, `if-no-files-found:
ignore`, 14-day retention) so smoke outputs and sanitized failure logs remain inspectable without
introducing pass/fail latency gates. Run the same step locally with `just bench-smoke`.

## Local run as non-root

The `just bench` recipes always execute the benchmark as the invoking caller's UID/GID (and the
container build with the caller's UID/GID plus the caller-owned Blood cache mount), so plugin
workers run as a non-root user and artifacts stay owned by the caller. With `ZERODECK_NATIVE=1`
(or inside the dev container) `_bench` refuses to run as root and uses `bench/run.sh` directly;
run it as a regular desktop user. The daemon and plugin workers derive all writable state from a
per-run scratch directory, never from `~/.zerodeck` or a Decky install.

## Adding a target later

A new loader is not qualified by adding a name to the registry. Qualification requires an
operator-provided release artifact (with recorded version/commit/hash), an isolated launch
specification that does not touch a live Steam installation or personal home, the same public
transport contract (`GET /auth/token`, `GET /readyz`, `/ws?auth=...`, `utilities/ping`,
`loader/get_plugins`, `loader/call_plugin_method` with ACK matching), and an explicit
comparability review (profile, fixture, mode/scope, host context). The suite never downloads or
executes third-party binaries automatically and refuses unqualified targets at preflight.

## Files

| Path | Responsibility |
|---|---|
| `bench/package.blood` | Workspace manifest: `entry: "bench.main"`, mirrored `pkg/http` capability set plus `Stdio`/`Env`, `test_caps`, and `contracts` + `http` (`allow_ffi: false`) deps |
| `bench/main.blood` | `zerodeck-bench` entry point, preflight, summary output and exit-code dispatch |
| `bench/cli.blood` | Declarative `std.cli` spec and parser adapter, defaults, help/version/registry text |
| `bench/types.blood` | `Profile`, `Scenario`, `ProfileSpec`, `Config`, `BenchError`, `ResultStatus` |
| `bench/targets.blood` | Static target registry, qualification and preflight refusal |
| `bench/lifecycle.blood` | Isolated daemon lifecycle, scratch safety and deterministic echo fixtures |
| `bench/rpc.blood` | Native `pkg/http` loopback HTTP/WebSocket client, reply validation, persistent pipeline and readiness probe with phase breakdown |
| `bench/metrics.blood` | Nearest-rank statistics, procfs PSS parsing/attribution, cgroup CPU validation |
| `bench/scenarios.blood` | Scenario runners (idle fixture count, startup phase capture), metric builders and raw sample capture |
| `bench/runner.blood` | Run directory, scratch execution, log retention and report writing |
| `bench/report.blood` | Environment capture, JSON/Markdown renderers, comparison helpers, atomic writes |
| `bench/run.sh` | Thin bootstrap locating `.blood/bin/zerodeck-bench` or `$ZERODECK_BENCH_BIN` |
| `bench/fixtures/echo/` | Cross-loader echo plugin fixture template |
| `bench/*_tests.blood` | Native tests for CLI, defaults, registry, lifecycle, RPC, metrics, scenarios and reports |
| `bench/results/.gitignore` | Ignores generated runs while keeping the directory tracked |

## Testing and building

Run inside the pinned Blood 0.0.29 dev image (or a native 0.0.29 checkout):

```sh
blood pkg fetch
blood check
blood test --engine native bench tools/dto_gen
bash -n bench/run.sh
blood build --release bench.main -o .blood/bin/zerodeck-bench
```

Smoke-check the built binary:

```sh
bench/run.sh --help
bench/run.sh --version
bench/run.sh --list-targets
bench/run.sh run --targets decky    # refused in preflight, exit 2
bench/run.sh run --profile full     # usage error, exit 2
```

Policy checks from the repository root (Blood tools in `apps/policy` and `apps/release`):

```sh
just check-policy
# or, against binaries built with Blood 0.0.29:
blood build policy.main -o .blood/bin/zerodeck-policy
blood build release.main -o .blood/bin/zerodeck-release
./.blood/bin/zerodeck-policy graph
./.blood/bin/zerodeck-policy license
./.blood/bin/zerodeck-release versions check
```

`bench/package.blood` is admitted by `zerodeck-policy graph` with the non-shipped `pkg/http`
exception (`allow_ffi: false`), mirrored capability ceilings, and the `contracts` + `http`
dependencies only; `bench/**` sources are scanned for banned crypto/TLS, C shims and extern
symbols like the rest of the workspace. After a manual `VERSION` change,
`zerodeck-release versions sync` (or `just sync-release-locks`) rewrites `bench/package.blood`
alongside the other package manifests.

## Documentation location decision

The benchmark suite documentation is tracked here in `bench/README.md`, alongside v1 policy
notes in `docs/architecture/`. Do **not** place new plans under `docs/superpowers/plans/`: that
directory is git-ignored (`.gitignore` `docs/superpowers/`) and deliberately ignored by the
documentation link checker. Plans kept in the historical archive are not tracked deliverables.
