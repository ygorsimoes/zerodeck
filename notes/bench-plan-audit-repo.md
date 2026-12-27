# Bench plan audit — repository and Blood 0.0.24 toolchain feasibility

Audit date: 2026-12-27. Repository: `zerodeck` at `8d5ca8e` (`main`). Plan audited:
`/root/orca/state/specs/zerodeck-bench-plan.md` (read in full). This is a read-only audit: no
production code, tests, workspace, policy or documentation was changed. Scratch experiments lived
outside the repository (host `/tmp/opencode/blood-scratch`, mounted into the pinned image); only this
note is committed.

## Verdict box

- **Implementable as written: no — implementable in a trimmed form after the corrections below.**
- **Doc destination is wrong:** `docs/superpowers/plans/2026-12-27-zerodeck-bench.md` is
  git-ignored (`.gitignore:24-25`) and explicitly ignored by the docs-link checker
  (`apps/release/docs_links.blood:594-603`); that archive was removed in commit `425f46e`.
- **Workspace/policy integration is larger than T1 describes:** a root `bench` member requires
  updating `workspace.blood`, `tools/check-graph.sh` (manifest + source scanners, matrix, caps),
  `tools/gen-version.sh`, `apps/release/sync.blood` (both loops), and `Dockerfile` `blood-builder`
  (`COPY bench/ bench/`) or every Docker Blood invocation fails with
  `error: bench: is not a directory inside the checkout` (verified in scratch).
- **Blood 0.0.24 process supervision is ready:** `std.sys.spawn_io` / `std.sys.IoChild`
  (`own_group`, `wait_within`, `abort`, `detach`, `std.sys.timeout`) make a pure-Blood lifecycle
  runner feasible; `bench/process.py` is not needed for spawn/kill/timeout. Graceful group
  SIGTERM still needs `Process.kill` on the leader or a shell `kill` helper (as ZeroDeck does).
- **A pure-Blood WS RPC client is possible under policy, but does not exist as a reusable
  API:** `pkg/http` is globally forbidden outside `packages/runtime/gateway*` and its handshake
  uses `std.crypto.sha1`; first-party alternatives exist only as CDP-specific `cef_cdp` SHA-1 and
  pure `ws_session` framing. Cost is either coupling `bench` to production runtime packages
  (policy matrix edges) or implementing/duplicating a small client; a stdlib-only Python adapter
  (not `websockets`, which is absent from both images) is the lower-risk fallback.
- **Environment metrics premise is not met in the pinned dev/CI containers:** cgroup v2 is
  mounted read-only, `mkdir /sys/fs/cgroup/...` fails (`Read-only file system`), capabilities are
  dropped, and container `cpu.stat`/`memory.current` include the harness. `cpu.stat` and
  `smaps_rollup` PSS are readable, but a dedicated sub-cgroup is not available without an
  explicit host/delegation change. CPU must be `N/A` by default in CI and cannot be a
  merge/qualification requirement; PSS via `smaps_rollup` may still be available only with
  validated target-tree attribution and explicit scope/completeness.
- **Test discovery is not a blocker:** `blood test --engine native bench` discovers
  `bench/tests/*_tests.blood` (and nested/other `.blood` files with `test` blocks) and
  `blood build --release bench.main -o .blood/bin/zerodeck-bench` works. The plan's fallback to
  move tests to the package root is unnecessary (`--list` must not be combined with `--engine`).
- **ZeroDeck's public surface matches the plan's route list, with useful corrections:**
  `--port 0` is accepted and the daemon logs the bound port (`apps/daemon/main.blood:910-922`),
  which removes the fixed-port race for ZeroDeck; ACK is `type: 3` (`contracts/wire.blood:30-36`),
  `session=` is optional but recommended, the server sends WS pings every 30 s (so soak needs
  pong handling), there is no embedded Python (system `/usr/bin/python3` only), and graceful
  shutdown can drain up to 12 s (`apps/daemon/config.blood:7`), longer than the plan's 10 s stop.
- **Current perf tooling claims are directionally right but imprecise:** `measure.sh` uses wall
  clock + `python3`/`curl` per startup poll, not per RPC; `workload.py` uses Python `urllib` HTTP
  `POST /methods/call_plugin_method` per call (not WS, not curl), measures RSS of the daemon main
  PID once after load (not a peak), and `ps %cpu` is lifetime average, not the 5 s interval. The
  150 ms / 16 MiB / 1% numbers, the 2.9 MiB daemon binary, and the historical macOS baseline are
  quoted correctly from `docs/architecture/performance-budget.md`.
- **Recommended path:** time-boxed T1 spike first, then a trimmed v1 (startup/idle/RPC only,
  ZeroDeck qualified end-to-end, target registry that refuses unqualified loaders, no soak/scale,
  keep legacy `just perf`/`perf-workload`, no third-party downloads or dependencies, CPU/PSS
  honest `N/A` outside a delegated cgroup). Estimate: full plan ~14–20 worker-sessions; trimmed
  v1 ~6–9.

---

## 1. Plan claims about current perf tooling and budgets

| Plan claim | Repo reality | Evidence |
|---|---|---|
| Startup timing uses a wall clock | True: `now_ms` runs `python3 -c '... time.time() ...'` on every poll; `sleep 0.01` adds 10 ms plus Python/curl overhead; not monotonic; p95 index uses `round(0.95 * (n-1))`, not nearest-rank | `deploy/perf/measure.sh:36-48`, `70-89` |
| Invokes Python/curl per request | Imprecise: `measure.sh` invokes `python3` + `curl` per startup health poll, not per RPC; `workload.py` is itself Python and uses `urllib.request.urlopen` per HTTP RPC (no curl, fresh request/connection each call) | `deploy/perf/measure.sh:36-48`, `deploy/perf/workload.py:33-41`, `122-129` |
| Measures readiness only via `/healthz` | True for `measure.sh`: waits on unauthenticated `/healthz` only; no `/readyz`, auth token, WS session, inventory, plugin echo, or build identity. `workload.py` waits `/healthz`, then reads `/auth/token` and polls legacy HTTP `POST /methods/call_plugin_method` until success | `deploy/perf/measure.sh:40-50`, `73`; `deploy/perf/workload.py:44-53`, `100-120`; `docs/architecture/wire-protocol.md:19` |
| Collects RSS of the main PID only | True: `measure.sh` uses `ps -o rss= -p "$pid"`; `workload.py` reads `/proc/<pid>/status` `VmRSS` (fallback `ps`) for `process.pid` only, never plugin workers; `peak_rss` is sampled after all calls, not a true peak during load | `deploy/perf/measure.sh:91-98`; `deploy/perf/workload.py:56-69`, `122-130`, `144` |
| `ps %cpu` is not a precise interval measurement | True and stronger: `ps -o %cpu=` is process-lifetime CPU average, `cpu_before` is captured but unused, and the printed/budgeted `cpu_after` is not a delta over the 5 s sleep | `deploy/perf/measure.sh:94-98`, `112`, `126-128`; `docs/architecture/performance-budget.md:44` |
| Workload is HTTP-only | True: uses legacy `POST /methods/call_plugin_method`, one Python worker (`CI Echo`), no WebSocket; docstring calls it a controlled workload, not a Deck benchmark, never a CI gate | `deploy/perf/workload.py:1-6`, `92-128`; `docs/architecture/wire-protocol.md:50-56` |
| Budgets are 150 ms p95 startup to `/healthz`, 16 MiB idle RSS, 1% of one core idle | Values match docs and script defaults (`150`, `16384 KiB = 16 MiB`, `1.0%`); docs explicitly say these are engineering budgets, not Steam Deck measurements, not gates, and CEF-disabled/empty plugin dir isolation | `docs/architecture/performance-budget.md:3-5`, `40-44`, `104-106`; `deploy/perf/measure.sh:11-13`, `52-60` |
| Budgets are internal objectives, not current Deck measurements; 2.9 MiB is the Linux daemon binary, not install | True: docs list `zerodeckd` 2.9 MiB for Blood 0.0.24 Linux x86_64 and state startup/idle for that build have not been re-measured yet; pre-Blood macOS arm64 9.5 MiB binary / 9.4 MiB RSS is labeled historical | `docs/architecture/performance-budget.md:7-36`; `README.md:68` |
| `just perf` and `just perf-workload` exist | True: public recipes forward to `_perf` / `_perf-workload`, which build release `daemon.main` and run `deploy/perf/measure.sh` / `workload.py`. Default runs inside Docker (`{{ blood }}`); `ZERODECK_NATIVE=1` is needed for host numbers | `justfile:400-410`, `516-525`; `docs/architecture/performance-budget.md:83-92` |
| Preserve budget semantics in a separate "budget" mode | Reasonable direction; note there is no budget-mode recipe today, `ZERODECK_PERF_STRICT=1` only turns warnings into exit 1, and the existing p95 helper is not nearest-rank. Removing scripts in T7 requires explicit equivalence tests and link/doc updates | `deploy/perf/measure.sh:8-13`, `83-89`, `117-136`; `justfile:400-410`; `docs/architecture/performance-budget.md:85-92` |

