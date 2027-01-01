# `bench` — ZeroDeck benchmark suite (v1)

`bench` is a small, reproducible benchmark harness for comparing ZeroDeck with alternative
loaders through their public interfaces. It is a non-shipped root workspace package (`bench`,
entry `bench.main`): its binary is `zerodeck-bench`, built only for development and reporting, and
it is never copied into the runtime image or release archives.

The v1 suite executes the `startup`, `idle` and `rpc` scenarios against the qualified ZeroDeck
target, writes `environment.json`, `results.json` and `report.md` under a unique run directory,
and keeps every unavailable metric explicit as `null`/`N/A` with a reason. Raw runs still contain no
composite score and no FPS/energy inference; the additive `summarize` and `gate` subcommands derive a
deterministic schema v2 summary and compare it against committed baselines and budgets.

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
- Qualified targets: `zerodeck` always; `decky` is the pinned Decky Loader `v4.0.0` black-box
  comparator, qualified only with `--probe common` and a SHA-256-verified pinned binary from
  `fetch-rival` (external cache) or `ZERODECK_BENCH_DECKY_BIN`. `decky-rust` is still refused at
  preflight with exit `2` (`not qualified in v1: requires operator-provided release artifact and
  isolation; see bench/README.md`). Nothing is downloaded at build time or simulated.
- Outputs: run-local raw JSON and Markdown report under `bench/results/<run-id>/`, ignored by git.
- Honest Linux metrics: PSS via `/proc/<pid>/smaps_rollup` only for a validated target process
  tree; CPU via a validated dedicated cgroup v2 only, otherwise `N/A` with an explicit reason.
- `just bench` / `just bench-smoke` recipes that build the release binaries and run them as a
  non-root container user, plus `blood` CI smoke (`just bench-smoke`, no thresholds) and gate
  (`just bench-gate`) steps.
- Additive `summarize` (schema_version 2 `latest.json`) and `gate` (committed baseline + binary
  size budget, hard deterministic gates, CV-guarded advisory timing) subcommands.
- `--protocol v2` (1 discarded startup warmup + odd `N = 9` reps) and `--probe common`
  (cross-target `/auth/token` -> WS -> ping -> `get_plugins` readiness contract).

Explicitly deferred: `scale`, `soak`, the `full` profile, `decky-rust` and other third-party
targets, build-time downloads (rival fetch is an explicit CLI step), Cloud/CEF/Game Mode, QAM,
FPS/frame time/energy measurements, composite scores and hardware performance gates. The legacy `deploy/perf` shell/Python budget tooling has been
retired; `just perf` and `just perf-workload` now forward to this suite. `--scenario scale`,
`--scenario soak`, `--profile full`, and unknown targets/profiles/scenarios are usage errors
(exit `2`).

## CLI

