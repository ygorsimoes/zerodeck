# ZeroDeck Benchmark Suite v1 — Round-3 Integration Re-Review (PR #140 over PR #141)

> **Verdict: GO**
>
> - **Compared range:** `feat/dx-contributor` (`36a9477`) → `feat/bench` (`8f5957b`, merge of `36a9477` into `e9c1d9b`)
> - **Review branch:** `review/bench-v1-r3` (branched from `8f5957b`, not pushed)
> - **Prior verdicts:** Bench R2 **GO** (`notes/bench-deep-review-r2.md` on `9785b83`); DX R2 **GO** (`notes/dx-deep-review-r2.md` on `22cbb7b`)
> - **Findings:** **0 Critical, 0 Warning, 3 Suggestion, 2 Info**
> - **Tests executed:** **379/379** native Blood tests (`apps/policy` 24/24, `apps/release` 56/56, `apps/daemon` 95/95, `apps/cli` 46/46, `apps/controller` 57/57, `apps/installer` 27/27, `apps/signer` 4/4, `bench` 70/70) + `transport.py --self-test` (68 checks) + `test-check-symbol-floor.py` (14/14) + `dev-options.sh` + non-root `just bench-smoke` + `scripts/dev.sh check --native`

The stacked merge `8f5957b` cleanly preserves both PR #141 (DX Blood policy/release tooling, `dev.sh`, CI, docs) and PR #140 (`bench` v1), ports every bench admission rule 1:1 into `apps/policy` and `apps/release`, keeps `bench` excluded from shipped images and release archives, and passes all executed checks.

## Integration Checklist Results

| # | Area | Status | Evidence |
|---|---|---|---|
| 1 | **Conflict resolution integrity** | **PASS** | `git diff feat/dx-contributor..HEAD --stat` lists 42 files (`+13340/-16`); outside `bench/**` and `notes/**`, only 12 files changed (`+262/-16`): `.github/workflows/ci.yml`, `AGENTS.md`, `Dockerfile`, `apps/policy/{graph,graph_tests}.blood`, `apps/release/{help,sync,version,version_tests}.blood`, `docs/architecture/overview.md`, `justfile`, and `workspace.blood`. Dropped DX-superseded scripts (`tools/check-graph.sh`, `tools/gen-version.sh`, `tools/test-check-graph.py`) were **not** re-added (`tools/` contains only `blood/`, `check-symbol-floor.sh`, `check-sysroot-sync.sh`, `dto-gen/`, `test-check-symbol-floor.py`, `test-harness.py`). |
| 2a | **Bench admission in `apps/policy` (membership & count)** | **PASS** | `workspace.blood:4` and `apps/policy/graph.blood:393` add `"bench"` to workspace members. `g_check_root` (`apps/policy/graph.blood:1246-1269`) requires `bench/package.blood`. `zerodeck-policy graph` reports `check-graph: ok (45 packages)`. |
| 2b | **Bench source & C-shim scanners** | **PASS** | `apps/policy/graph.blood:948,1021` recursively scan `bench/**` for `.blood` and `.c` files via `g_collect_files`. Covered by `apps/policy/graph_tests.blood:360-394` (`std.crypto`, `http.Tls`, `bench/evil.c`, `extern service`) and confirmed empirically on a temp copy with `bench/tests/neg_crypto.blood`. |
| 2c | **Minimal ceilings & no relaxed rules** | **PASS** | `git diff feat/dx-contributor..HEAD -- apps/policy/graph.blood` touches only `bench` entries and `workspace_members`: `deps: ["contracts"]`, `caps: ["Stdio", "Process", "Env", "Fs", "Clock"]`, `test_caps: ["Env", "Fs", "Process", "Clock"]`, no FFI/crypto/TLS. Matches `bench/package.blood:11-15` exactly. No other package's rule was modified or relaxed. All 20 prior `apps/policy` tests plus 4 new bench admission tests pass (**24/24**). |
| 2d | **Release version check & sync** | **PASS** | `apps/release/sync.blood:663,799` add `"bench"` to both `check_versions_all` and `sync_versions` via recursive `collect_package_manifests_rel`; `apps/release/help.blood:16-17` documents `bench/`; `apps/release/version_tests.blood:258,288,346,362` test sync and mismatch detection. Python cross-check confirmed all 45 `package.blood` manifests match `VERSION=0.1.7`. Negative temp-copy test rejected `0.0.1`, synced back to `0.1.7`, passed `versions check`, and was byte-identical on second `sync`. |
| 2e | **Excluded from shipped artifacts** | **PASS** | `Dockerfile:233` adds `COPY bench/ bench/` only inside `blood-builder` (needed because `workspace.blood` lists `"bench"` for `blood pkg fetch`); `bench.main` is never built in `Dockerfile`, and `runtime` (`Dockerfile:288-294`) copies only the 5 shipped binaries, Python host, and frontend dist. `git grep bench apps/release/` matches only `help.blood`, `sync.blood`, and `version_tests.blood`. `CURRENT_MANUAL_DOCS` (`apps/release/archive.blood:24-44`) and `deploy/` have no `bench` entries. `package.lock` / `package-licenses.json` are unchanged. |
| 3 | **`justfile` & CI composition** | **PASS** | `justfile:405-412` keeps `bench` and `bench-smoke` (aligned to `[group('release')]` beside `perf`/`perf-workload`). `_bench-build` (`justfile:522-526`) reuses the shared `blood` wrapper (`--user "${DEV_UID}:${DEV_GID}"`, caller-owned cache). `_bench` (`justfile:529-556`) refuses root in native mode and mirrors the wrapper's UID/cache mounts in Docker. `.github/workflows/ci.yml:52-53` runs `just bench-smoke` inside the existing `blood` job (no thresholds); `just dev-smoke` remains in `python` (`ci.yml:116-117`); required job IDs (`blood`, `infra`, `python`, `frontend`, `docker`) are unchanged. |
| 4 | **Docs coherence** | **PASS** | `docs/architecture/overview.md:4-5` updates workspace count to **45 members** (eight apps, 35 packages, `tools/dto-gen`, and non-shipped `bench`). `AGENTS.md:13,26,29` documents `bench`. `bench/README.md:84-99,329-346` references the shared `blood` wrapper, `just check-policy`, `zerodeck-policy graph|license`, and `zerodeck-release versions check|sync`. Zero stale `44 package`/`44 member` claims or dead script calls remain outside historical `notes/`, `apps/policy/*.blood` port docstrings, and `docs/guides/development.md:190` (which records their removal). `just docs-links` passes. |
| 5 | **WIP / hygiene check** | **PASS** | Zero `TODO`/`FIXME`/`XXX`/`HACK`/`WIP` hits across all changed non-`notes/` files. `git diff --check feat/dx-contributor..HEAD` flags only pre-existing trailing two-space Markdown line breaks in `notes/bench-plan-audit-upstream.md:3-4` (see S1). |

