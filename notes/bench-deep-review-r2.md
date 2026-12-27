# ZeroDeck Benchmark Suite v1 — Focused Re-Review (PR #140, Round 2)

- **Reviewed ref:** `feat/bench` at `9785b83` (fix round `9e9bff4..9785b83`, 6 commits, 20 files, `+1300/-630`)
- **Review branch:** `review/bench-v1-r2` (branched from `9785b83`, not pushed)
- **Previous review:** `notes/bench-deep-review.md` (**NO-GO**: 1 Critical F1, 8 Warnings F2–F9, 7 Suggestions S1–S7)

## Verdict Summary — **GO**

| Item | Status |
|---|---|
| **Overall verdict** | **GO** |
| Critical (F1) | **1/1 fixed** (no fabricated CPU path remains) |
| Warnings (F2–F9) | **8/8 fixed** (including original CI cache-UID failure mode) |
| Suggestions (S1–S7) | **7/7 fixed** |
| New findings | **0 Critical, 0 Warning, 4 Suggestion, 1 Info** |
| Unrelated files / WIP commits | None (`frontend/`, `packages/`, `apps/`, `hosts/`, `tools/`, `.github/`, `Dockerfile` untouched; 6 clean Conventional Commits) |

All previous blockers are resolved with focused, fail-closed implementations and meaningful tests. Residual items are minor polish notes and a single live-host validation check for a real delegated cgroup v2 (unavailable inside this container).

## Per-Finding Status (F1–F9, S1–S7)