Additional repo facts not mentioned by the plan:

- Neither `measure.sh` nor `workload.py` checks whether the chosen port is already owned. A
  pre-existing service answering `/healthz` can make the script report the wrong process's
  health/readiness. `measure.sh` hardcodes port `1339` and `workload.py` port `1340`.
  Evidence: `deploy/perf/measure.sh:9`, `40-61`; `deploy/perf/workload.py:24`, `92-98`.
- `measure.sh` starts the daemon with `env -i` and no `ZERODECK_PYTHON_HOST`; `/healthz` still
  succeeds when the Python host is unavailable because `python_host_ready` is only checked at
  `/readyz`. A budget smoke can therefore pass startup without a usable plugin host.
  Evidence: `deploy/perf/measure.sh:52-62`; `apps/daemon/config.blood:95-133`,
  `apps/daemon/main.blood:710-739`.
- The plan says the workload "should not call RSS collected after the load peak"; the current code
  already calls the post-load value `peak_rss` and prints `RSS idle -> busy`, so this is a real
  naming/measurement trap to fix in the new suite, not only a documentation nuance.
- `just ci` (`justfile:57`) does not include `perf` or `perf-workload`; the CI jobs in
  `.github/workflows/ci.yml` have no perf step, matching `docs/architecture/performance-budget.md:104-106`.
  There is no existing performance gate to break or preserve in CI.

---

## 2. Where a `bench` package would plug into the repo

### 2.1 Workspace and policy admission (verified in code)

`workspace.blood` is exact-matched by policy:

- Current members are `["apps/*", "packages/**", "tools/dto-gen"]` (`workspace.blood:1-4`).
- `tools/check-graph.sh` requires `members == ALLOWED_WORKSPACE_MEMBERS` exactly, in order
  (`tools/check-graph.sh:576`, `986-991`). A new `bench` member needs that list updated in the
  same order.
- Manifest scanning only looks at `apps/**/package.blood`, `packages/**/package.blood`, and
  `tools/dto-gen/package.blood` (`tools/check-graph.sh:585-588`). Source scanning only walks
  `apps`, `packages`, and `tools/dto-gen` (`tools/check-graph.sh:902-905`). A root `bench/`
  package would be invisible to both scanners unless explicitly added; leaving it invisible would
  bypass dependency, capability, crypto, TLS and extern-symbol checks. That is a policy gap, not
  an admission.
- Every package directory must exist in `ALLOWED_DEPS` or check-graph fails with "not in the §5.2
  permissions matrix" (`tools/check-graph.sh:618-625`). Non-empty `caps` also require a
  `CAP_CEILING` entry; without one the package is treated as pure and any cap fails
  (`tools/check-graph.sh:627-644`). `test_caps` defaults to the same ceiling unless
  `TEST_CAP_CEILING` overrides it (`tools/check-graph.sh:642-644`). Allowed `bench` dependencies
  must be listed explicitly; any `http` dependency fails globally (`tools/check-graph.sh:701-705`),
  and any `std.crypto` text reaches a fail across all scanned sources (`tools/check-graph.sh:913-921`).
- `apps/` placement would additionally trigger `tools/check-version.sh`, which loops over every
  `apps/*` directory and requires each app to consume `contracts.version.DECLARED_VERSION`
  (`tools/check-version.sh:38-57`). So `apps/bench` is not a neutral non-shipped location without
  extra coupling. A root `bench/` or `tools/bench/` avoids that loop.

### 2.2 Version, license, release and image lists

| Surface | Current behavior | Required change for root `bench/` |
|---|---|---|
| `tools/gen-version.sh` | Scans fixed bases `apps`, `packages`, `tools/dto-gen`; every scanned `package.blood` must have a top-level `version:` field and is rewritten to `VERSION` (`tools/gen-version.sh:67-89`) | Add `bench` to the scan list (or explicitly exempt a version-less tool). Do not bump `VERSION` manually (`AGENTS.md:65`). |
| `apps/release/sync.blood` | `check_versions` and `sync_versions` both scan only `["apps", "packages", "tools/dto-gen"]` (`apps/release/sync.blood:322-340`, `369-385`) | Add the same package source to both loops, otherwise `zerodeck-release versions check/sync` ignores or leaves bench stale. T1 only named `gen-version.sh`. |
| `tools/check-version.sh` | Calls `gen-version.sh --check`, checks Python/frontend versions and `apps/*` constants (`tools/check-version.sh:28-76`) | No change for a root `bench` member once `gen-version` includes it; still run it. |
| `tools/check-license.sh` / `package-licenses.json` | Validates only Blood `package.lock` + sidecar (SPDX allowlist, only `https://github.com/anomalyco/blood.git`, 40-hex commit, blake3 hash, matching metadata; `tools/check-license.sh:28-44`, `201-268`) | A pure `bench` with only std/workspace deps needs no lock change. Adding an external Blood package from another origin fails closed. Adding Python third-party deps is outside this checker and outside `hosts/python` (`dependencies = []`, `hosts/python/pyproject.toml:7`), so it would need its own pinned/license story. |
| `Dockerfile` `blood-builder` | Copies only `workspace.blood`, `package.lock`, `VERSION`, `apps/`, `packages/`, `tools/`, `contracts/` (`Dockerfile:227-253`) | **Add `COPY bench/ bench/` (build-only) or move bench under `tools/` (already covered by `COPY tools/ tools/`).** Without it, adding `bench` to workspace members makes `blood check`/`blood test` fail inside the image with `error: bench: is not a directory inside the checkout` (verified in scratch). The runtime stage copies only fixed binaries/python/frontend (`Dockerfile:288-294`), so bench still does not ship. |
| Release archives | `apps/release/docker_package.blood:282-290` extracts 5 binaries + Python host + frontend; `apps/release/archive.blood:32-42` fixes managed top-level and 5 manual binaries; `apps/release/validate.blood:300-315` validates that layout | No changes needed to leave bench unshipped. Do **not** add bench to `Dockerfile` runtime copies, `justfile` `_blood-build` (`justfile:727-736`), or `apps/release/*` lists. |
| CI enumeration | `blood` job runs `just check-blood` = lint + tests + DTO + 7 app builds (`justfile:117-123`, `.github/workflows/ci.yml:44-51`); no package list in one place | Once `bench` is a workspace member, `blood check` and `blood test --engine native` include it automatically; `_blood-build` still builds only the 7 apps. Avoid adding a new required job id (`AGENTS.md:74`). If `justfile`/`.github` change, AGENTS requires the full `just ci` verification (`AGENTS.md:100`). |

### 2.3 Does root `bench/package.blood` fit Blood conventions?

- Yes mechanically. Verified in a scratch workspace with `workspace.blood` member `bench`,
  `bench/package.blood` (`name: "bench"`, `entry: "bench.main"`, `caps: []`), `bench/main.blood`
  (`namespace bench`, `pub fn main()`), and tests placed in `bench/tests/` plus a nested directory:
  `blood check` returned `ok: check`; `blood test --engine native bench` ran all discovered tests;
  `blood build --release bench.main -o /tmp/zerodeck-bench` returned `ok: built bench.main -> ...`
  and the binary ran. A package name like `bench` is valid per `blood guide packages`; binary name
  `zerodeck-bench` is purely the `-o` output path, not inferred by Blood. Existing apps use
  `entry: "daemon.main"` etc. (`apps/daemon/package.blood`, `apps/cli/package.blood`).
- The repo's only non-shipped tool today is `tools/dto-gen` (`tools/dto-gen/package.blood`,
  `tools/dto-gen/dto_gen.blood:182`). Putting bench under `tools/bench/` would match that
  precedent and automatically be present in `Dockerfile`'s `COPY tools/ tools/`, but it still
  needs `check-graph` scanner/matrix/member updates, `gen-version.sh`, and `apps/release/sync.blood`
  additions (they special-case `tools/dto-gen` only). Root `bench/` is workable if the same lists
  plus the Dockerfile copy are updated.
- Package conventions to follow: explicit `caps`/`test_caps` in `package.blood`, 4-space Blood
  indentation, `namespace bench` across files, `tests` sibling convention preferred (99 existing
  `*_tests.blood` files, 0 under `tests/` subdirectories). No extra package per scenario is
  justified; one package with files is consistent with repo packages.

### 2.4 Policy-fit issues in the proposed tree

- `bench/package.blood` with no `batches` will have its `.blood` files discovered in test scope;
  benchmark tests should be pure/injected (fake clock, temp fixtures) or explicitly
  native-only, because `just _blood-test` also runs the VM lane with `BLOOD_TEST_VM=1`
  (`justfile:706-712`). `test_caps` must stay within the bench ceiling.
- `bench/fixtures/echo/` Python files are not covered by `hosts/python` ruff/pyright/tests
  (`justfile:858-877` runs only `hosts/python` and `tests`), and `hosts/python/pyproject.toml:7`
  must remain dependency-free. Any bench Python tests/adapters need an explicit just recipe or
  they will be untested in CI; third-party Python deps have no existing install/pin/license path
  in either image (verified `zerodeck-blood-dev:0.0.24-verify` Python 3.14.4 has no `websockets`;
  `zerodeck-dev:local` has Node 26, blood image has no `node`).