## Commands Executed & Outcomes

Heavy Docker commands ran sequentially on the 2 vCPU host. Blood verification containers mounted the checkout at `/zd-bench-r3` to avoid cache collisions.

| Command | Outcome | Key Output |
|---|---|---|
| `git diff feat/dx-contributor..HEAD --stat` / `--stat -- ':!bench' ':!notes'` | pass | 42 files (`+13340/-16`); 12 non-bench/non-notes files (`+262/-16`) |
| `git diff 36a9477..e9c1d9b -- tools/check-graph.sh tools/gen-version.sh tools/test-check-graph.py` | pass | Confirmed 1:1 port of every bench rule/test into `apps/policy` and `apps/release` |
| `git diff --check feat/dx-contributor..HEAD` | exit 2 | Only `notes/bench-plan-audit-upstream.md:3-4` trailing whitespace (pre-existing) |
| `git grep` for dead script names, `44` counts, `bench` in `apps/release`/`apps/policy`/`.github`/`deploy`, and `TODO`/`FIXME`/`XXX`/`HACK`/`WIP` | pass | No dead references, no stale 44-member counts, no placeholders |
| Python manifest version sweep across all 45 `package.blood` files | pass (exit 0) | `VERSION=0.1.7, manifests=45, mismatches=[]` |
| `bash -n bench/run.sh scripts/dev.sh` | pass (exit 0) | `bash -n ok` |
| `bash scripts/tests/dev-options.sh` | pass (exit 0) | `dev-options: PASS` |
| `python3 bench/transport.py --self-test` | pass (exit 0) | `transport self-test: ok (68 checks)` |
| `python3 tools/test-check-symbol-floor.py` | pass (exit 0) | `test-check-symbol-floor: ok (14/14)` |
| `just docs-links` | pass (exit 0) | `documentation links ok: /workspace` |
| `just lint-infra` | pass (exit 0) | Toolchain pins synced, `check-sysroot-sync: ok`, `docker compose config`, `actionlint` clean, `zizmor` 0 findings, `hadolint` info-only |
| `just check-policy` | pass (exit 0) | `check-graph: ok (45 packages)`, `check-license: ok (6 locked dependencies, licenses and origins verified)`, `check-version: ok (0.1.7)`, symbol-floor `14/14`, badge ok |
| `zerodeck-blood-dev:0.0.24-verify` (`--user 0:0`): `blood pkg fetch && blood check`, build `policy.main`/`release.main`, `graph`, `license`, `versions check` | pass (exit 0) | `ok: check`; `check-graph: ok (45 packages)`; `check-license: ok (6 locked dependencies...)`; `check-version: ok (0.1.7)` |
| Negative temp-copy proof (`zerodeck-policy graph --root "$tmp"`): `std.crypto` in `bench/tests/neg_crypto.blood` | pass (rejected) | `bench/tests/neg_crypto.blood:2 references std.crypto` (1 problem) |
| Negative temp-copy proof (`zerodeck-policy graph --root "$tmp"`): forbidden dep `http` in `bench/package.blood` | pass (rejected) | 4 problems (`outside the AGENTS.md §2/§4 allowed dependencies`, `pkg/http` restriction, transitive crypto, `blood map` error) |
| Negative temp-copy proof (`zerodeck-release versions check\|sync "$tmp"`): `bench/package.blood` set to `0.0.1` | pass | Rejected mismatch, `sync` restored `0.1.7`, `check` ok, second `sync` byte-identical (`93f980ff3e9032eb98be7e3399a45a61eb7dcbf7fcfc4ca824570078055a227a`) |
| `./scripts/dev.sh check --native --home /tmp/r3-dev-home` (in `zerodeck-blood-dev:0.0.24-verify`) | pass (exit 0) | `check-graph: ok (45 packages)`, `check-license: ok`, `check-version: ok (0.1.7)`, `dev: check passed (native).` |
| `blood test --engine native apps/policy apps/release apps/daemon apps/cli apps/controller apps/installer apps/signer bench` (in `zerodeck-blood-dev:0.0.24-verify`) | pass (exit 0, 2m15s) | **379/379**: `apps/policy` **24/24**, `apps/release` **56/56**, `apps/daemon` **95/95**, `apps/cli` **46/46**, `apps/controller` **57/57**, `apps/installer` **27/27**, `apps/signer` **4/4**, `bench` **70/70** |
| Clean clone `just bench-smoke` as non-root `zddev` (`1000:1000`, caller-owned `ZERODECK_BLOOD_CACHE`) | pass (exit 0, 1m44s) | Built `.blood/bin/{zerodeck-bench,zerodeckd}` (`zddev:zddev`, `0755`); `bench/results` (`zddev:zddev`, `0755`); artifacts `0644`; `startup` p50 `235.06 ms` / p95 `242.74 ms`; `idle` PSS `6310 KiB`, `cpu_percent=N/A` (`cgroup.available=false` with reason), `fd=7`; `rpc` ping p50 `10.27 ms`, echo p50 `16.87 ms`, pipeline echo p50 `17.01 ms`, `throughput_rps=116.23` (`10` ok / `0` err / `10` warmup); `notes` includes startup probe/adapter note; `report.md` ends with `\n`; secret scan `0 hits` |