| ID | Prior Severity | Status | File:Line Evidence | Verification Notes |
|---|---|---|---|---|
| F1 | Critical | **Fixed** | `bench/metrics.blood:700-835`, `bench/scenarios.blood:643-799`, `bench/tests/metrics_tests.blood:246-304`, `bench/README.md:239-256` | `validate_cgroup` rejects empty/relative/non-dir paths, canonicalizes via `Fs.resolve`, requires `/sys/fs/cgroup/` prefix (rejects root `/sys/fs/cgroup` and `/tmp/...`), requires `cgroup.controllers`/`cpu.stat`/`cgroup.procs`, rejects `harness_pid` and any target cgroup equal to or containing the harness cgroup. `run_idle_scenario` attaches `root_pid` to `<cgroup>/cgroup.procs` and verifies full tree membership **before and after** the measurement window before reading `usage_usec`; any failure yields `cpu_percent = null` (`unsupported`) with explicit reason. `0.0` is only possible after verified membership. Verified in Docker: empty `/tmp`, populated `/tmp`, and `/sys/fs/cgroup` all returned `available: false` and `cpu_percent: null`. README documents operator delegated cgroup v2 setup. |
| F2 | Warning | **Fixed** | `bench/transport.py:943-1153`, `bench/rpc.blood:393-432`, `bench/scenarios.blood:1071-1074`, `bench/tests/rpc_tests.blood:243-258`, `bench/README.md:221-225` | `pipeline()` measures `window_ns` inside the Python adapter from immediately before the first CALL frame `sendall` to the last terminal reply/discard/timeout/error event, excluding JSONL IPC, batch JSON encode/decode and ACK writes. `parse_pipeline_resp` fails closed (`error_class="protocol"`) if `window_ns` is missing or non-integer. Real smoke run measured `pipeline_window_ns=85604914` (`116.82 req/s` vs `90835532` / `110.09 req/s` in R1 for 5 waves of `~17 ms`). Self-test checks `0 < window_ns <= t_after - t_before` for both normal and timeout pipelines. |
| F3 | Warning | **Fixed** | `bench/rpc.blood:316-325`, `bench/tests/rpc_tests.blood:221-241` | `parse_call_sample_value` requires `"id"` to be present, an unsigned integer (`as_u64()` rejects bool/string), and equal to `expected_id`; otherwise returns `sample_err("protocol", ...)`. Unit tests cover missing, bool, string, and mismatched `id`. |
| F4 | Warning | **Fixed** | `justfile:533-582`, `bench/README.md:82-105` | Removed `chmod 0777`. Both `_bench-build` and `_bench` create caller-owned `cache_dir` (and `.blood/bin` / `bench/results`) and run Docker with `--user "${DEV_UID}:${DEV_GID}"`, `HOME=/home/dev`, `BLOOD_CACHE_DIR=/home/dev/.cache/blood`, mounting `${cache_dir}:/home/dev/.cache/blood` (matching `blood` wrapper at `justfile:31`). Also forwards `ZERODECK_PYTHON_HOST` and `ZERODECK_BENCH_ROOT`. Reproduced the original CI cache-ownership failure (`zddev` uid 1000 with root-owned cache -> `pkg: cache path "/home/dev/.cache/blood" is not usable: owned by another user`). Verified `just bench-smoke` as non-root `zddev` (`1000:1000`) in a clean clone (`/var/tmp/zd-bench-r2-clone`) with caller-owned cache: exit `0`, `.blood/bin/{zerodeck-bench,zerodeckd}` owned by `zddev:zddev` (`0755`), `bench/results` owned by `zddev:zddev` (`0755`), artifacts `0644`. |
| F5 | Warning | **Fixed** | `bench/transport.py:827-844`, `bench/transport.py:1066-1086`, `bench/transport.py:1813-1832` | Both `call()` and `pipeline()` inspect `id` on `WS_TYPE_DISCARD`; matching active/in-flight IDs are ACKed and immediately failed with `error_class="discard"`. Unrelated/stale discards remain ignored (timed-out discards ACKed). Self-test covers both `call()` (`test/discard_active`) and `pipeline()` (`test/pipe_discard_one`, sibling succeeds). |
| F6 | Warning | **Fixed** | `bench/report.blood:416-540`, `bench/tests/report_tests.blood:358-396`, `bench/tests/report_tests.blood:663-678` | `sanitize_sensitive_text` performs case-insensitive matching with optional horizontal whitespace around `:` for JSON keys (`"token"`, `"auth"`, `"api_key"`, `"secret"`, `"authorization"`), `X-Decky-Auth:`, `Authorization:`, `api_key=`, `secret=`, `token=`, and `auth=`. Negative tests cover spaced JSON, uppercase/lowercase headers, `Authorization: Bearer ...`, and end-to-end artifact redaction. |
| F7 | Warning | **Fixed** | `bench/lifecycle.blood:28-156`, `bench/lifecycle.blood:564-589`, `bench/rpc.blood:83-91`, `bench/report.blood:997-1005`, `bench/report.blood:1092-1122`, `bench/run.sh:5-14`, `bench/tests/lifecycle_tests.blood:653-700` | `resolve_bench_root()` resolves `ZERODECK_BENCH_ROOT`, then cwd ancestors, then `/proc/self/exe` (`argv[0]` fallback) ancestors. `run.sh` exports `ZERODECK_BENCH_ROOT` and `ZERODECK_BENCH_TRANSPORT` while preserving caller cwd so relative `--output` stays relative to the caller. Verified both `/workspace/bench/run.sh` and direct `/workspace/.blood/bin/zerodeck-bench` from `/tmp/cwd-{a,b}` with relative `--output` (both exit `0`, output created under caller cwd). |
| F8 | Warning | **Fixed** | `bench/scenarios.blood:351-358`, `bench/scenarios.blood:801-816`, `bench/tests/scenarios_tests.blood:219-226` | `run_idle_scenario` checks `proc_is_alive(root_pid.to_u32(), root_starttime)` after the window and calls `idle_daemon_exit_detail`; a dead daemon sets `status=.Error`, `error_class="daemon_exit"`, increments `error_counts`, and preserves `daemon_exit` as primary error even if `stop_target` also fails. Unit test covers both alive/dead branches of `idle_daemon_exit_detail`. |
| F9 | Warning | **Fixed** | `bench/lifecycle.blood:1132-1210`, `bench/lifecycle.blood:1244-1256`, `bench/tests/fake_daemon.py:6,56-68`, `bench/tests/lifecycle_tests.blood:514-559` | `kill_group_members(pgid)` enumerates `/proc`, sends `SIGKILL` to every live member of `pgid`, and polls up to 500 ms until none remain; called both in `finish_stop_without_live_leader` and when leader exits with `process_group_has_live(pgid) == true` (returning `graceful: false, forced: true`). `fake_daemon.py` adds `orphan-leader` mode leaving a live grandchild on SIGTERM exit `0`. Native test verifies `forced`, `!graceful`, `elapsed_ns < 1s`, empty group, and dead/gone grandchild. |
| S1 | Suggestion | **Fixed** | `bench/report.blood:20`, `bench/README.md:18-21`, `bench/tests/report_tests.blood:320` | `BENCH_NOTES` / `environment.json` `notes` explicitly records that startup measurement includes the readiness probe and transport adapter spawn/setup. Verified in real smoke output. |
| S2 | Suggestion | **Fixed** | `bench/rpc.blood:935-945`, `bench/rpc.blood:980-1085`, `bench/tests/rpc_tests.blood:260-268` | `probe_step_timeout(deadline_ns, max_ms)` caps steps 2–7 of `ready_probe` by the remaining monotonic deadline (floor 1 ms). Unit-tested. |
| S3 | Suggestion | **Fixed** | `bench/package.blood:3-6` | Doc comment now accurately reflects declared `caps` and `test_caps`. |
| S4 | Suggestion | **Fixed** | `bench/tests/fake_loader.py` (deleted), `bench/report.blood:405,1817`, `bench/tests/fake_daemon.py:6` | Deleted `fake_loader.py` (283 lines), removed unused `sample_cgroup_cpu`/`auth_token`/`force_kill_group`/`format_summary`/`make_echo_args_json`, removed duplicate `byte == 34u8`, fixed `gracefull` typo, and added trailing newline to `report.md` (verified `True`). |
| S5 | Suggestion | **Fixed** | `bench/transport.py:1414,1774,1813-1883` | Self-test expanded from 53 to **68 checks**, covering partial-frame retention across `WsTimeout`, active `DISCARD`, malformed JSON / missing result / bad id / wrong id in `pipeline()`, and missing/bool `id` / missing `result` in `REPLY`. |
| S6 | Suggestion | **Fixed** | `bench/cli.blood:101-106,186-189,212-218`, `bench/lifecycle.blood:666-699`, `bench/runner.blood:48-90`, `bench/tests/cli_tests.blood:108-114` | Tightened `--version` and `--list-targets` arg checks (verified exit `2` in Docker), added `python_host_env_dir` so explicit `ZERODECK_PYTHON_HOST` wins over repo discovery, and wrote sanitized partial reports when `execute()` returns `.Err`. |
| S7 | Suggestion | **Fixed** | `bench/transport.py:972-998`, `bench/transport.py:1835-1848` | On stream-level protocol errors in `pipeline()`, `fail_in_flight_protocol` sets `stream_protocol_error` and the main loop breaks without dispatching remaining queued requests on the desynced stream. Self-test covers all 4 protocol error routes. |