- `bench/results/.gitignore` is fine (test fixtures under `deploy/update/tests/fixtures/*/dist`
  have an explicit negation precedent, `.gitignore:28-31`). Do not commit raw run outputs or
  tokens.

---

## 3. Test discovery in Blood 0.0.24 (empirical)

**Rule verified for a package without `batches`:** test blocks in `.blood` files anywhere under the
package directory are discovered; the `tests/` subdirectory is not special and does not require
moving files to the package root. Naming `*_tests.blood` is the repo/style convention, not the only
discovered name in this experiment.

Scratch workspace: `/tmp/opencode/blood-scratch` (outside the repo), `workspace.blood` members
`["bench"]`, package `bench`, files `bench/root_tests.blood`, `bench/tests/metrics_tests.blood`,
`bench/tests2/nested_tests.blood`, `bench/tests/odd.blood`, `bench/tests/single_test.blood`,
`bench/tests.blood` — all with `namespace bench` and `test` blocks. Commands inside
`zerodeck-blood-dev:0.0.24-verify`:

```text
$ blood check
ok: check

$ blood test --engine native bench
ok listed=0 picked=3 executed=3 passed=3 failed=0 skipped=0 refused=0   # first run (3 files)

$ blood test bench --list
ok listed=6 picked=6 executed=0 passed=0 failed=0 skipped=0 refused=0   # all 6 including nested/odd names
```

Caveats:

- `blood test --engine native bench --list` fails: `test: --engine cannot combine with --list (use
  --list with selection options only)`. Use `blood test bench --list`.
- `blood build --release bench.main -o /tmp/zerodeck-bench` succeeds from the scratch workspace
  even with the test files present.
- If `workspace.blood` lists `bench` but the directory is absent, `blood check` exits 1 with
  `error: bench: is not a directory inside the checkout`; `blood test --engine native bench` exits
  2 with `refused request: bench: is not a directory inside the checkout`. This is exactly what
  the Dockerfile `blood-builder` would hit without `COPY bench/ bench/`.
- Plan T1's "confirm in T1" is therefore already answered; keep `bench/tests/*_tests.blood` or
  move to package root only for style consistency, not discovery. Existing repo has 99 root-level
  `*_tests.blood` files and no `tests/` Blood subdirectories.

---

## 4. Language/toolchain capability matrix for the planned runtime

Evidence from `zerodeck-blood-dev:0.0.24-verify` (`/opt/blood/bin/blood`, `blood 0.0.24 (store
vintage #e480e909)`, Python 3.14.4, no Node) and read-only Blood v0.0.24 source checkout used for
line-level confirmation (`/tmp/opencode/blood-0.0.24`, tag `v0.0.24`).

| Capability | Available in Blood 0.0.24? | Evidence | Workaround / cost |
|---|---|---|---|
| Monotonic clock | Yes. `std.perf.now_ns() -> u64` intrinsic, no caps; `std.time.Timer` uses `std.sys.Clock.now()` (monotonic), needs `.Clock`; `std.time.wall_ns()` is wall clock | `blood map --sig std/perf.blood`; `blood map --sig std/time.blood`; `std/sys.blood:8-19`, `std/time.blood:199-205`, `257-282` | Use `std.perf.now_ns` for measurement timestamps (no caps); `Timer` acceptable with `.Clock`; never use `wall_ns` for latency. |
| Sleep / polling | Yes. `std.time.sleep(Duration)` / `std.sys.Clock.sleep` (microsecond-resolution bounded usleep on POSIX); `.Clock` cap | `blood map --sig std/time.blood`; `std/time.blood:408-412`; `std/sys.blood:17-19` | 10 ms polling is fine; record actual resolution; signal interrupt ends one sleep only. |
| Child spawn / wait / timeout / process group | Yes for bench needs. `std.sys.spawn_io(cmd, SpawnOptions) -> IoChild` supports stdin/stdout/stderr modes, `own_group`, `reset_sigpipe`, `detached`; `std.sys.timeout(cmd, ns)`; `IoChild.pid/write_all/read_*/try_wait/wait_within/close/close_exit/wait/abort/detach`; `abort` kills the process group when `own_group` and reaps | `blood show std.sys.spawn_io`; `blood show std.sys.IoChild`; `blood map --sig std/sys/process.blood`; upstream `std/sys/process/capture.blood:412,477-820`; repo example `apps/daemon/admin_runtime.blood:855-891` | Pure-Blood process runner possible; no `bench/process.py`. `IoChild.abort` is immediate group kill; for graceful SIGTERM send `std.sys.Process.kill(leader_pid, 15)` (positive PID only) or `/bin/sh -c 'kill -TERM -PGID'` as daemon does, then `wait_within`, then `abort`. |
| Sockets / listener / poll | Yes. `std.sys.Net` has socket/listen/accept/accept_nonblocking/connect/connect_start/connect_finish/set_nonblocking/local_port/send/send_from/send_vectored2/recv/recv_upto/readable/shutdown_write/close; `std.sys.Poll`; `std.sys.Net.listen(port 0)` + `local_port` works | `blood show std.sys.Net`; `blood map --sig std/sys/net.blood`; `packages/runtime/gateway_http/gateway_tests.blood:619-622`; `std/sys/net.blood` | Bench needs `.Net`; can manage its own TCP probe/port; raw loopback only. |
| HTTP GET client | No first-party allowed client in repo policy. `pkg/http` is only allowed in `packages/runtime/gateway*`; `std` has no HTTP client in `blood guide std` | `tools/check-graph.sh:701-705`; `packages/runtime/gateway_http/package.blood:1-12`, `18-24`; `blood guide std` | Implement minimal loopback HTTP/1.1 GET over `std.sys.Net` for `/healthz`, `/readyz`, `/auth/token` (simple GET, read status/headers/body bounded; ~50–100 lines), or include token/readiness in the same Python adapter if one is used. |
| `pkg/http` WebSocket client | **Not usable under project policy.** Package itself is banned outside gateway (also `allow_ffi:false`), its `package.blood` declares `tls`/`tls.io`/`schedule` deps, and its source uses `std.crypto` (`websocket.blood:22,34` uses `std.crypto.sha1`; `client/ws_client.blood:1353,1363,1370` uses `std.crypto.Wipe`; header warns WebSocket handshakes use `std.crypto` even without TLS) | `package.lock:11-20`; cached `pkg/http/package.blood:1-3`; `pkg/http/websocket.blood:22,34`; `pkg/http/client/ws_client.blood:1353-1370`; `tools/check-graph.sh:10-18`, `691-709`, `913-921`; `AGENTS.md:30` | Do not add `http` dep or `std.crypto` text; do not relax graph policy. Same conclusion whether the blocker is the direct dependency ban or the crypto/TLS transitive block. |
| Existing first-party WS primitives | Partial. `packages/runtime/cef_cdp/sha1.blood` has local RFC 3174 SHA-1 (`pub fn sha1`, lines 1-5, 61-63); `cef_cdp/transport.blood:77-114` exposes `ws_accept_key`, `random_mask_key`, `generate_ws_key`; `packages/runtime/ws_session/frame.blood` is a pure `caps: []` RFC 6455 frame codec (`FrameDecoder.new`, `parse_header`, `encode_masked_frame`, ping/pong/close encoders; lines 1-5, 154-173, 478-540). No generic multi-call client API: `cef_cdp/ws_client.blood` is a CDP `Runtime.evaluate` single-command state machine using `steam_bundle`/`steam` | `packages/runtime/cef_cdp/transport.blood:1-17`, `75-115`; `packages/runtime/cef_cdp/sha1.blood:1-75`; `packages/runtime/cef_cdp/ws_client.blood:1-176`; `packages/runtime/ws_session/frame.blood:1-5`, `154-173`, `478-540`; `packages/runtime/ws_session/package.blood:1-6` | **Pure-Blood WS client can exist under policy** with local SHA-1 + framing + raw `std.sys.Net`/Poll/Clock/Random, but requires: either depending on `cef_cdp` (check-graph matrix edge `bench -> cef_cdp`, couples suite to production runtime, drags `steam`/`steam_bundle`/`ws_session`) or extracting/copying ~100 lines SHA-1 and using `ws_session` (needs `bench -> ws_session` matrix edge; copying frame codec duplicates code). Also must implement handshake response validation, client masking, ping/pong, fragmentation, close, ID/RPC multiplexing, timeouts, ACK. Cost 2–3 sessions; risk protocol edge cases and policy coupling. |
| Python WS client option | Python 3.14.4 present in blood image; `websockets` **not installed**; `hosts/python` requires `dependencies = []`; no Python dependency install in `just ci`; dev image has Node 26 but blood image has no Node | Image probe: `python3 -c "import websockets"` → `ModuleNotFoundError`; `hosts/python/pyproject.toml:7`; `Dockerfile:278-280` (runtime installs `python3`); `tools/blood/Dockerfile:58-69` | Preferred fallback: **stdlib-only Python WS/HTTP adapter** (stdlib `socket`/`ssl` not needed, `hashlib.sha1`, `json`, `select`, `time.monotonic_ns`) speaking JSONL to Blood; no third-party dependency or license policy gap. Adding `websockets` would require pinning/installing in Dockerfile/blood image and documenting license/supply chain (not covered by `check-license.sh`). Node built-in WebSocket works in dev image but not guaranteed on Steam Deck/blood image. |
| JSON encode/decode | Yes. `std.json.encode<T>`, `decode<T>`, `std.json.Value.parse/encode`, `@derive(std.Json)`, `Writer`, `Value` accessors; used throughout repo | `blood guide std`; `std/json.blood:1144-1219`; `std/json/value.blood:9-205`; `packages/contracts/wire.blood`, `contracts_tests.blood` | Pure Blood can build/parse results/environment; no serde/codegen dependency needed. Define local structs or use `std.json.Value`; avoid depending on production DTO package unless policy intentionally allows it. |
| Procfs / cgroupfs reading | Yes via `std.sys.Fs.read_text/list/lstat/read_link`. Pure cgroup parsers available: `std.sys.parse_cgroup_stat_field`, `parse_cgroup_cpu_stat`, `parse_cgroup_cpu_max`, `parse_cgroup_u64`, `parse_cgroup_pids_max`; telemetry service `HostTelemetry.Live` needs `std.os.Libc` and is host-wide, not target-specific | `blood map --sig std/sys/telemetry.blood`; upstream `std/sys/telemetry.blood:187-250`; `blood show std.sys.Fs`; repo uses `/proc` reads in `apps/daemon/worker.blood:2117-2145` | Read `/proc/<pid>/smaps_rollup`, `/proc/<pid>/stat`, `/proc/<pid>/fd`, `/sys/fs/cgroup/.../cpu.stat`, `cgroup.procs` with `.Fs`; no cgroup creation API needed if operator supplies/validates a cgroup path; creating sub-cgroup requires writeable cgroupfs, unavailable here. |
| PSS / memory | `/proc/<pid>/smaps_rollup` exists in container and contains `Pss:`/`Pss_*`; readable for own processes. `std.perf.rss_bytes()` and `peak_rss_bytes()` read `/proc/self/statm`/`/proc/self/status` for the **current process only**; `wait4_rusage(pid)` reaps child and returns maxrss, not PSS | Image probe `head -6 /proc/self/smaps_rollup` → `Rss: 7472 kB`, `Pss: 6726 kB`; `blood map --sig std/perf.blood`; upstream `std/perf.blood:517-560`, `739-760`; `std/perf/stats.blood` | Do not use `rss_bytes`/`peak_rss_bytes` for target. Parse `smaps_rollup` per validated PID; plan must separate PSS availability from cgroup CPU availability. Permission depends on same UID/ptrace; parent reading child normally allowed. |
| Quantiles | No public nearest-rank helper. `std.perf.stats.quantile_sorted` is R-7 linear interpolation (`f64`, requires non-empty, sorted); `std.perf.bench` has a private nearest-rank `p95_index` (`ceil(0.95*n)-1`) not reusable as-is | `blood map --sig std/perf/stats.blood`; upstream `std/perf/stats.blood:156-165`; `std/perf/bench.blood:130-139` | Implement small pure nearest-rank `u64` quantile in `bench/metrics.blood` with overflow-safe rank math (e.g. `(n*q + 99)/100` or use wide arithmetic); unit-test `[1..5]` and empty/regression cases. |
| Installed-tree size / hardlinks / symlinks | Yes: `std.sys.Fs.lstat`, `list`, `read_link`, `stat`; `std.sys.Stat` has `kind`, `len`, `inode`, `inode_hi`, `dev`, `nlink`; `Stat.file_id()` returns `(dev,inode)` | `blood show std.sys.Stat`; upstream `std/sys/fs.blood:31-79`; `blood show std.sys.Fs` | Implement recursive walk in bench; count regular files once by `FileId`, skip symlinks (`lstat` kind), do not follow external symlinks; supports plan's installed_bytes. |
| Process-tree / PID identity | Yes: `std.os.current_pid` (exists in repo use), `/proc/<pid>/stat` fields including starttime/ppid readable through Fs; `std.sys.Process.pid()`; `IoChild.pid()` | `blood map --sig std/sys/process.blood`; `apps/daemon/admin_runtime.blood:863-868`; `packages/platform/processes/spawn_tests.blood:43` | Validate PID + starttime before reading/stopping; parse `/proc` text; cgroup `cgroup.procs` descendants if cgroup supplied. |
| FFI / `std.crypto` / TLS | Forbidden for new bench packages. `ffi` only platform/trust_crypto; `std.crypto`, `tls`, `tls.io`, `jwt`, `bls`, `secp256k1` blocked; bench source would fail all these if scanners include it | `AGENTS.md:30`, `39`; `tools/check-graph.sh:17-23`, `646-667`, `701-709`, `913-921`; `workspace.blood:5-12` only audited grants for http/tls | Keep bench `caps` explicit, no FFI, no C shims, no crypto package text. Local RFC 6455 accept-key check with local SHA-1 is the only policy-compatible cryptographic-looking operation (as `cef_cdp` already does); it still requires deciding reuse vs copy. |
| Python plugin host runtime | System Python only, no embedded CPython. Daemon resolves `/usr/bin/python3` or `/bin/python3` (override `--python-bin`/`ZERODECK_PYTHON_BIN`); host dir checks `/opt/zerodeck/python`, `hosts/python`, `/workspace/hosts/python` (override `--python-host`/`ZERODECK_PYTHON_HOST`); runtime image apt-installs `python3`; `hosts/python` has zero third-party deps | `apps/daemon/config.blood:95-133`, `181-245`; `apps/daemon/worker.blood:1650-1684`; `Dockerfile:254-280`; `hosts/python/pyproject.toml:1-10`; image probe `/usr/bin/python3` = 3.14.4 | Fixture is stdlib async class; launcher must set absolute `ZERODECK_PYTHON_HOST` (or cwd containing `hosts/python`) when running a built daemon outside the repo root, or `/readyz` `python_host_ready` is false and plugins won't run. |