```sh
zerodeck-bench run [--profile <smoke|quick>] [--targets <list>] \
    [--scenario <startup|idle|rpc|all>] [--output <dir>] \
    [--protocol <v1|v2>] [--probe <full|common>]
zerodeck-bench summarize --input <RAW> [--out <PATH>]
zerodeck-bench gate [--input <PATH>] [--fresh] [--run-dir <DIR>] \
    [--baseline <PATH>] [--budget <PATH>] [--bin-dir <DIR>] \
    [--strict-timing] [--output <DIR>] [--runner-class <CLASS>]
zerodeck-bench fetch-rival <decky|decky-loader>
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
  `decky` requires `--probe common` and a SHA-256-verified pinned binary (see the rivals section);
  unqualified/misconfigured targets are refused during preflight with exit `2` before any
  directory is created.
- `--scenario`: `startup`, `idle`, `rpc` or `all`; default `all` (`all` excludes deferred soak).
- `--output`: non-empty output directory; default `bench/results` (empty/whitespace is exit `2`).
- `--protocol`: `v1` (default; historical `smoke`/`quick` numbers unchanged) or `v2` (1 discarded
  startup warmup execution + odd `N = 9` measured startup reps; idle/RPC numbers follow the profile).
- `--probe`: `full` (default; ZeroDeck `/healthz` + `/auth/token` + `/readyz` + WS + ping +
  `get_plugins` + echo) or `common` (`/auth/token` -> WS open -> `utilities/ping` ->
  `loader/get_plugins` polling + echo; no `/healthz`/`/readyz`, so Decky Loader-style targets can
  satisfy the same contract).
- `--list-targets`: prints the static registry with display name, protocol family, qualification
  status and refusal reason.
- `fetch-rival <decky|decky-loader>`: downloads the pinned Decky Loader `v4.0.0` `PluginLoader`
  into the external rival cache, verifies byte size and SHA-256 fail-closed, sets mode `0755`
  (also on a matching cached copy) and prints the cache path. No download happens at build time.
- `summarize --input <RAW> [--out <PATH>]`: converts a raw run directory (or its `results.json`,
  with sibling `environment.json`) into schema_version 2 JSON; default `--out` is
  `bench/results/latest.json` (never committed). When the raw run contains `decky` results, the
  summary records the pinned rival in `rivals[]`, per-metric `decky` stats and `ratio`, keeping
  the existing flat ZeroDeck fields and `zerodeck` object backwards compatible.
- `gate [--input <PATH>] [--fresh] [--run-dir <DIR>] [--runner-class <CLASS>]`: compares a
  summary JSON (default `bench/results/latest.json`) or a raw run directory against
  `bench/baseline.json` and `bench/binary-size-budget.json`; `--fresh` first runs a fresh
  `quick`/`zerodeck`/`all` `protocol v2` `common`-probe run. Prints `runner_class: <CLASS>`, the
  Markdown table plus a one-line verdict to stdout. `--runner-class` selects a runner-class
  baseline from `bench/baseline.json` (otherwise `ZERODECK_BENCH_RUNNER_CLASS`, otherwise the
  baseline's `runner.class`). `--strict-timing` promotes `+15%` timing regressions to hard
  failures; without it they are advisory warnings unless the retry-confirmed backstop is hit.
- Exit codes: `0` valid execution (including `N/A` metrics) or gate pass/advisory; `1` scenario or
  infrastructure errors (partial results are still written when execution produced them) or gate
  hard failure; `2` CLI usage or preflight refusal.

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
  `daemon.main` to `.blood/bin/zerodeckd` in `zerodeck-blood-dev:0.0.30` through the shared
  `blood` wrapper: `--user "${DEV_UID}:${DEV_GID}"` (the invoking caller, from `id -u`/`id -g`),
  `HOME=/home/dev`, `BLOOD_CACHE_DIR=/home/dev/.cache/blood`, and the cache directory
  (`ZERODECK_BLOOD_CACHE` or `~/.cache/blood`) is created as the caller before being
  bind-mounted at `/home/dev/.cache/blood`. Build artifacts and the mounted cache are therefore
  owned by the invoking user, never root, and the cache-ownership guard accepts the cache in both
  local and CI runs. With `ZERODECK_NATIVE=1` it uses the local Blood 0.0.30 toolchain.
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

## Rival pins and the Decky Loader comparator

`bench/rivals.json` is the single machine-readable pin for third-party black-box comparators.
The initial entry is Decky Loader `v4.0.0` (`id: "decky-loader"`, target `decky`):

- repo/tag `SteamDeckHomebrew/decky-loader` `v4.0.0` (published `2026-12-16T23:48:52Z`),
  asset `PluginLoader`, 35,324,064 bytes, SHA-256
  `e8f10df8b2f7e213c70edf64567575bcffffe361518b03b5b023f1e9688560b5`, license `GPL-2.0`,
  `packaging: "pyinstaller-bundled-cpython"`.
- **Legal boundary:** Decky Loader is GPL-2.0 and is never copied into this repository, never
  committed as a binary, and never added to `package.lock`, archives or licenses. The pinned
  asset is downloaded at run time into an external cache directory and executed only as an
  external black-box process.
- **Cache location:** `$ZERODECK_BENCH_RIVALS_DIR`, or
  `${XDG_CACHE_HOME:-$HOME/.cache}/zerodeck-bench/rivals`. The cache must stay outside the
  repository checkout (inside-repo paths are refused). The deterministic filename is
  `decky-loader-v4.0.0-PluginLoader`.
- **Rival fetch and comparison recipes:** `just _bench-fetch-decky` runs `fetch-rival decky` in the
  pinned image with the external cache bind-mounted at the same absolute path; `just bench-vs-decky`
  runs the comparison with the same mount (`quick`, `--protocol v2`, `--probe common`,
  `--targets zerodeck,decky`) and summarizes into `bench/results/latest.json` (`summarize` reads
  `bench/rivals.json` and emits both players for publishing).

Decky qualification and launch rules:

- Preflight accepts `decky` only with `--probe common` (`/healthz` and `/readyz` do not exist on
  Decky Loader) and when `ZERODECK_BENCH_DECKY_BIN` (or the fetched cache path) is a regular
  executable whose byte size and SHA-256 match `bench/rivals.json`. Anything else is refused with
  exit `2`, never simulated or reported as fake numbers.
- Non-root launch env: `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`, `LOG_LEVEL=WARNING`,
  `SERVER_HOST=127.0.0.1`, ephemeral free `SERVER_PORT`, and scratch `HOME`,
  `UNPRIVILEGED_PATH=<scratch>`, `PRIVILEGED_PATH=<scratch>/homebrew`, `TMPDIR=<scratch>/tmp`,
  `XDG_CACHE_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` plus
  `UNPRIVILEGED_USER=<current user>`. The echo fixture is installed under
  `<scratch>/homebrew/plugins` for Decky. Stdout/stderr are captured to the run scratch log and
  retained as sanitized failure logs in `logs/`.
- Launch knobs are env-overridable with `ZERODECK_BENCH_DECKY_CHOWN_PLUGIN_PATH`,
  `ZERODECK_BENCH_DECKY_LIVE_RELOAD`, `ZERODECK_BENCH_DECKY_LOG_LEVEL`,
  `ZERODECK_BENCH_DECKY_SERVER_HOST` and `ZERODECK_BENCH_DECKY_UNPRIVILEGED_USER` (overrides
  replace the default entry).
- The pinned binary is a PyInstaller onefile bundle embedding CPython (self-extracting into
  `_MEIPASS`), while ZeroDeck plugins use system Python; the summary's `fairness_note` and
  `rivals[].packaging` record this caveat. Startup is measured with the common probe on both
  targets, and every launch is non-root.

## Environment knobs

| Variable | Purpose |
|---|---|
| `ZERODECK_BENCH_DAEMON` | Path to the daemon binary to measure (container path when using `just`; default `.blood/bin/zerodeckd`, then `zerodeckd` on `PATH`) |
| `ZERODECK_BENCH_ROOT` | Explicit repository root containing `bench/fixtures/echo`; otherwise resolved from cwd ancestors then executable ancestors |
| `ZERODECK_BENCH_IDLE_PLUGINS` | Echo fixture workers installed for the idle scenario (`0..=20`, default `1`; `0` measures the empty daemon-only tree) |
| `ZERODECK_BENCH_COMMIT` | Optional commit override recorded in `environment.json` `build.commit` (useful when `.git` is not mounted inside the container); otherwise env `GITHUB_SHA` or the repository `.git` HEAD is read |
| `ZERODECK_BENCH_RUNNER_CLASS` | Runner class recorded by `summarize` and selected by `gate` (an explicit `gate --runner-class` wins; in GitHub Actions when the variable is visible, `GITHUB_ACTIONS=true` selects `github-ubuntu-latest`); defaults to the baseline's `runner.class` (`local-docker`) |
| `ZERODECK_BENCH_CGROUP` | Absolute path to a delegated dedicated cgroup v2 directory under `/sys/fs/cgroup` for CPU measurement (validated and membership-verified; unset/invalid yields `cpu_percent = N/A` with the reason) |
| `ZERODECK_BENCH_BIN` | Binary override used by `bench/run.sh` (default `.blood/bin/zerodeck-bench`) |
| `ZERODECK_BENCH_RIVALS_DIR` | Explicit external cache directory for pinned rival binaries (default `${XDG_CACHE_HOME:-$HOME/.cache}/zerodeck-bench/rivals`) |
| `ZERODECK_BENCH_DECKY_BIN` | Path to the pinned Decky Loader `v4.0.0` binary (default: fetched cache path); must match `bench/rivals.json` SHA-256 and size |
| `ZERODECK_BENCH_DECKY_CHOWN_PLUGIN_PATH` | Override Decky launch env `CHOWN_PLUGIN_PATH` (default `0`) |
| `ZERODECK_BENCH_DECKY_LIVE_RELOAD` | Override Decky launch env `LIVE_RELOAD` (default `0`) |
| `ZERODECK_BENCH_DECKY_LOG_LEVEL` | Override Decky launch env `LOG_LEVEL` (default `WARNING`) |
| `ZERODECK_BENCH_DECKY_SERVER_HOST` | Override Decky launch env `SERVER_HOST` (default `127.0.0.1`) |
| `ZERODECK_BENCH_DECKY_UNPRIVILEGED_USER` | Override Decky launch env `UNPRIVILEGED_USER` (default current user from `/etc/passwd`) |
| `ZERODECK_BLOOD_CACHE` | Host Blood package cache mounted at `/home/dev/.cache/blood` by the bench recipes (default `~/.cache/blood`, created as the caller) |
| `ZERODECK_PYTHON_HOST` | Explicit Python host package directory forwarded to the launched daemon/plugin workers (overrides repo discovery) |

## V1 profile numbers

These values are compiled into `ProfileSpec` in `bench/types.blood`.

| Parameter | `smoke` | `quick` |
|---|---:|---:|
| Startup warmup executions (protocol v2 only) | 1 | 1 |
| Startup repetitions per target/config (`v1` profiles) | 2 | 5 |
| Startup measured repetitions (protocol v2) | 9 | 9 |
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

### Measurement protocols (compat v1 and hardened v2)

- **Protocol v1 (`--protocol v1`, default):** preserves the historical `smoke`/`quick` profile
  numbers in the table above exactly (no startup warmup, `quick` 5 startup reps, `smoke` 2) and the
  historical `full` readiness probe. Existing commands and artifacts keep their original meaning.
- **Protocol v2 (`--protocol v2`):** discards one startup warmup execution (to populate the OS page
  cache), then measures an odd `N = 9` startup repetitions; the reported startup median/p50 uses
  nearest-rank quantiles and the summary also keeps `min`, `max`, `cv` and `n`. Idle and RPC
  parameters remain those of the selected `smoke`/`quick` profile. Use `--probe common` to apply the
  cross-target readiness contract. The schema v2 summary records `protocol_version: 2` and `probe`.
- **Common readiness probe (`--probe common`):** `exec -> GET /auth/token (200) -> WebSocket open
  with token -> utilities/ping ("pong") -> loader/get_plugins (poll until expected set present) ->
  echo verification when fixtures are expected`. It never calls `/healthz` or `/readyz`; Decky
  Loader has no such routes. The existing `full` probe keeps ZeroDeck's richer
  `startup_phases` diagnostics (`/healthz`, `/readyz`, daemon phase breakdown).
- **Statistics:** nearest-rank median/min/max, population standard deviation / mean as `cv`
  (coefficient of variation), and `n`. Summaries mark any metric with `cv > 0.20` as
  `"stability": "noisy"`; the gate skips the tight `+15%` timing comparison for noisy metrics
  instead of falsely failing on shared-runner variance, while the `+40%` latency / `-35%`
  throughput catastrophe backstop still applies. Noisy hard-gate PSS never skips: `pss_kib_p50`
  fails closed and `pss_kib_max` is always evaluated.

## Gate thresholds and rationale (R3 §3)

`zerodeck-bench gate` enforces deterministic hard gates and CV-guarded timing gates. Constants live
in `bench/bench_gate.blood`; the exact policy:

| Metric class | Metric | Gate threshold | Absolute floor | Shared-runner behavior |
|---|---|---:|---:|---|
| Deterministic | Shipped binary sizes (7 binaries, including `zerodeckd`, plus total) | +5% or +64 KiB headroom (whichever larger) in `bench/binary-size-budget.json` | 64 KiB | HARD GATE |
| Deterministic | Error counts (`errors_total`, `pipeline_errors`) | `> 0` | 0 | HARD GATE |
| Memory | Idle PSS (`pss_kib_p50`, `pss_kib_max`) | +15% | 1 MiB (1,024 KiB) | HARD GATE; compared against the selected runner-class baseline; never skipped on noisy CV |
| Timing (startup) | `startup_ms_p50` | +15% (CV ≤ 20% guard) | 600 ms delta floor | ADVISORY; hard only with `--strict-timing` or > +40% backstop after retry (floors always apply) |
| Timing (RPC) | `ping_ms_p50`, `echo_ms_p50`, `pipeline_echo_ms_p50` | +15% (CV ≤ 20% guard) | 0.5 ms delta floor | ADVISORY; hard only with `--strict-timing` or > +40% backstop after retry (floors always apply) |
| Throughput | `throughput_rps` | -15% (CV ≤ 20% guard) | 100 req/s | ADVISORY; hard only with `--strict-timing` or < -35% backstop after retry (floors always apply) |
| Required metrics | All gated metrics above + `binary_bytes` | present on baseline and current; `binary_bytes` matches measured `zerodeckd` | N/A | HARD GATE (missing or mismatched = fail) |

**Rationale (verbatim from R3 §3):**

- **+5% / 64 KiB for binary size** (Audit B §7 suggested `+5–10%`): binary size under pinned Blood
  `--release --opt z` is byte-deterministic, so a > 5% jump without an intentional
  `bench/binary-size-budget.json` bump is always a real regression (e.g. accidentally linking an
  extra dependency or losing `--opt z`).
- **+15% / 1 MiB for idle PSS:** PSS on Linux is deterministic within ~1–3% for the same binary and
  `idle_plugin_count` (`docs/architecture/performance-budget.md:94-95` shows `5,608 / 5,608` KiB with
  zero spread!). +15% catches genuine leaks or bundled bloat with practically zero false positives
  even on `ubuntu-latest`.
- **+15% / absolute floors for timing (600 ms startup, 0.5 ms RPC, 100 req/s throughput):**
  `docs/architecture/performance-budget.md:81-83` observed **125–200 ms** startup spread (~±23%)
  and a > 750 ms outlier on a shared 2-vCPU VPS. The startup floor is deliberately large
  (`GATE_STARTUP_FLOOR_MS = 600 ms`) so startup deltas below 600 ms are ignored as shared-runner
  noise, while larger startup changes still enter the `+15%` comparison and the `+40%` backstop;
  RPC floors are `GATE_RPC_FLOOR_MS = 0.5 ms` and the throughput floor is
  `GATE_THROUGHPUT_FLOOR_RPS = 100 req/s`. Making a tight `+15%` timing gate **hard** on
  `ubuntu-latest` **will** cause flaky PR blocks and train contributors to re-run CI blindly. Keep
  tight `+15%` timing **advisory** on `ubuntu-latest` (with a generous catastrophe backstop at
  `+40%` after retry), and enable **hard `+15%` timing gates** only when a pinned self-hosted runner
  is attached (label e.g. `zerodeck-bench`, dedicated bare-metal/pinned VM, isolated CPU cores, no
  concurrent jobs, `perf_event_paranoid <= 1` for hardware counters).

**Idle PSS definition and environment-sensitive runner classes:**

- `pss_kib_p50` and `pss_kib_max` keep their original definition: the raw `Pss:` value summed
  from `/proc/<pid>/smaps_rollup` across the validated target process tree (daemon plus idle
  echo workers), in KiB. Raw `pss_samples` add `pss_anon_kib`, `pss_file_kib` and `anon_huge_kib`
  (from `Pss_Anon`, `Pss_File` and `AnonHugePages`) as diagnostics only; they never alter the
  gated value.
- **No `AnonHugePages` subtraction / no THP disable.** On a kernel with transparent huge pages
  `enabled=always` (for example GitHub-hosted `ubuntu-latest`), anonymous RSS can be charged in
  full 2 MiB chunks: the CI run at `0e9a67d` measured `pss_kib_p50 = pss_kib_max = 29634 KiB`
  with every idle sample identical, versus ~25 MiB in the local dev container
  (`transparent_hugepage/enabled = madvise`, `AnonHugePages = 0`). Subtracting `AnonHugePages`
  is not a safe normalisation: it also erases real touched anonymous memory (in a 16 MiB THP
  probe it removed all 16 MiB of real anon pages), and `Pss_Anon`/`RssAnon` include the same
  2 MiB padding, while per-child THP disable is not portable without privileged changes. A
  normalised number could therefore hide a real anon leak, so the gate keeps raw PSS.
- **Runner-class baselines:** `bench/baseline.json` carries `runner.class` (the default,
  `local-docker`) and `runner_classes` entries with memory-only overrides (`pss_kib_p50` and
  `pss_kib_max`, both required; no timing or binary override is accepted). Selection order is
  `gate --runner-class <CLASS>`, then `ZERODECK_BENCH_RUNNER_CLASS` (GitHub Actions selects
  `github-ubuntu-latest` when `GITHUB_ACTIONS=true` is visible), then the baseline
  `runner.class`. Unknown or missing classes fail closed with a clear error.
- **Calibration margin:** a runner-class memory baseline may be at most **+25%** worse than the
  default baseline for each overridden metric (`GATE_RUNNER_CLASS_CALIBRATION_MARGIN_PERCENT` in
  `bench/bench_gate.blood`); larger values are rejected on load. The committed
  `github-ubuntu-latest` entry (`29634 KiB`) is +16.7% over the local `25380 KiB` median and was
  calibrated from the measured CI run above, not from a guessed passing number.
- **CI contract:** the `just` `_bench-gate` wrapper forwards `ZERODECK_BENCH_RUNNER_CLASS` into
  the pinned container, and the `blood` job in `.github/workflows/ci.yml` sets it to
  `github-ubuntu-latest` before running `just bench-gate` (the explicit CLI alternative is
  `gate --runner-class github-ubuntu-latest`). Fail-closed warning: a future workflow or recipe
  edit that drops that forwarding or job-scoped value makes the gate fall back to `local-docker`,
  where a runner whose measured PSS differs beyond the hard threshold fails the gate; keep the
  variable forwarded and the CI job setting intact.

**Gate semantics implemented here:**

- Hard failures (exit `1`): binary size over budget (per binary or total), idle PSS regression over
  +15% with more than 1 MiB absolute increase, noisy `pss_kib_p50` (`FAIL (noisy CV > 20% on a hard
  gate — re-run or raise n)`), any `errors_total`/`pipeline_errors > 0`, a required metric missing
  from baseline or current summary, or a `binary_bytes` value that does not match the measured
  `zerodeckd` file size.
- `bench/binary-size-budget.json` is validated on load: `policy.headroom_percent` and
  `policy.headroom_floor_bytes` must equal the hard-coded 5% / 65536 B policy, every per-binary and
  total `limit_bytes` must equal `baseline_bytes + max(ceil(baseline_bytes * 5 / 100), 65536)`, and
  `total.baseline_bytes` must equal the sum of per-binary `baseline_bytes`; inflated, stale, or
  mismatched values are rejected with a hard error instead of being trusted verbatim.
- Idle PSS hard-gate metrics never skip on noise: noisy `pss_kib_p50` fails closed with the message
  above, and `pss_kib_max` (`n=1`, `cv=0` by construction) is always evaluated against the
  `+15% / 1 MiB` threshold.
- Timing comparisons are skipped (`SKIPPED (noisy CV > 20%)`) when either side has
  `stability: "noisy"` or `cv > 0.20`, but only for the tight `+15%`/`-15%` comparison; the
  catastrophe backstop is evaluated before the noisy skip.
- Timing regressions beyond `+15%` (or `-15%` for throughput) and above their absolute floor are
  advisory warnings (exit `0`) unless `--strict-timing` is passed. `--strict-timing` also requires
  the absolute floor, so small absolute changes below the floor never become hard failures.
- Catastrophe backstop: latency >= `+40%` or throughput <= `-35%`, above the metric's absolute
  floor, becomes a hard failure in advisory mode too. `gate --fresh` retries the fresh quick run
  once; only a retry-confirmed backstop fails. With `--input`/`--run-dir` a single summary is
  already final, so the backstop is applied directly.
- Markdown output is a compact `metric | baseline | now | Δ% | verdict |` table followed by one
  final verdict line (`gate: PASS|FAIL (hard_failures=… advisories=… skipped=…)`), suitable for
  `GITHUB_STEP_SUMMARY`.
- `summarize` output is deterministic schema_version 2 JSON (`protocol_version`, `probe`, `commit`,
  `date`, `measurement_tier`, `runner` including class/OS/kernel/arch/CPUs/memory, `toolchain`,
  `rivals` (empty until a qualified rival adapter reports), `metrics[]` with unit/median/min/max/cv/n
  and nested `zerodeck` stats, and `not_measured_in_ci`). Milliseconds and rates are rounded to
  `0.01`, bytes/KiB/counts to integers, CV to 4 decimals.

## Not measured in CI

These metrics are deliberately absent from CI and from `latest.json` metrics; they are listed in
`not_measured_in_ci` instead of being fabricated:

- Steam CEF injection & QAM latency (requires Steam Deck hardware)
- Game Mode FPS / frame time / battery / thermals
- Idle CPU % (when dedicated cgroup v2 is unavailable on shared runners)

Idle CPU is only reported from a validated dedicated cgroup v2 (`ZERODECK_BENCH_CGROUP`), otherwise
`N/A` with a reason; Steam Deck hardware QA remains manual in `docs/architecture/qam-qa.md`.

## Committed baselines and deliberate updates

Committed on `main` are two small reviewable files:

- `bench/binary-size-budget.json`: per-binary and total ceilings for the seven shipped `--release
  --opt z` binaries, with `measured_with` (toolchain/build flags/commit/image/OS), `policy`, baseline
  bytes and `limit_bytes = baseline_bytes + max(ceil(baseline_bytes * 5 / 100), 65536)`.
- `bench/baseline.json`: schema_version 2 summary seeded from a real `quick` protocol v2
  `common`-probe run of `zerodeck` on the pinned 0.0.30 image (`n = 9` startup, 16 idle PSS
  samples, CV, date, commit `c629152`, runner class `local-docker`, default
  `idle_plugin_count = 1`). Default PSS baseline is `pss_kib_p50 = 25380 KiB`, `pss_kib_max =
  25620 KiB`; `runner_classes.github-ubuntu-latest` records the measured `29634 KiB` CI value.
  Any metric with CV > 20% keeps its honest median but is marked `"stability": "noisy"` so the
  gate skips its tight `+15%` comparison (the catastrophe backstop still applies).

`bench/latest.json` is the committed measured comparison snapshot rendered by the static website (not a gate input): a real `quick` protocol v2 `common`-probe run of `zerodeck,decky` against the pinned Decky Loader `v4.0.0` comparator, `runner.class = local-docker`, with `commit`/`date` recording when it was measured. The website build resolves its benchmark input as `ZERODECK_BENCH_RESULTS` → `bench/latest.json` → `bench/baseline.json`; `gate` and the committed baselines/budgets keep using `bench/baseline.json` unchanged, and a build without `latest.json` (or with a `rivals: []` snapshot) still renders an honest ZeroDeck-only page without fabricating rival ratios.

Deliberate update procedure (never auto-commit generated `latest.json` to `main`):

1. Build release binaries and `zerodeck-bench` with the pinned toolchain (`blood build --release
   --opt z ...` in `zerodeck-blood-dev:<version>`), including all seven shipped entries.
2. Run the baseline measurement with matching conditions (`ZERODECK_BENCH_IDLE_PLUGINS=1`,
   non-root container user, same host/runner class):
   `./bench/run.sh run --profile quick --targets zerodeck --scenario all --protocol v2 --probe
   common --output bench/results`
3. Summarize the run into a candidate file (`ZERODECK_BENCH_RUNNER_CLASS=local-docker
   ./bench/run.sh summarize --input bench/results/<run-id> --out /var/tmp/baseline.json` —
   output path outside the repo while reviewing), verify `commit`, `date`, `runner.class`,
   protocol/probe, `n` and CV/stability, keep the `runner_classes` entries in sync with the
   measured default, then deliberately replace `bench/baseline.json` in a reviewed PR with the
   reason.
4. To update a binary ceiling, record the new measured `baseline_bytes` and recomputed
   `limit_bytes` in `bench/binary-size-budget.json`, update `measured_with`, and explain the
   intentional change in the PR. A budget bump is a reviewed decision, not a CI artifact.

For gating in CI, build all seven release binaries into `.blood/bin`, then run:

```sh
./bench/run.sh run --profile quick --targets zerodeck --scenario all \
    --protocol v2 --probe common --output bench/results