## Commands Executed & Results

Heavy Docker steps ran sequentially on the 2 vCPU host.

| Command | Outcome | Key Output |
|---|---|---|
| `git diff --stat 9e9bff4..9785b83 -- frontend/ packages/ apps/ hosts/ tools/ .github/ Dockerfile` | pass (empty) | Zero unrelated files modified |
| `git diff --check 9e9bff4..9785b83` | pass (exit 0) | `diff-check: ok` |
| `git grep` for removed helpers (`sample_cgroup_cpu`, `auth_token`, `force_kill_group`, `format_summary`, `fake_loader`, `make_echo_args_json`, `gracefull`) and `TODO`/`FIXME`/`XXX`/`HACK`/`placeholder`/`wip` | pass | Only docstring word `placeholder` (`bench/lifecycle.blood:11`) and `gracefully` in test names |
| `bash tools/check-graph.sh` | pass (exit 0) | `check-graph: ok (44 packages)` |
| `python3 tools/test-check-graph.py` | pass (exit 0) | All 13 policy tests passed |
| `bash tools/check-version.sh` | pass (exit 0) | `check-version: ok (0.1.7)` |
| `bash tools/check-license.sh` | pass (exit 0) | `check-license: ok (6 locked dependencies, licenses and origins verified)` |
| `python3 bench/transport.py --self-test` | pass (exit 0) | `transport self-test: ok (68 checks)` |
| `bash -n bench/run.sh` | pass (exit 0) | Clean syntax |
| `docker run --rm --user 0:0 ... zerodeck-blood-dev:0.0.24-verify` (`blood pkg fetch && blood check && blood test --engine native bench && blood build --release bench.main && blood build --release daemon.main`) | pass (exit 0, 1m07s) | `pkg: 6 verified dependencies`; `ok: check`; `ok listed=0 picked=70 executed=70 passed=70 failed=0 skipped=0 refused=0`; both release binaries built |
| Docker `--user 1000:1000` smoke run (no cgroup, `/out/smoke-nocg`) | pass (exit 0) | `startup` p50 `200.01 ms`; `idle` PSS `5956 KiB`, `cpu_percent=N/A` (`unsupported` with reason), `fd=7`; `rpc` ping p50 `10.17 ms`, echo p50 `16.67 ms`, pipeline echo p50 `16.98 ms`, `throughput_rps=116.82` (`pipeline_window_ns=85604914`, `10` ok / `0` err / `10` warmup); `notes` includes startup probe/adapter note; `report.md` ends with `\n`; `logs/` empty; `scratch/` removed; secret grep 0 hits |
| Docker `--user 1000:1000` fake/root cgroup tests (`ZERODECK_BENCH_CGROUP=/tmp/fake-cg-empty`, `/tmp/fake-cg-pop`, `/sys/fs/cgroup`) | pass (all exit 0) | All three reported `environment.json` `cgroup.available=false` and `cpu_percent=null` (`unsupported`) with explicit reason — never `0.0` (no real delegated cgroup v2 exists in this container) |
| Docker `--user 1000:1000` `cwd=/tmp/cwd-a` (`/workspace/bench/run.sh ... --output rel-runsh`) and `cwd=/tmp/cwd-b` (`/workspace/.blood/bin/zerodeck-bench ... --output rel-bin`) | pass (both exit 0) | Both succeeded and wrote results relative to caller cwd (`/tmp/cwd-a/rel-runsh/...`, `/tmp/cwd-b/rel-bin/...`) |
| CLI edge cases (`--version extra`, `run --profile quick --list-targets`, `run --list-targets --profile quick`, `--targets decky`, `--profile full`) | pass | All exited `2` |
| Invalid `ZERODECK_BENCH_ROOT=/tmp/does-not-exist` | pass | Exited `1` and wrote partial artifacts (`environment.json`, `results.json`, `report.md`, `logs/`) |
| Repro original CI failure mode (`su zddev`, `ZERODECK_BLOOD_CACHE=/var/tmp/zd-bench-r2-cache-root` owned by `0:0`, `just bench-smoke`) | reproduced (exit 1) | `pkg: cache path "/home/dev/.cache/blood" is not usable: owned by another user` |
| Clean clone `just bench-smoke` as non-root `zddev` (`1000:1000`) with caller-owned cache (`/var/tmp/zd-bench-r2-cache-zddev`) in `zerodeck-blood-dev:0.0.24` | pass (exit 0, 1m40s) | Built `.blood/bin/{zerodeck-bench,zerodeckd}` (`zddev:zddev`, `0755`); `bench/results` (`zddev:zddev`, `0755`, no `0777`); artifacts `zddev:zddev` `0644`; `throughput_rps=117.77`; `cpu_percent=N/A` |