**Direct answer on a pure-Blood WS RPC client:** It can exist without loosening the crypto/TLS
policy, but only by building a small client on `std.sys.Net`/`Poll`/`Clock`/`Random` with RFC 6455
framing (available in pure `ws_session`) and a local SHA-1 accept-key check (available inside
`cef_cdp`, or implementable in bench). Under current check-graph policy, bench cannot import
`cef_cdp`/`ws_session` or `http` until the policy matrix is intentionally extended for the new
member; if bench must stay at zero production dependencies, it has to duplicate the small SHA-1 and
framing code, which is "creating a client" in practice. Risk is moderate: handshake, masking,
ping/pong, fragmentation, close, RPC multiplexing and bounded buffers are easy to get subtly wrong,
and tests need fake server coverage. A stdlib-only Python adapter is smaller and removes the
protocol risk while keeping measured RTT inside the adapter; it does not require a third-party
license or Dockerfile change. Do not use `pkg/http` or `std.crypto` either way.

---

## 5. ZeroDeck RPC surface, isolation, and plugin host

| Item | Verified reality | Evidence |
|---|---|---|
| `GET /auth/token` | Returns ephemeral token as `text/plain` plus capability headers; no auth required | `docs/architecture/wire-protocol.md:14-18`; `packages/runtime/gateway_http/gateway.blood:225-228`, `253-258` |
| `/ws?auth=...` | Loopback WS upgrade; query auth required because browsers cannot set headers; `session=` optional query is 1–64 `[A-Za-z0-9-]`, invalid rejected 400; omitted shares legacy namespace; recommended unique session id per bench session to isolate replay cache | `docs/architecture/wire-protocol.md:24`, `58-69`, `98-100`; `packages/runtime/gateway_http/auth.blood:302-357`; `deploy/update/tests/runtime-smoke.mjs:74-76` |
| WS message types | `-1 ERROR`, `0 CALL`, `1 REPLY`, `2 DISCARD`, `3 RECEIVED_RESPONSE` (ACK), `4 FULL_SYNC`, `5 EVENT`; contract constants match | `docs/architecture/wire-protocol.md:61-69`; `packages/contracts/wire.blood:30-36`; daemon ACK handler `apps/daemon/dispatch.blood:1176-1187`; replay admission `packages/runtime/replay/admit.blood:101-139` |
| `utilities/ping` | CALL returns REPLY `"pong"` | `docs/architecture/wire-protocol.md:72`; `apps/daemon/dispatch.blood:967` |
| `loader/get_plugins` | Returns `PluginSummary[]` with `name/version/load_type/disabled/loadable/passive/state/failure_reason/revision`; optional `[{ "include_revision": true }]` returns `{revision, plugins}`; state is PascalCase (`Running` etc.) | `docs/architecture/wire-protocol.md:74`; `packages/contracts/plugin.blood:20-96`; `apps/daemon/plugin_runtime.blood:1675-1745` |
| `loader/call_plugin_method` | `args: [plugin_name, method_name, ...positional_args]`, `legacy: false`; private `_` methods rejected; plugin errors return ERROR with name/error/traceback; worker not ready can yield DISCARD | `docs/architecture/wire-protocol.md:75`, `94-96`; `apps/daemon/dispatch.blood:1003` |
| ACK type 3 | Confirmed: `RECEIVED_RESPONSE` is client→server `{type:3,id}`; evicts completed cache entries in the session scope; does not touch in-flight; safe to send for every terminal reply (plan says confirm in T1; it is confirmed for ZeroDeck) | `docs/architecture/wire-protocol.md:67`, `118`; `packages/contracts/wire.blood:34`; `packages/runtime/replay/admit.blood:103-133` |
| `FULL_SYNC` | Frontend sends `{type:4,messages:[]}` on open in repo smoke; not required for a fresh `CALL`; replay semantics only. Bench can send empty FULL_SYNC or omit; do not reuse call IDs across connections without session isolation | `deploy/update/tests/runtime-smoke.mjs:96-106`; `docs/architecture/wire-protocol.md:98-118` |
| WS keepalive | Server sends WS `ping` every 30 s and disconnects a client that misses a pong by the next ping; pure-Blood client must answer pings (especially 60 min soak); Python stdlib adapter must implement pong too | `docs/architecture/wire-protocol.md:123`; `packages/runtime/cef_cdp/ws_client.blood` handles ping/pong (documented in `docs/architecture/performance-budget.md:96-98`) |
| EVENTS / errors | EVENTS have type 5 and no request id; ignore for RPC matching; unexpected/malformed REPLY/ERROR/DISCARD or wrong ID/payload must be counted failure, not success (plan review focus aligned) | `docs/architecture/wire-protocol.md:63-69`, `87-92`; `packages/contracts/wire.blood:122-135` |
| Isolated loopback launch | `--host 127.0.0.1` (default) and `--port N`; `parse_port` accepts `0`; server binds and logs `zerodeckd listening on http://<host>:<bound_port>`; `SERVER_HOST`/`SERVER_PORT` env alternatives. For `--port 0`, parse the listening line; for fixed ports, preflight/verify child owns listener; never kill unrelated processes | `apps/daemon/config.blood:4-7`, `47-64`, `156-171`, `197-222`; `apps/daemon/main.blood:877-922` |
| Scratch roots | `DECKY_USER_HOME`/`HOME` default `/home/deck`; `UNPRIVILEGED_PATH`/`PRIVILEGED_PATH` default `<HOME>/homebrew`; derived `plugins_dir=<unpriv>/plugins`, `settings_dir=<unpriv>/settings`, `runtime_dir=<unpriv>/data`, `log_dir=<unpriv>/logs`; set `HOME`, `DECKY_USER_HOME`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `ZERODECK_UPDATE_ROOT` to per-run scratch | `apps/daemon/config.blood:151-163`, `240-255`; `deploy/perf/workload.py:82-91`; `deploy/perf/measure.sh:52-60` |
| CEF/frontend isolation | `ZERODECK_DISABLE_CEF=1` keeps CEF supervisor disabled; no CLI flag; `--safe-mode`/`ZERODECK_SAFE_MODE` skips plugin execution (do **not** use for plugin scenarios); no frontend disable needed for backend scenarios | `apps/daemon/config.blood:172-175`, `194-196`, `252-255`; `docs/architecture/wire-protocol.md:19`, `138-158` |
| Readiness | `/readyz` requires `X-Decky-Auth` and returns `version`, `build_id`, `python_host_ready`, `safe_mode`, `invocation_id`; `/healthz` is unauthenticated liveness; `--check-config` probes python host and exits; startup waits for workers up to 12 s boot deadline before serving | `docs/architecture/wire-protocol.md:18-19`; `packages/runtime/gateway_http/gateway.blood:197-250`; `apps/daemon/config.blood:188-190`; `apps/daemon/main.blood:710-739`, `838-851` |
| Shutdown | SIGTERM drains HTTP + WS up to `SHUTDOWN_BUDGET_MS = 12000` then stops workers up to ~2 s; plan's fixed 10 s stop timeout is shorter than the daemon's graceful drain budget | `apps/daemon/config.blood:7`, `main.blood:956-962`, `1020-1045` |
| Plugin manifest/layout | Plugin dirs under `<unpriv>/plugins/<dir>`; `plugin.json` requires non-empty `name`, optional `author`, `flags`, `api_version`, `backend`; `main.py` present with no `backend` makes plugin non-passive; `package.json` optional; settings persist to `<settings_dir>/loader.json`; plugin order/directory order; fixture `ci-echo` is `api_version: 1`, `flags: []`, async `echo(value)` returning `{plugin, value}` | `apps/daemon/worker.blood:290-381`, `384-405`; `docs/architecture/wire-protocol.md:266-299`; `deploy/update/tests/fixtures/ci-echo/*`; `deploy/update/tests/runtime-smoke.mjs:103-136` |
| Plugin workers/host | Python worker launched as `/usr/bin/python3 -I -s -c ... run_module zerodeck_py_host ... --fd <inherited>` with `processes.spawn_c`, dropped to host user unless `"root"`; env includes `DECKY_*`; inherited socketpair FD; no third-party deps; `python_host_dir` tree trust checked when root; run bench as unprivileged user with scratch dirs to avoid root ownership constraints | `apps/daemon/worker.blood:1650-1695`; `apps/daemon/worker.blood:621-650`; `packages/platform/processes/package.blood:1-8`; `AGENTS.md:51` |
| Many plugins | Daemon launches all workers before serving; waits up to 12 s in parallel before READY; plugin inventory reports state; readiness should require exact expected list, non-passive/loadable, `Running`, and echo response; do not rely on `/healthz` alone | `apps/daemon/main.blood:806-851`; `apps/daemon/plugin_runtime.blood:1675-1745`; `deploy/update/tests/runtime-smoke.mjs:53-63`, `100-136` |
| Fixture payload | Plan's 64-byte "value" should be an exact deterministic JSON value; validate returned payload content, not just `success`; `CI Echo` returns dict with `value`; for unique plugin copies each `plugin.json` must carry a unique `name` (directory name alone is not the wire name) | `deploy/update/tests/fixtures/ci-echo/main.py:1-3`, `plugin.json:1-7`; `docs/architecture/wire-protocol.md:74-75` |