## Findings

| Severity | File:Line | Finding | Evidence | Fix |
|---|---|---|---|---|
| Suggestion | `notes/bench-plan-audit-upstream.md:3-4` | Pre-existing trailing two-space Markdown hard line breaks cause `git diff --check feat/dx-contributor..HEAD` to exit `2`. | `git diff --check` output flagged only lines 3 and 4 of that historical audit note. | Trim trailing spaces or use blank lines / paragraph breaks if clean `git diff --check` is desired. |
| Suggestion | `justfile:405,410` | `bench` and `bench-smoke` are placed in `[group('release')]` (aligned with DX's rename of `runtime` → `release` for `perf`/`perf-workload`), even though `bench` is a non-shipped development package. | `justfile:395-412`; `AGENTS.md:29`. | Optional: move `bench`/`bench-smoke` to `[group('dev')]` to emphasize non-shipped status, or leave grouped with `perf`. |
| Suggestion | `justfile:549` | Carried over from R2 (N1): container `_bench` passes `--user "${DEV_UID}:${DEV_GID}"`; if invoked as host `root`, the container runs as UID 0 (whereas native mode refuses root). | `justfile:535-538,549`; verified as non-root `zddev` (`1000:1000`) in this review. | Document non-root caller requirement or reject `DEV_UID=0` in `_bench`. |
| Info | `bench/metrics.blood:785-801` | Carried over from R2 (N5): real writable delegated cgroup v2 write path is unexercised inside containers. | `just bench-smoke` safely reported `cgroup.available: false` and `cpu_percent = N/A` (`no validated dedicated cgroup`). | Perform one manual smoke run on a host with a real delegated cgroup v2 before relying on CPU figures in comparisons. |
| Info | `Dockerfile:233`, `apps/policy/graph.blood:948,1021`, `apps/release/sync.blood:663,799` | Confirmed `bench/` is copied only into `blood-builder` (not `runtime`), `g_collect_files` recurses into `bench/tests/`, and `collect_package_manifests_rel` recurses into `bench/`. | Inspected source and confirmed via negative temp-copy tests (`bench/tests/neg_crypto.blood`, `bench/package.blood` version mismatch). | None required. |

## Residual Notes on Stacking Order

- **Merge order:** Merge **PR #141 (`feat/dx-contributor` @ `36a9477`) into `main` first**, then retarget **PR #140 (`feat/bench` @ `8f5957b`)** to `main` (or rebase/squash if repo policy requires linear history). Merging #140 ahead of #141 would drag in the entire DX change set under the bench PR.
- **Post-merge check:** Because `just bench-smoke` runs in the `blood` CI job and `just dev-smoke` runs in `python`, no branch-protection job IDs need updating when either PR lands.
- **Not executed in this round:** Full `zerodeck-release package` archive build and runtime Docker image rebuild (unchanged by `bench` — `Dockerfile` `runtime` stage and `CURRENT_MANUAL_DOCS` match `feat/dx-contributor`), `scripts/dev.sh` `--docker` branch (nested DinD), and delegated cgroup v2 CPU write path.