*(Note: an attempted second Python read of `/var/tmp/zd-bench-r2-clone/bench/results/.../environment.json` ran after cleanup had removed the temp clone, so JSON/Markdown field-level inspection cited above is from `/tmp/zd-bench-r2-out/smoke-nocg/*`, `smoke-fakecg-*`, and `smoke-rootcg`; ownership, modes and stdout summary are directly from the clean-clone `just bench-smoke` run.)*

## New Findings

| ID | Severity | File:Line | Finding | Evidence | Suggested Fix |
|---|---|---|---|---|---|
| N1 | Suggestion | `justfile:574` | Container `_bench` passes `--user "${DEV_UID}:${DEV_GID}"`; if invoked as host `root` (`DEV_UID=0`), it runs as root inside Docker (unlike native mode, which refuses root, and old `_bench`, which hardcoded `--user dev`). | `justfile:559-563,574`; `bench/README.md:97` states "the run step is never root". | Document that container mode assumes a non-root invoking user (matching CI and the `blood` wrapper), or reject `DEV_UID=0` in `_bench`. |
| N2 | Suggestion | `bench/tests/metrics_tests.blood:291` | Test discards `attach_pid_to_cgroup`'s `Result` (`let _ignored = ...`) before asserting `cgroup_contains_pid`. | `bench/tests/metrics_tests.blood:291-295`. | Assert `attach_pid_to_cgroup(...) is .Ok { .. }` explicitly. |
| N3 | Suggestion | `bench/run.sh:12-14` | Minor 2-space indent inside `if` block (rest of script uses 4 spaces). | `bench/run.sh:11-14`. | Indent lines 12–14 with 4 spaces. |
| N4 | Suggestion | `bench/runner.blood:59-68` | Partial-result path on `execute()` error sets `attempt: 1u64` (vs `0u64` in scenario runners) and duplicates `selected_scenarios` matching. | `bench/runner.blood:59-68`. | Reuse `selected_scenarios(checked.scenario)` and `attempt: 0u64`. |
| N5 | Info | `bench/metrics.blood:785-801` | `attach_pid_to_cgroup` could not be exercised against a real writable delegated cgroup v2 in this container (no delegated cgroup present). | Uses `std.sys.Fs.write`; any pseudo-file write failure fails closed to `cpu_percent = N/A` (`cgroup_attach`), never `0.0`. | Smoke-test once on a host with a real delegated cgroup v2 (e.g., `systemd-run --user --scope -p Delegate=yes`). |

## Residual Risks

- **Real delegated cgroup v2 write path (N5):** Because no delegated cgroup v2 is available inside the verification container, `attach_pid_to_cgroup` (`std.sys.Fs.write` to `<cgroup>/cgroup.procs`) was verified only against unit/rejection paths and fake `/tmp` directories. Failure is safe (fails closed to `cpu_percent = N/A`), but one manual run on a delegated cgroup v2 host is recommended before relying on CPU numbers in a comparative campaign.
- **Root-invoked `just bench` (N1):** On developer hosts where `just` is run as `root`, `_bench` would execute the daemon as UID 0 and plugin workers would refuse to load; CI and normal developer shells run non-root.