**Does ZeroDeck support launching from a scratch dir with N generated plugin folders?** Yes, with
caveats: create `scratch/home`, `scratch/homebrew/plugins/bench-echo-NN`, write unique
`plugin.json` + `main.py`; set `HOME`/`DECKY_USER_HOME`/`UNPRIVILEGED_PATH`/`PRIVILEGED_PATH`/
`ZERODECK_UPDATE_ROOT`/`ZERODECK_PYTHON_HOST`/`ZERODECK_DISABLE_CEF=1` and pass
`--host 127.0.0.1 --port 0` (or fixed preflighted port); ensure Python host dir path exists and
is readable/trusted; run the whole process as a non-root user; do not set `--safe-mode`. The
daemon uses the system Python 3 (`/usr/bin/python3`, 3.14.4 in the pinned image; runtime image
installs `python3` from `debian:bookworm-slim`), with `hosts/python/zerodeck_py_host` as the
in-process worker module — no embedded interpreter or pip dependencies.

---

## 6. Environment measurement feasibility (dev containers and documented Steam Deck)

### 6.1 Observed in this environment (read-only probes)

```text
$ docker info --format 'ServerVersion={{.ServerVersion}} ... CgroupDriver={{.CgroupDriver}} CgroupVersion={{.CgroupVersion}} ...'
ServerVersion=29.1.3 Driver=overlayfs CgroupDriver=systemd CgroupVersion=2
SecurityOptions=[name=apparmor name=seccomp,profile=builtin name=cgroupns] Arch=x86_64 CPUs=2 MemTotal=8321126400 OS=Ubuntu 26.04.1 LTS

$ docker run --rm --entrypoint sh zerodeck-blood-dev:0.0.24-verify -lc '...'
--- /proc/self/cgroup
0::/
--- mounts
cgroup /sys/fs/cgroup cgroup2 ro,nosuid,nodev,noexec,relatime,nsdelegate,memory_recursiveprot,memory_hugetlb_accounting 0 0
--- controllers
cpuset cpu io memory hugetlb pids rdma misc dmem
--- subtree_control
(empty)
--- cpu.stat
usage_usec 86755
user_usec 41817
system_usec 44937
--- memory.current
2367488
--- smaps_rollup
... [rollup]
Rss:                7472 kB
Pss:                6726 kB
Pss_Dirty:          1408 kB
--- mkdir /sys/fs/cgroup/bench-probe
mkdir: Read-only file system
--- caps
CapEff:	0000000000000000
NoNewPrivs:	0
```