./bench/run.sh summarize --input bench/results/<run-id> --out bench/results/latest.json
./bench/run.sh gate --input bench/results/latest.json \
    --baseline bench/baseline.json --budget bench/binary-size-budget.json \
    --bin-dir .blood/bin --strict-timing
```

(or `./bench/run.sh gate --fresh --strict-timing` for the fresh-run path).

## Publishing results to the `benchmarks` orphan branch

Benchmark results are gated on pull requests and published after merge without adding generated
commits to `main`:

- **PR gate:** the `blood` CI job runs `just bench-gate` after `just bench-smoke`. It builds the
  seven shipped release binaries, runs a fresh `quick` `protocol v2` `common`-probe `zerodeck`
  run, and enforces `bench/binary-size-budget.json` (hard) plus `bench/baseline.json` (hard PSS
  and error gates, CV-guarded advisory timing). PR runs never write to any branch.
- **Post-merge publish:** `.github/workflows/bench-publish.yml` runs on pushes to `main` and on
  `workflow_dispatch` from `main`. It checks out the pushed commit, runs
  `just _bench-fetch-decky` to download the SHA-256-verified pinned Decky Loader binary into the
  external rival cache (`ZERODECK_BENCH_RIVALS_DIR` or the XDG cache, never the repository), then
  runs `just bench-vs-decky` (`quick`, `--protocol v2`, `--probe common`,
  `--targets zerodeck,decky --scenario all`), which writes `bench/results/<run-id>/` and
  summarizes the run into `bench/results/latest.json`. The workflow then checks out (or
  initializes `--orphan`) the `benchmarks` branch, runs
  `just _bench-publish bench/results/latest.json benchmarks`, commits, and pushes only to
  `benchmarks` with the default token. Runs are serialized on
  `concurrency: group: benchmarks-branch`. If the pinned Decky download fails, the job fails
  loudly instead of publishing zerodeck-only data as a comparison.
- **Published artifacts on `benchmarks`:**
  - `latest.json`: the newest schema_version 2 summary (ZeroDeck and pinned Decky metrics,
    `rivals[]`, runner/toolchain metadata and `not_measured_in_ci`).
  - `results/<sha>.json`: the summary for the pushed `main` commit `<sha>` (refreshed on a rerun).
  - `history.jsonl`: one compact schema_version 2 summary per line, oldest first, newest last,
    capped at the 100 newest entries; re-publishing the same commit replaces its entry in place.
- **Baseline updates** remain deliberate and reviewed on `main`, using the procedure in
  "Committed baselines and deliberate updates" above: build with the pinned toolchain, run a
  `quick` protocol v2 `common`-probe `zerodeck` measurement, summarize to a candidate file outside
  the repository, review commit/runner/`n`/CV/stability, then replace `bench/baseline.json` (or
  bump `bench/binary-size-budget.json` with a stated reason) in a PR. The publish workflow never
  rewrites `main`.

A local run produces the raw `bench/results/<run-id>/` artifacts (`environment.json`,
`results.json`, `report.md`, `logs/`) and `bench/results/latest.json`. To exercise the publish
step without touching a branch, pass a throwaway output directory:

```sh
just _bench-fetch-decky
just bench-vs-decky
just _bench-publish bench/results/latest.json /var/tmp/bench-publish-check
```

That writes `latest.json`, `results/<sha>.json` and `history.jsonl` into the target directory; the
workflow performs the git commit and push to `benchmarks`.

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
  points in KiB with `pss_anon_kib`/`pss_file_kib`/`anon_huge_kib` diagnostics, process count/
  completeness/missing PIDs, CPU windows, ping/echo/pipeline ns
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
- Statuses are `ok`, `error`, `unsupported` and `not_comparable`. Raw runs have no composite score,
  no historical mixing and no fabricated comparison; thresholds live only in the explicit `gate`
  subcommand described above.
- Statuses and errors are data: failed scenarios still produce `results.json`/`report.md` (partial
  results) and the process exits `1`.

## CI smoke

The `blood` job in `.github/workflows/ci.yml` runs `just bench-smoke` and then `just bench-gate`
(with `ZERODECK_BENCH_RUNNER_CLASS=github-ubuntu-latest`) after `just check-blood` and
`just docs-links`. Both reuse the pinned Blood image already built by the workflow's Blood image
action and download no third-party binaries (only the cached workspace packages), running as a
non-root user. `just bench-smoke` runs the smoke profile (`smoke`, `zerodeck`, `all`) with no
performance thresholds and only checks CLI/preflight/scenario success and artifact creation; after
the run, the job appends the latest `report.md` (when present) to the GitHub step summary and
uploads `bench/results/**` as the `bench-smoke-results` artifact (`if: always()`,
`if-no-files-found: ignore`, 14-day retention) so smoke outputs and sanitized failure logs remain
inspectable. `just bench-gate` enforces the committed binary-size budget and baseline hard gates
(PSS/errors/required metrics) with timing advisory, as described above. Run the same steps locally
with `just bench-smoke` and `just bench-gate`.

## Local run as non-root

The `just bench` recipes always execute the benchmark as the invoking caller's UID/GID (and the
container build with the caller's UID/GID plus the caller-owned Blood cache mount), so plugin
workers run as a non-root user and artifacts stay owned by the caller. With `ZERODECK_NATIVE=1`
(or inside the dev container) `_bench` refuses to run as root and uses `bench/run.sh` directly;
run it as a regular desktop user. The daemon and plugin workers derive all writable state from a
per-run scratch directory, never from `~/.zerodeck` or a Decky install.

## Adding a target later

A new loader is not qualified by adding a name to the registry. Qualification requires a pinned
`bench/rivals.json` entry (version, asset URL, SHA-256, byte size, license, packaging caveat),
an operator-triggered `fetch-rival` step into the external cache, an isolated launch
specification that does not touch a live Steam installation or personal home, the same public
transport contract (`GET /auth/token`, `/ws?auth=...`, `utilities/ping`, `loader/get_plugins`,
`loader/call_plugin_method` with ACK matching), and an explicit comparability review (profile,
fixture, mode/scope, host context). Builds never download third-party binaries; unsupported
targets are refused at preflight.

## Files

| Path | Responsibility |
|---|---|
| `bench/package.blood` | Workspace manifest: `entry: "bench.main"`, mirrored `pkg/http` capability set plus `Stdio`/`Env`, `test_caps`, and `contracts` + `http` (`allow_ffi: false`) deps |
| `bench/main.blood` | `zerodeck-bench` entry point, preflight, summary output and exit-code dispatch |
| `bench/cli.blood` | Declarative `std.cli` spec and parser adapter, defaults, help/version/registry text |
| `bench/types.blood` | `Profile`, `Scenario`, `ProfileSpec`, `Config`, `ProtocolVersion`, `ProbeKind`, `BenchError`, `ResultStatus` |
| `bench/targets.blood` | Static target registry, qualification and preflight refusal |
| `bench/rivals.json` | Machine-readable pinned rival metadata (Decky Loader v4.0.0 URL/SHA-256/size/license/packaging/launch env) |
| `bench/decky_adapter.blood` | Rival pin parsing/validation, external cache fetch/verification, Decky qualification and launch-env construction |
| `bench/lifecycle.blood` | Isolated daemon and Decky comparator launch lifecycle, scratch safety and deterministic echo fixtures |
| `bench/rpc.blood` | Native `pkg/http` loopback HTTP/WebSocket client, reply validation, persistent pipeline and readiness probe with phase breakdown |
| `bench/metrics.blood` | Nearest-rank statistics, procfs PSS parsing/attribution, cgroup CPU validation |
| `bench/scenarios.blood` | Scenario runners (idle fixture count, startup phase capture), metric builders and raw sample capture |
| `bench/runner.blood` | Run directory, scratch execution, log retention and report writing |
| `bench/report.blood` | Environment capture, JSON/Markdown renderers, comparison helpers, atomic writes |
| `bench/bench_gate.blood` | Schema v2 `summarize` builder/renderer (including `rivals[]` and per-metric `decky` stats) and `gate` evaluation/CLI (size, PSS, errors, CV-guarded timing) |
| `bench/binary-size-budget.json` | Committed per-binary and total `--release --opt z` ceilings with `measured_with` |
| `bench/baseline.json` | Committed schema v2 baseline summary (`quick` v2 common probe, `local-docker`) plus memory-only `runner_classes` baselines (`local-docker`, `github-ubuntu-latest`) |
| `bench/latest.json` | Committed measured comparison snapshot (`quick` v2 common probe, `zerodeck,decky`, pinned Decky Loader v4.0.0, `local-docker`) rendered by the static website; not used by `gate` |
| `bench/run.sh` | Thin bootstrap locating `.blood/bin/zerodeck-bench` or `$ZERODECK_BENCH_BIN` |
| `bench/fixtures/echo/` | Cross-loader echo plugin fixture template |
| `bench/*_tests.blood` | Native tests for CLI, defaults, registry, lifecycle, RPC, metrics, scenarios and reports |
| `bench/results/.gitignore` | Ignores generated runs while keeping the directory tracked |

## Testing and building

Run inside the pinned Blood 0.0.30 dev image (or a native 0.0.30 checkout):

```sh
blood pkg fetch
blood check
blood test --engine native bench tools/dto_gen
bash -n bench/run.sh
blood build --release --opt z bench.main -o .blood/bin/zerodeck-bench
```

Summarize and gate smoke (after a raw run and with release binaries in `.blood/bin`):

```sh
./bench/run.sh summarize --input bench/results/<run-id> --out bench/results/latest.json
./bench/run.sh gate --input bench/results/latest.json \
    --baseline bench/baseline.json --budget bench/binary-size-budget.json --bin-dir .blood/bin
```

Smoke-check the built binary:

```sh
bench/run.sh --help
bench/run.sh --version
bench/run.sh --list-targets
bench/run.sh run --targets decky    # refused in preflight (needs --probe common + pinned binary)
bench/run.sh fetch-rival decky      # fetch/verify pinned rival into external cache
bench/run.sh run --profile full     # usage error, exit 2
```

Policy checks from the repository root (Blood tools in `apps/policy` and `apps/release`):

```sh
just check-policy
# or, against binaries built with Blood 0.0.30:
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