The container has its own cgroup namespace (`0::/`), so `/sys/fs/cgroup/cpu.stat` and
`memory.current` describe the **whole container**, including the benchmark harness and any other
processes in that container; they are readable but **not** target-only. The filesystem is mounted
`ro`; `mkdir` fails; there is no `CAP_SYS_ADMIN`/writeable delegated subtree. The compose `dev`
service additionally sets `user: dev`, `cap_drop: [ALL]`, `no-new-privileges: true`
(`compose.yaml:12-28`), and `privileged-test` only adds `SETUID/SETGID/CHOWN/KILL/DAC_OVERRIDE/FOWNER`
(`compose.yaml:130-156`); neither grants cgroup write. The blood development image similarly runs
as unprivileged `dev` (`tools/blood/Dockerfile:151-159`) with no cgroup mount override. A
privileged/`--cgroupns=host` environment or a host-delegated cgroup would be required; that is not
the project's default dev/CI configuration and should not be made mandatory.

`/proc/self/smaps_rollup` is present and readable in the image; PSS (`Pss: 6726 kB`) is available
for same-UID processes. On Linux, access to another process's `smaps_rollup` follows ptrace access
checks; a bench parent reading its own spawned target/children normally works, while a non-root
user cannot read a root-owned target or a target in another user namespace. The container probe
used `CapEff=0` (direct `docker run`; compose dev also `cap_drop: ALL`).

### 6.2 Consequences for the plan

- **CPU (cgroup v2 exclusive): unavailable in the pinned dev/blood/CI containers.** The plan's
  requirement that CPU use a dedicated cgroup and otherwise be `N/A` is correct fail-closed
  behavior, but it means `just bench` in the dev container and CI smoke cannot produce publishable
  CPU numbers; smoke must succeed with CPU `N/A` and a recorded reason. Do not use the container's
  own `cpu.stat` or `ps %cpu` as a substitute for target-only CPU.
- **PSS:** technically readable from `/proc/<pid>/smaps_rollup` even when cgroup creation is
  unavailable, provided the target and workers are owned by the bench user and can be enumerated
  with validated PID + starttime (or cgroup.procs if a cgroup is supplied). This should be treated
  as a separate capability with an explicit completeness flag/scope; if workers cannot be reliably
  attributed (e.g., daemon runs as root and drops workers, or processes reparent), mark PSS
  incomplete/`N/A` rather than silently summing only the main PID. Plan currently couples memory
  and CPU to the cgroup requirement; splitting them is a concrete improvement.
- **Harness attribution:** even if a writable sub-cgroup were supplied, the bench harness itself
  must stay outside it and the cgroup must contain only the target process tree; spawn/poll/JSON
  work must not run inside the measured cgroup. `cpu.stat usage_usec` delta divided by monotonic
  elapsed is the right formula when that condition holds; include exited workers (cgroup accounting
  does, process-tree polling does not).
- **Steam Deck / SteamOS (honest uncertainty):** not tested here. SteamOS uses systemd and cgroup
  v2, but whether a non-root `deck` user can create/manage a delegated sub-cgroup or use
  `systemd-run --user --scope -p CPUAccounting=yes -p MemoryAccounting=yes` and read its
  `cpu.stat` depends on the image's systemd delegation/controller settings and cgroupfs
  permissions; this must be probed on a real device and cannot be assumed. PSS for the user's own
  target/workers via `/proc/<pid>/smaps_rollup` is the most portable Linux metric and should be
  attempted separately; CPU without a reliable delegated cgroup should be `N/A` (or a clearly
  labeled diagnostic, never a comparable metric). Steam Deck power/thermal/energy and FPS/QAM
  measurements remain out of v1 scope as the plan says.

---

## 7. Section-by-section verdicts

| Plan section | Verdict | Evidence / concrete recommendation |
|---|---|---|
| 1. Why replace current suite | **Needs change (mostly accurate)** | Claims table above: correct on wall clock, `/healthz` only, main-PID RSS, `ps %cpu` lifetime average, HTTP-only workload, budgets/2.9 MiB/historical baseline. Add nuances: `measure.sh` uses Python/curl per **startup poll** while `workload.py` uses Python `urllib` per HTTP call; no port ownership check; `workload.py`'s "peak" is sampled after load; current p95 is not nearest-rank. Keep legacy budget semantics; do not remove scripts until equivalence is proven. |
| 2. Architecture and tree | **Needs change** | Test discovery in `bench/tests/` works (verified); one package is right; no scenario subpackages. Fix doc destination (not `docs/superpowers/plans/`, gitignored/ignored); fix package admission lists (workspace, check-graph manifest+source scanners/matrix/caps, gen-version, apps/release sync, Dockerfile COPY) and consider `tools/bench` for repo-tool convention; `bench/process.py` unnecessary for spawn/kill due `std.sys.spawn_io`; transport adapter decision must be explicit; tests should follow pure injected style or native-only tags so the full native/VM lanes pass; no third-party Python dependency without pin/license/test integration. |
| 3. Targets and preflight | **Needs change** | ZeroDeck route list and ACK type 3 confirmed (`wire-protocol.md:61-75`, `contracts/wire.blood:30-36`). `pkg/http` WS impossible under graph/crypto policy; choose pure-Blood client vs stdlib Python adapter in spike; `websockets` is not installed and would need dependency handling. ZeroDeck supports `--port 0` + listening log (`main.blood:910-922`), scratch env roots, `ZERODECK_DISABLE_CEF=1`, `/readyz` identity/python readiness, no embedded Python. Add: `ZERODECK_PYTHON_HOST` absolute path when cwd differs; `--safe-mode` off for plugin runs; plugin `name` uniqueness; session param; WS ping/pong; FULL_SYNC optional; ACK 3; shutdown timeout >12 s; no auto-download/execution of third-party releases — require operator-provided archives/hashes and mark unqualified. Reject occupied ports without killing strangers; verify target process ownership before signaling. |
| 4. Scenarios and measurements | **Over-scoped / needs change** | Keep startup/idle/RPC minimal for v1; scale (up to 20 Python workers) and 60-min soak are expensive/flaky and should be deferred/optional; startup readiness must require authenticated session + `/readyz`/build identity + ping + exact inventory + echo, not `/healthz`; validate reply payload/ID, handle DISCARD/ERROR/wrong ID; same fixture/payload semantics across loaders; no mixed transports; headless mode differences marked not comparable; no FPS/battery inference (correct). |
| 5. Fixed profiles | **Needs change** | Values are reasonable for full publication, but full (30 startups, 3 idle sessions × 60 s, 5 RPC sessions × 2000 calls, scale 20 plugins, 60 min soak) is too large for the first implementation/CI; trim v1 to smoke/quick and core scenarios, keep profile fields extensible. Ensure stop timeout ≥ daemon drain (12 s + worker grace), not 10 s; record sampling resolution, N, failures; no thresholds in CI; balanced order only needed for publication stats, keep deterministic/default for smoke. |
| 6. Linux metrics | **Needs change / premise wrong for container CI** | Cgroup v2 dedicated sub-cgroup unavailable in pinned images (`/sys/fs/cgroup` ro, mkdir fails, no caps); `cpu.stat`/`memory.current` exist but include harness. Mark CPU `N/A` unless a validated dedicated cgroup is supplied; treat PSS via `smaps_rollup` separately as available for validated same-UID process tree, with completeness/scope; never fall back silently to main PID/`ps %cpu`. Implement nearest-rank quantile (std `quantile_sorted` is linear interpolation; private `p95_index` not public). Reading procfs/cgroup via `std.sys.Fs` and pure `parse_cgroup_*` is feasible; validate PID+starttime and avoid PID reuse. Harness calibration is good but define it in T5/T4 tasks and record client overhead. |
| 7. CLI and artifacts | **Sound with changes** | Interface/output schema is sensible; keep exit codes/partial results and no secrets; include transport backend/version, availability reasons, environment/cgroup/PSS scope, sampling resolution, target hashes, profile/order; atomic writes using Blood durable/atomic APIs; `bench/results` ignored; don't create dashboard/score; document `--port`/env config; `zerodeck-bench` as build output is valid (verified `blood build --release bench.main -o ...`). |
| T1 — qualify toolchain/contract/package | **Needs change; split spike from scaffold** | Spike is the right first step, but do not mix time-boxed protocol/policy investigation with immediate workspace/check-graph/Dockerfile edits. Discovery already answered: subdir tests work; root `bench` member builds. T1 must add Dockerfile builder copy, gen-version **and** apps/release sync lists, check-graph manifest/source scanners and matrix/caps; fix doc path. External release validation must use operator-supplied artifacts (no auto-download/execute). Decide pure-Blood WS vs stdlib adapter before writing transport code. |
| T2 — targets/safe lifecycle | **Needs change; simpler in Blood than planned** | Use `std.sys.spawn_io`/`IoChild` (`own_group`, `wait_within`, `abort`, `timeout`) + `std.sys.Process.kill`/pid+starttime validation; no Python process helper. Handle ZeroDeck `--port 0` and fixed ports for other targets; refuse occupied ports; scratch-only cleanup with resolve/prefix checks; graceful TERM then >12 s wait then abort; no killing installed services; lock per run; tests with fake commands/pure parsers. Keep target config explicit, no new config format; avoid root daemon runs in tests. |
| T3 — fixture and RPC session | **Needs change** | Fixture shape is sound (`plugin.json` unique name + `main.py`; `package.json` optional) and Python stdlib is right; validate response value/ID/error/discard; ACK type 3 confirmed; session query recommended; FULL_SYNC empty optional; implement WS ping/pong (required for 30 s keepalive/soak); single connection for throughput; no third-party `websockets` without dependency/license plan; prefer stdlib Python adapter or pure-Blood client after spike; measure RTT at socket inside adapter; never log token. |
| T4 — Linux collection/statistics | **Wrong premise as gated requirement / needs change** | Same cgroup findings: do not require a cgroup to implement/run tests; implement pure parsers/quantiles with synthetic procfs/cgroup fixtures and injected clock; live CPU only with validated dedicated cgroup path, else `N/A`; PSS from `smaps_rollup` with explicit scope; installed_bytes/hardlink dedup feasible with `Stat.file_id`/`nlink`; no `std.perf.rss_bytes` for target (`std/perf.blood` reads self only); tests for regression/empty/permission/PID reuse. |
| T5 — scenarios/profiles | **Over-scoped for v1** | Implement startup + idle + RPC (sequential + limited pipeline) for smoke/quick/core-full; defer scale/soak to follow-up once transport and metrics are stable; clean failure/timeout semantics; partial results; include calibration/no per-request subprocess/logs; pure scenario tests with injected clock/transport; ZeroDeck smoke validation is reasonable but don't store smoke as publishable baseline. |
| T6 — reports | **Sound** | Keep schema_v1, raw ns samples, statuses/reasons, compatibility gating, no composite score, deterministic IDs, sanitized logs, atomic writes, synthetic tests. Add environment fields for cgroup/PSS capability and `client_backend`/harness overhead; ensure no secrets/token; Markdown derived from same JSON. |
| T7 — Just/legacy/docs/validation | **Over-scoped / risky migration** | First v1 PR should add `just bench`/`bench-smoke` using public→private recipe style without removing `deploy/perf/measure.sh` or `workload.py`; preserve `just perf`/`perf-workload` and budget strict env semantics; only migrate/remove legacy after equivalence tests and doc updates. Avoid new required CI job IDs; CI smoke no third-party downloads/no performance thresholds; if tests are in workspace they run in `blood` job automatically, add only a focused smoke step if runtime permits. `justfile`/`.github` changes trigger AGENTS requirement to run full `just ci`; `just docs-links` required after docs changes. |

---

## 8. Explicit answers

### (a) What makes sense to ship in v1 vs cut/defer

**Ship in v1 (repo-side, honest, small):**

- One Blood package (`bench` or `tools/bench`) with proper policy/version/Dockerfile integration,
  a minimal CLI (`run --profile smoke|quick [--target zerodeck]`), and pure unit tests for CLI,
  metrics parsing/quantiles, compatibility/report logic.
- Isolated ZeroDeck launcher with scratch roots, loopback-only `--port 0` (parse bound port) or
  preflighted fixed port, `ZERODECK_DISABLE_CEF=1`, `ZERODECK_PYTHON_HOST`, non-root execution,
  `--readyz` + auth + WS ping + exact inventory + echo readiness, graceful stop, cleanup/lock.
- Echo fixture written to be Decky-compatible (Python stdlib `main.py`, unique `plugin.json`
  names, `api_version: 1`, `flags: []`, deterministic JSON echo response).
- One shared WS RPC client implementation for all targets, selected in the spike: prefer a small
  pure-Blood client only if the reuse/copy decision is clean; otherwise a **stdlib-only Python
  adapter** (no `websockets` dependency), always measuring RTT at the socket, with ACK 3, ID
  matching, error/discard handling, and ping/pong. Target registry supports zero, decky,
  decky-rust, but any target whose launch/contract is not qualified is refused/marked
  `unsupported`/pending rather than simulated.
- Scenarios: startup, idle, RPC (ping + echo) with smoke/quick profiles; nearest-rank quantiles,
  raw samples, errors, monotonic timing; PSS via `smaps_rollup` only when validated for the
  target tree with explicit scope/completeness; cgroup CPU only with a validated delegated cgroup,
  otherwise `N/A` with reason. `installed_bytes` optional if time allows (pure Blood stat walk).
- Environment JSON + results JSON (`schema_version: 1`) + Markdown report, atomic writes, no
  secrets, no composite score, no historical mixing; `bench/results/` gitignored.
- `just bench` / `just bench-smoke` recipes, docs in a tracked location (not docs/superpowers),
  existing `just perf`/`perf-workload` untouched; CI smoke without thresholds and without
  third-party downloads, reusing existing required job ids.

**Cut / defer from v1:**

- 60-minute soak, 20-plugin scale matrix, multi-round balanced A/B/C publication workflow,
  full 30-startup/5-session campaigns; 1% idle CPU / 16 MiB budget migration/removal.
- Third-party loader adapters' full qualification until operator supplies exact release archives
  and spike verifies protocol/launch/headless mode; external release downloading/execution
  automation; CEF/QAM/FPS/energy/battery (already v2, keep out).
- Pure-Blood RFC 6455 client if it forks production crypto/framing into another implementation
  or requires weakening policy; revisit only after spike proves a clean neutral boundary.
- Removal of `deploy/perf/measure.sh`/`workload.py`; Python third-party dependency installation;
  any change to production loader code or release packaging.

### (b) Is a spike T1 the right first step, and what must it answer?

**Yes — a time-boxed T1 spike is the right first step, but it should be split from production
policy edits:** do the spike in a scratch/worktree with no production changes, record a decision
note, then merge the small scaffold/policy PR. Questions it must answer with commands/output:

1. **Package placement and admission:** root `bench` vs `tools/bench`; exact edits for
   `workspace.blood`, `tools/check-graph.sh` (manifest scanner, source scanner, `ALLOWED_DEPS`,
   `CAP_CEILING`, `TEST_CAP_CEILING`, workspace members), `tools/gen-version.sh`,
   `apps/release/sync.blood` (both loops), `Dockerfile` builder copy, `justfile`/CI lists; prove
   `blood check`, `blood test --engine native bench`, `blood build --release bench.main -o
   .blood/bin/zerodeck-bench`, `./tools/check-graph.sh`, `./tools/check-license.sh`,
   `./tools/check-version.sh`, and Docker runtime build succeed; prove bench is absent from
   release archives. Test discovery rule: confirmed; include in note.
2. **ZeroDeck isolated launch:** exact env/flags/scratch layout, `--port 0` bound-port parsing vs
   fixed port preflight, `--readyz` identity + `python_host_ready`, `--safe-mode` off,
   `ZERODECK_DISABLE_CEF=1`, `ZERODECK_PYTHON_HOST` path, plugin fixture install/name, startup
   waiting for workers, readiness probe sequence, SIGTERM drain (12 s) vs forced cleanup, log
   redaction, no token persisted.
3. **Public RPC contract for each available target (operator-provided archives only):** auth
   token route/header/query, WS handshake and session id, CALL/REPLY/ACK(3)/ERROR/DISCARD/EVENT/
   FULL_SYNC formats and integer types, ID matching, ACK requirement, one-connection behavior,
   ping/pong, plugin manifest/method compatibility, response payload validation, headless/isolated
   launch mode, Python/runtime version, permissions/root/systemd requirements, artifact hashes and
   versions. Do not automatically download or execute third-party releases; record unqualified
   targets as pending.
4. **Transport decision:** compare pure-Blood client (reuse `ws_session` framing + local SHA-1
   from `cef_cdp` or copy; policy/coupling cost; effort/risk) with stdlib-only Python adapter
   (JSONL open/call/close, ACK, monotonic_ns RTT at socket; no new dependency) and note why
   `pkg/http`/`std.crypto` cannot be used. Choose one implementation for all targets and record
   `client_backend`; no mixed transports.
5. **Measurement environment:** probe cgroup v2 write/delegation in dev container, CI, and (if
   available) Steam Deck non-root session; confirm PSS/smaps_rollup permission and target
   attribution; decide exact `N/A`/reason representation and CI smoke behavior; ensure harness
   overhead is measured/calibrated and cgroup never includes bench.
6. **Scope and compatibility:** decide v1 scenarios/profiles to cut, whether to keep legacy perf
   scripts, exact tracked doc location, and acceptance commands for verification.

### (c) Effort estimate (worker-sessions; assumptions stated)

Assumptions: one session is a focused implementation/test pass in an isolated worktree, excluding
review/CI waits and excluding physical Steam Deck/third-party release availability. Full plan
includes three targets' qualification, scale/soak, profiles/CI/docs, and transport; trimmed v1
excludes soak/scale/unqualified targets and legacy removal.

| Scope | Estimate | Breakdown / note |
|---|---|---|
| Full plan T1–T7 as written | **~14–20 sessions** (plus external release/hardware waiting) | T1 2–3 (spike + policy/Dockerfile/version/CI wiring), T2 2–3, T3 3–4, T4 2–3, T5 2–3, T6 1–2, T7 2–3; add ~2–3 if pure-Blood WS client is built instead of stdlib Python adapter; add CI/integration/review overhead; hardware/Decky/Fork qualification is calendar work, not counted. |
| Trimmed v1 (recommended) | **~6–9 sessions** | Spike/decision 1; package/policy/Dockerfile/version/doc scaffold 1; ZeroDeck lifecycle+fixture+ready 1–2; shared transport/RPC 1–2 (pure-Blood adds ~2 vs stdlib adapter); metrics/parsers/report 1–2; Just/docs/CI smoke + verification 1–2. If using stdlib-only Python adapter and deferring all non-ZeroDeck targets, lower end (~6–7) is realistic; pure-Blood WS or Docker/CI full `just ci` iteration pushes toward 9+. |

### (d) Policy/process contradictions to fix

- **Doc location:** proposed `docs/superpowers/plans/...` contradicts `.gitignore:24-25`
  (gitignored) and `apps/release/docs_links.blood:594-603` (ignored by link checker); that archive
  was removed in `425f46e` and the commit message says directives/ADRs live in
  `docs/architecture`. Use a tracked `notes/` or canonical docs location (or `docs/architecture/adr`
  for a durable decision), not `docs/superpowers`.
- **Package allowlists/graph:** root `bench` is not admitted by `workspace.blood`,
  `check-graph.sh`, `gen-version.sh`, `apps/release/sync.blood`, or Docker builder `COPY`; adding
  it requires deliberate policy edits and keeping production allowlists tight (no relaxation of
  `http`/crypto/TLS/FFI rules). If a Python third-party package is added, it is not covered by
  `check-license.sh`/`package-licenses.json` and `hosts/python` must remain dependency-free.
- **Crypto/TLS:** `pkg/http` is banned outside gateway and uses `std.crypto` in WebSocket
  handshake; `std.crypto`, `pkg/tls`, `pkg/jwt`, `pkg/bls`, `pkg/secp256k1` are blocked. A pure
  Blood implementation must avoid `std.crypto` text and get any new edge through the policy matrix
  intentionally; a Python adapter must not be used to hide crypto/TLS policy violations (loopback
  only, no TLS).
- **No perf gates in CI:** plan's global constraint is right and matches
  `docs/architecture/performance-budget.md:104-106`; do not add threshold gates to CI.
- **Docker-first:** toolchain/test commands belong in Docker/pinned images and Just recipes
  (`AGENTS.md:70-76`); do not add host installs/dependencies. `justfile`/`Dockerfile`/`.github`
  changes trigger full `just ci` verification; `notes/` / docs changes require `just docs-links`
  (`AGENTS.md:80-100`). No manual `VERSION` bumps (`AGENTS.md:65`).
- **No third-party downloads/execution:** plan's global constraint and T1 "releases candidatas"
  need explicit operator-provided artifact semantics; honor it in tests/CI and never publish
  unqualified target numbers.
- **Non-root/privilege:** bench should run as the normal user, not root; daemon root runs trigger
  plugin trust/drop rules and PSS access issues. No weakening of SafePath/atomic writes: bench
  result writes should be atomic/private in its scratch/output dirs, cleanup must stay inside
  scratch.

---

## 9. Recommended revised v1 scope, spike definition, task breakdown

### Revised v1 acceptance criteria

1. `bench` is a first-class workspace member (or `tools/bench`) with `caps`/`test_caps`, passes
   `blood check`, `blood test --engine native bench`, `blood build --release bench.main -o
   .blood/bin/zerodeck-bench`, `check-graph`, `check-license`, `check-version`, and does not
   appear in runtime image/release archive outputs; Docker builder includes it for build only.
2. `just bench-smoke` (and `just bench quick zerodeck`) runs on a clean Linux dev container or
   host, launches an isolated loopback ZeroDeck daemon from scratch with fixture plugins, waits
   for authenticated `/readyz` + WS ping + exact inventory + echo, imposes no host side effects,
   cleans up reliably, and writes `environment.json` + `results.json` + `report.md`.
3. `results.json` uses schema version 1, raw ns samples and error counts, nearest-rank quantiles,
   explicit `N/A`+reason for unavailable metrics, no tokens/secrets, and Markdown deltas only for
   compatible same-profile/transport/fixture/mode/machine contexts.
4. CPU is reported only when a dedicated validated cgroup is supplied; PSS is reported only for a
   validated target process tree with scope; CI smoke passes with `N/A` for unavailable metrics
   (recorded), no performance thresholds.
5. Target registry supports `zerodeck`, `decky`, `decky-rust`, but any unqualified/unsupported
   target is explicitly refused/marked pending; no auto-download/execution; same transport client
   for all measured targets.
6. Legacy `just perf`/`just perf-workload` and `deploy/perf/*` remain intact (or are migrated only
   in a separate, equivalence-tested change); docs live in a tracked location and `just
   docs-links` passes; no production loader behavior changes.

### Suggested task breakdown (trimmed v1)

| Task | Scope | Est. sessions | Main risks |
|---|---|---:|---|
| **S0 — T1 spike/decision** | Time-boxed scratch/worktree spike answering the six questions in §8(b); record policy/Dockerfile/doc-location impact and transport decision; no production edits required beyond scratch/notes | 1–2 | External releases unavailable (defer target qualification); pure-Blood WS effort underestimated |
| **W1 — Package + policy + build scaffold** | Add `bench`/`tools/bench`; update workspace, check-graph scanners/matrix/caps, gen-version, apps/release sync, Dockerfile builder COPY; minimal CLI parse/types and tests; tracked README/decision record; prove build/check/version/policy and non-shipping | 1 | Missing a scanner/list leaves policy gap or breaks Docker build; test discovery native/VM caps |
| **W2 — ZeroDeck lifecycle + fixture** | Isolated scratch launcher using `std.sys.spawn_io`/`IoChild`; `--port 0` bound-port parse or preflight; lock/cleanup/signal safety; fixture echo plugin generation/unique names; ready checks; tests with fake commands/PID validation | 1–2 | Daemon 12 s drain; worker attribution; cwd-sensitive python host path; port/ownership races |
| **W3 — Shared RPC transport** | Selected client (pure Blood or stdlib Python adapter) for token/health + WS open/call/pipeline/ACK/error/discard/ping-pong/close; ID/payload validation; timeout; no token logs; fake-server tests; ZeroDeck smoke | 1–2 (pure-Blood +1–2) | Handshake/framing/ping-pong bugs; Python adapter overhead/measurement; no `websockets` dependency; proxy env leakage |
| **W4 — Metrics + core scenarios** | Monotonic/nearest-rank/metrics parsers, PSS/cgroup availability, `N/A` reasons, installed_bytes optional; startup/idle/RPC scenarios with smoke/quick/core-full; raw samples/errors/partial results; synthetic tests | 1–2 | Cgroup unavailable; PSS permission/completeness; PID reuse; scenario timing/flakiness |
| **W5 — Reports + Just/docs/CI smoke** | `environment.json`/`results.json`/`report.md`, compatibility/deltas, atomic writes, no secrets; `run.sh` + public/private Just recipes; docs in tracked path; CI smoke hook in existing job/recipe (no thresholds); full required verification (including `just ci` because justfile/docs/CI touched) | 1–2 | CI runtime; docs-links/required pages; full `just ci` time on 2 vCPU; accidental release/version changes |
| **Later (v1.1/v2)** | Scale/soak, full profiles, multi-round publication, qualified Decky/Fork adapters, legacy perf migration/removal, pure-Blood WS optimisation, hardware FPS/energy/QAM | Deferred | Scope/time; external target availability; physical Deck access |

## Appendix — commands run for evidence (read-only/scratch)

- Read plan and repo files listed above; no repo writes.
- Scratch Blood discovery/build tests inside `zerodeck-blood-dev:0.0.24-verify` with
  `/tmp/opencode/blood-scratch` mounted: `blood check`, `blood test --engine native bench`,
  `blood test bench --list`, `blood test --engine native bench --list` (expected error),
  `blood build --release bench.main -o /tmp/zerodeck-bench`; missing-member copy under
  `/tmp/opencode/missing-member-test` reproduced the `bench: is not a directory` failure.
- Toolchain probes inside the same image: `blood --version`, `blood guide std`, `blood guide
  packages`, `blood guide testing`, `blood guide perf`, `blood guide traps`, `blood map --sig
  std/perf.blood`, `std/time.blood`, `std/sys.blood`, `std/sys/process.blood`, `std/sys/net.blood`,
  `std/sys/telemetry.blood`, `blood show` for `std.sys.Net`, `std.sys.Fs`, `std.sys.Stat`,
  `std.sys.spawn_io`, `std.sys.IoChild`, `std.sys.Process`, `std.sys.Command`/timeout.
- Environment probes: `docker info`, container `/proc/self/cgroup`, `/proc/mounts` cgroup line,
  `cgroup.controllers`, `cgroup.subtree_control`, `cpu.stat`, `memory.current`,
  `/proc/self/smaps_rollup`, `mkdir /sys/fs/cgroup/bench-probe`, `/proc/self/status` caps/no-new-privs,
  Python/websockets import probe. No host installs, no production changes, no sibling worktree
  access.
