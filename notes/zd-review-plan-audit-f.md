# ZeroDeck — Plan Audit F: Scope, Methodology, and Single-PR Feasibility of the 2026-12-27 Review

**Date:** 2026-12-27 · **Target snapshot:** `main` at `95d8508` (`feat(bench): add v1 benchmark suite for ZeroDeck (#140)`)  
**Reviewed document:** `/root/orca/state/specs/zd-review-2026-12-27-plan.md` (361 lines, pt-BR, findings `F01`–`F38`, §§1–12)  
**Audit role:** Read-only plan, scope, product/architecture, and methodology review (companion to Auditor E's code/toolchain verification).

> **Bottom line:** The 2026-12-27 review is mostly level-headed in its *strategy* (stabilize before expanding, do not rewrite, keep the native single-daemon architecture, keep honest benchmarks), but it contradicts the maintainer's new request to ship "everything in one single PR." Roughly half of its 38 findings are either unshippable inside a code PR (physical Steam Deck QA, real plugin corpus, signed alpha release, hardware benchmark campaign) or actively harmful to bundle with P0 correctness fixes (monolith split, event-driven reactor rewrite, systemd hardening, privilege split). The right move is **one tightly scoped stabilization PR covering 8 `now-in-code`, 8 `now-partial`, and 3 `docs/tooling-only-now` items (19 active, 19 deferred)** executed in **5 sequential internal waves (≤2 concurrent agents per wave)**, with an explicit Deferred Register pasted into the PR body.

---

## 1. Verdict per Section of the Review

| Section | Verdict | Assessment |
|---|---|---|
| **§1 Executive summary** | `sound` | Accurate high-level diagnosis: architecture maturity exceeds distribution and hardware-verification maturity, and the "stabilize before expanding" call is right. Minor precision gap: `apps/daemon` actually has **17** production `.blood` files (**14,712** lines) plus `package.blood` (27 lines) — 18 non-test files total — and 15 `*_tests.blood` files (**9,710** lines). |
| **§2 Keep list** | `sound` | Every preserved decision matches `AGENTS.md`, `docs/architecture/overview.md`, and `docs/architecture/threat-model.md`. Good explicit defense of Blood, `caps: []` purity, external workers, `SafePath`, Ed25519 + monotonic trust, independent recovery, externalized React, and honest benchmarks. |
| **§3 Findings method & classification (`F01`–`F12`)** | `needs change` | Separating `Confirmado` / `Risco` / `Melhoria` and disclaiming that priorities are the reviewer's judgment is good hygiene, but `Confirmado` merges three very different evidence strengths (live CI log failure, isolated Python reproduction, and static code reading) without warning readers how easily static claims get misread as reproduced bugs. See §4 for finding-by-finding grading. |
| **§4 Architecture (`F13`–`F17`)** | `over-scoped` | The structural diagnosis of `CallCoordinator` bloat (`apps/daemon/dispatch.blood:361-455`) and daemon hotspots is fair, and the suggested module layout is sensible as a *long-term* target. However, putting `F13`, `F14`, and `F17` at `P1` mixes speculative/high-churn refactors with immediate P0 correctness fixes, and `F14` (event-driven reactor) precedes the full baseline needed to justify it. |
| **§5 Security & ops (`F18`–`F23`)** | `over-scoped` | Good separation of real gaps from out-of-scope threats, especially acknowledging that UID drop is not a sandbox. Over-scoped for a single PR: `F18` needs a managed-mode guard (not a blind ban that breaks container `0.0.0.0` binding), while `F19`–`F23` span systemd compatibility testing, a separate ADR-0009 privilege-split release, backend sandboxing, ENOSPC/power-loss campaigns, and supply-chain drills. |
| **§6 Compatibility, UI & product (`F24`–`F28`)** | `needs change` | Correctly grounds support claims in `compatibility-matrix.md` and `qam-qa.md`, and avoids overclaiming universal Decky compatibility. Two misses: `F27` writes as if versioned `doctor --json` does not exist (it already does in `apps/controller/doctor.blood:121-165` and `apps/cli/render.blood:343`, missing only `schema_version` and an explicit redacted-export command), and `F24`/`F25`/`F28` cannot be closed by code inside a PR. |
| **§7 Performance (`F29`–`F33`)** | `sound` | Respects `bench/README.md` honest-metrics discipline (explicitly distinguishes PSS from RSS, notes `n=2` small-sample quantiles, refuses to treat CI smoke as device performance, and keeps `deploy/perf` intact until V2 exists). Minor scoping note: `F31` (artifact upload) is cheap now, while `F29`, `F30`, `F32`, and `F33` must wait for operator-provided targets and real hardware. |
| **§8 Toolchain, CI, maintenance & observability (`F34`–`F38`)** | `needs change` | Solid observations on Blood pre-1.0 pinning, skip classification, cheap counters, and first-release validation. Missed the `VERSION` (`0.1.7`) vs historical pre-Blood tag (`v0.1.8-beta.1`, `v0.1.8-beta.2`, `qualification-allowlist.json` `v0.1.8`) trap that directly affects `F38`, and treated `notes/` hygiene (`F36`) without noting `docs-links` scans `notes/` (only `docs/superpowers/` is ignored). |
| **§9 Roadmap** | `needs change` | The 5-wave sequencing is directionally reasonable, **but it directly contradicts the maintainer's request for a single PR**: §9 literally instructs *"do not mix architecture/release/security changes in the same big PR"* and splits work into waves 0–4 across focused PRs. Also, the ordering puts `F24`/`F38` (alpha qualification) in Wave 1 before `F05`/`F09`/`F12` (bounded WS memory, reactor blocking, hung-worker saturation) in Wave 2, which is defensible only if alpha explicitly documents those as known limits. |
| **§10 Release criteria** | `sound` | Clean separation of Alpha, Public Beta, and Stable gates; refuses to equate code maturity or headless smoke with device readiness; preserves offline rollback and honest QAM disclosure. |
| **§11 What not to do now** | `sound` | Strong, disciplined guardrails (no rewrite in Rust/Zig/Go, no embedding JS/Python in Blood, no microservices/SQLite/gRPC/Redis/Prometheus, no bypassing signatures or `SafePath`, no hardware gate on ordinary PRs). |
| **§12 Conclusion** | `sound` | Concise and well-calibrated product thesis. |

### The Core Self-Contradiction: 5 Waves vs "Everything in One Single PR"

The review itself warns against bundling architecture, release, and security work into one large PR (§9: *"não misturar mudança de arquitetura/release/security no mesmo PR grande"*). What **can** honestly coexist in one reviewable PR is **Wave 0 correctness fixes plus the smallest safe runtime/tooling hardening slices** that touch isolated code or share the same test harnesses (`F01`–`F12` bounded slices, `F18` managed-mode bind check, `F22` targeted failpoints, `F28` doc honesty, `F31` bench artifact upload, `F34` Blood upgrade discipline note, `F35` skip classification, `F37` minimal failure counters).

What **must be explicitly excluded** from that PR:
1. **Unshippable-in-PR items** — physical Steam Deck QA (`F24`), real third-party plugin corpus (`F25`), publication-grade hardware benchmark campaign (`F30`), publishing the first signed Blood alpha (`F38`), operator-supplied Decky/Decky-Rust artifacts (`F29`), and supply-chain drills/SBOM (`F23`).
2. **High-churn structural/architecture work** — splitting `CallCoordinator` / `apps/daemon` (`F13`), event-driven reactor rewrite (`F14`), speculative allocation/index optimization (`F15`), codec expansion (`F16`), startup/readiness contract split (`F17`), Steam bridge refactor (`F26`), `deploy/perf` unification (`F32`), and `justfile`/`notes/` reorganization (`F36`).
3. **High-risk privilege/OS/product shifts** — systemd hardening (`F19`), ADR-0009 privilege split (`F20`), backend sandboxing (`F21`), QAM UI redesign & `doctor` schema rework (`F27`), and premature latency targets (`F33`).

---

## 2. Scope Matrix for One Single PR (All 38 Findings)

Categories:
- **`now-in-code`** — Complete, focused runtime/host/frontend fix (with regression tests) inside this PR.
- **`now-partial`** — Narrow, safe slice lands in this PR; remaining scope is explicitly deferred to the Deferred Register.
- **`docs/tooling-only-now`** — Docs, runbook, checklist, or CI workflow/artifact config only; no runtime behavior change.
- **`defer`** — Excluded from this PR and listed in the PR body's Deferred Register with its unblock condition.

| ID | Review Pri | Scope | What lands now / why deferred |
|---|---|---|---|
| **F01** | P0 | `now-partial` | Fix `justfile` (`_fuzz-all`) and `.github/workflows/fuzz-nightly.yml` so both `archives` and `ws_session` actually execute (`executed > 0`), fail independently, and reject zero-test runs after verifying Blood `0.0.24` `--fuzz`/`--seeds` flags. Defer adding new fuzz invariants across URL/headers, DTOs, state/journal, CDP/WS, and DNS/TLS FFI to a follow-up fuzz-coverage PR. |
| **F02** | P0 | `now-in-code` | Fix `hosts/python/zerodeck_py_host/settings.py` with per-path locking, deletion-safe persistence (without breaking Decky's mutable `settings` dict contract), and diagnostic backup/refusal before overwriting corrupt JSON. Add deterministic multi-instance, thread, key-deletion, I/O-error, and corrupt-then-write unit tests. |
| **F03** | P0 | `now-in-code` | Update `uninstall_plugin_managed` and `lstat_optional` in `apps/daemon/plugin_runtime.blood` to distinguish `ENOENT` from real I/O errors, stop swallowing deletion failures via `remove_path_quiet`, avoid deleting unrelated journals, and report partial purge failure honestly. Add fault-injection tests confirming no false `true` response. |
| **F04** | P0 | `now-in-code` | Make `set_plugin_disabled` and `set_plugin_order_managed` (`apps/daemon/plugin_runtime.blood`) prepare → persist → commit so failed writes do not mutate effective state or revision; bound and surface `persist_settings_if_dirty` errors (`apps/daemon/main.blood:648-661`). Add failure-injection tests before `rename`/`fsync`. |
| **F05** | P1 | `now-partial` | Add an explicit queue cap on `WsDetachQueue` (`packages/runtime/gateway_http/ws_queue.blood`), enforce an active+detach WS connection ceiling, and expose rejection counters with a loopback stress test. Defer full process-wide cross-category RAII byte reservation (HTTP/tx/detach/replay/jobs) until soak profiling supplies grounded limits. |
| **F06** | P1 | `now-partial` | Add canonical plugin-name/directory reservation spanning the async install swap window (`apps/daemon/plugin_runtime.blood:3421-3470`) plus concurrent same-name/different-hint collision tests. Defer removing the test-only sync wrapper (`process_ws_message`, `async_install=false`) and converting all 11 `u8` phases to a typed enum until `F13`. |
| **F07** | P1 | `now-in-code` | Pass live wall-clock seconds (`std.time.wall_ns()`) into HTTP conditional request checks (`apps/daemon/main.blood:962`, `packages/runtime/gateway_http/gateway.blood:380-395`) while keeping monotonic `std.sys.Clock.now()` untouched for deadlines. Add injected-clock tests proving `304` works with valid IMS dates and rejects invalid future dates. |
| **F08** | P1 | `now-in-code` | Introduce `ExitReason` in `apps/daemon/main.blood:1030-1074` so fatal `server.step()` and `ws_loop.step_at()` errors log structurally and exit non-zero while clean `SIGTERM` continues exiting `0`. Add error-injection test coverage for fatal reactor exit. |
| **F09** | P1 | `now-partial` | Move `precompute_filepicker` (`apps/daemon/main.blood:174`) after call admission/replay and check `If-None-Match`/`If-Modified-Since` before reading up to 16 MiB asset payloads (`apps/daemon/assets.blood:104`, `gateway.blood:401`), preserving `SafePath` descriptor-relative opens. Defer pagination, I/O worker queues, and digest-based asset caches until throttled-I/O profiling justifies them. |
| **F10** | P1 | `now-in-code` | Change `InventorySync` (`frontend/src/inventory-sync.ts:98-144`) to maintain a promise chain per connection epoch so an unresolved pre-reconnect read cannot head-of-line block a new connection. Add a deterministic test with a never-resolving stale promise. |
| **F11** | P1 | `now-in-code` | Fix overstated comments in `frontend/src/decky/plugin-loader.ts:487-511` to distinguish top-level ESM evaluation from guarded factory execution, add a pending-import timeout diagnostic, and add a top-level side-effect regression test. Do not claim JS sandbox isolation in shared Steam context. |
| **F12** | P1 | `now-partial` | Surface hung-worker saturation using the existing `PluginWorker.in_flight_calls` counter (`apps/daemon/worker.blood:1985-2016`), mark workers degraded past a threshold, and add a hung-plugin vs healthy-plugin loopback test. Defer opt-in cooperative cancellation ABI and automatic restarts over ambiguous side effects to preserve ADR-0002. |
| **F13** | P1 | `defer` | Splitting `CallCoordinator` (`dispatch.blood:361-455`) and `plugin_runtime.blood` (3,748 LOC) touches nearly every daemon file edited by `F03`/`F04`/`F06`/`F09`/`F12` and destroys PR reviewability. Follow up as a dedicated behavior-preserving refactor PR with characterization tests first. |
| **F14** | P1 | `defer` | Replacing the 5 ms HTTP / 1 ms WS polling loop with a unified event-driven reactor risks starvation/wake-up regressions and `pkg/http` API churn without a baseline from `F30`. Revisit only after profiling idle wakeups and `p95` latency on real hardware. |
| **F15** | P2 | `defer` | Optimizing `Vec` clones and linear scans without profiling across 0/1/5/10/20 real plugins is premature; `CallCoordinator` already maintains O(1) secondary pending maps (`dispatch.blood:450-454`). Revisit with benchmark evidence from `F30`. |
| **F16** | P2 | `defer` | Expanding codegen codecs across daemon/admin/CLI touches stable wire paths with no correctness payoff in this PR. Existing 44 generated DTOs and Decky v1 wire compatibility remain untouched for now. |
| **F17** | P1 | `defer` | Separating `core_ready` vs `plugin_ready` changes `/readyz` and `Type=notify` startup semantics consumed by `exec-current`, updater qualification, and lifecycle tests, and 10-plugin UX has not been measured yet. Handle in its own PR once real-plugin fixtures exist. |
| **F18** | P1 | `now-in-code` | Reject non-loopback `SERVER_HOST`/`--host` in managed mode (`apps/daemon/config.blood`), while keeping an explicit dev/container opt-in so the runtime Docker container (`0.0.0.0` behind `127.0.0.1:1337:1337` per `wire-protocol.md:22`) continues passing CI. Add config validation tests. |
| **F19** | P1 | `defer` | Enabling systemd directives (`NoNewPrivileges`, `ProtectSystem`, `CapabilityBoundingSet`, `KillMode` changes) blindly risks breaking root plugins, updater transactions, and subprocess cleanup. Requires dedicated systemd/SteamOS test matrix with real workers and descendants. |
| **F20** | P2 | `defer` | ADR-0009 explicitly scopes rootless/privilege-split operation as a separate, lifecycle-gated release with a privileged helper and bidirectional rollback journal. Cannot be landed inside a stabilization PR. |
| **F21** | P2 | `defer` | Progressive backend sandboxing (`bubblewrap`/seccomp/namespaces) requires compatibility design against the real plugin corpus (`F25`) and explicit threat-model updates. Defer until alpha and plugin qualification land. |
| **F22** | P1 | `now-partial` | Add deterministic failpoint tests for the storage/settings/uninstall/journal boundaries modified in `F03`, `F04`, and `F06`. Defer ENOSPC/read-only/power-loss/suspend matrix testing and any opt-in pre-upgrade data snapshot (which also intersects ADR-0004). |
| **F23** | P2 | `defer` | Effective SBOM generation, compiler/sysroot/foreign-lib hash attestation, reproducible dual-build comparison, and key-rotation/revocation drills are release-security program work that cannot be completed in a bugfix PR. Leave a checklist pointer for the post-alpha security pass. |
| **F24** | P0 (claim) | `defer` | Physical QAM QA cannot be performed in a PR without a Steam Deck; `docs/architecture/qam-qa.md` (60 rows) already serves as the exact device checklist. This PR leaves the checklist intact and does **not** claim native QAM support. |
| **F25** | P1 | `defer` | Qualifying 5–10 real third-party plugins requires licensing hygiene, operator-supplied artifacts, and device/runtime runs outside CI. Compatibility status stays explicitly in `docs/architecture/compatibility-matrix.md` until a pilot corpus is assembled. |
| **F26** | P1 | `defer` | Refactoring `frontend/src/steam/*` and `qam/native/*` structural discovery before real Steam Deck / ESM findings (`F24`/`F25`) risks breaking the tested ADR-0021 adapter on guesswork. Wait for physical Steam client evidence. |
| **F27** | P2 | `defer` | `zerodeckctl doctor --json` already exists (`apps/controller/doctor.blood:121-165`, `apps/cli/render.blood:343`) and `cli_tests.blood:645` pins exact output. Wait to evolve `schema_version`, redacted export UX, and UI simplification until `F24`/`F25` inform real operator needs. |
| **F28** | P2 | `docs/tooling-only-now` | Live Decky → ZeroDeck migration validation requires real installs and is deferred. In this PR, only verify/keep `README.md` and `docs/guides/steamdeck.md` aligned on pre-release status, port `1337` conflict, single install route, and data preservation on uninstall. |
| **F29** | P1 | `defer` | Qualifying `decky` and `decky-rust` in `bench/targets.blood` requires operator-provided release artifacts, isolation specs, and licensing review per `bench/README.md`. Out of scope for a stabilization PR. |
| **F30** | P1 | `defer` | A publication-grade campaign (≥30 startups, ≥5 idle sessions, ≥1,000 RPCs, cgroup v2 CPU, 0/1/5/10/20 plugins) cannot run honestly on shared CI runners or without target hardware. Keep `bench` V1 `smoke`/`quick` unchanged. |
| **F31** | P1 | `docs/tooling-only-now` | Upload `bench/results/**` (including sanitized failure logs) as a CI artifact in `.github/workflows/ci.yml` (`blood` job) and print a short Markdown step summary. Enforce zero millisecond thresholds, matching `bench/README.md`. |
| **F32** | P2 | `defer` | `bench/README.md` explicitly defers removing or migrating `deploy/perf` until V2 covers its behaviors. Doing it now creates dual-tool churn with no user payoff. |
| **F33** | P2 | `defer` | Numeric latency targets (`<5 ms` ping, `<10 ms` echo) are premature hypotheses until `F30` measures a full baseline on real hardware. Record only as non-binding engineering hypotheses, never gates. |
| **F34** | P1 | `docs/tooling-only-now` | Record Blood `0.0.24` pre-1.0 upgrade discipline and active workaround list in contributor docs (keeping compiler upgrades isolated from functional PRs). Defer adding an unpinned canary workflow until upstream cadence justifies it. |
| **F35** | P1 | `now-partial` | Classify the 27 existing Blood test skips by cause (platform/root/feature) and add targeted regression tests for `F02`–`F04`, `F07`, `F08`, `F10`, and `F12`. Defer the full E2E/power-loss/disk-full matrix and eliminating every domain-only row. |
| **F36** | P2 | `defer` | Rewriting the 46 KB (1,062-line) `justfile` or reorganizing the 11 historical files (~408 KB) in `notes/` inside a correctness PR adds pure diff noise. Handle in a dedicated DX PR. |
| **F37** | P1 | `now-partial` | Add minimal structured failure counters/codes strictly for the paths changed in this PR (partial uninstall, settings persist failure, reactor `ExitReason`, WS detach rejection, hung-worker saturation) without adding a metrics server or port. Defer full cross-component correlation IDs (CEF/downloads/updates). |
| **F38** | P0 (claim) | `defer` | Cutting and publishing the first signed Blood alpha release requires `release-signing` secrets, resolving the `VERSION` `0.1.7` vs `v0.1.8-beta.*` tag situation, and running the release train from protected `main`. This PR can only leave a release-readiness checklist. |

### Category Counts (Exact)

| Category | Count | Findings |
|---|---:|---|
| `now-in-code` | **8** | `F02`, `F03`, `F04`, `F07`, `F08`, `F10`, `F11`, `F18` |
| `now-partial` | **8** | `F01`, `F05`, `F06`, `F09`, `F12`, `F22`, `F35`, `F37` |
| `docs/tooling-only-now` | **3** | `F28`, `F31`, `F34` |
| `defer` | **19** | `F13`, `F14`, `F15`, `F16`, `F17`, `F19`, `F20`, `F21`, `F23`, `F24`, `F25`, `F26`, `F27`, `F29`, `F30`, `F32`, `F33`, `F36`, `F38` |
| **Total** | **38** | All `F01`–`F38` accounted for |

### What This PR Leaves Behind for Unshippable Items

Even though these 8 items cannot honestly be marked "done" by a code PR, the PR still avoids leaving a vacuum:

| Item | Left in PR (verifiable now) | Remains a maintainer / device task |
|---|---|---|
| `F24` physical QAM QA | Existing 60-row checklist in `docs/architecture/qam-qa.md` intact; native QAM stays unannounced | Physical run on Steam Deck OLED/LCD recording SteamOS, Steam client build, and ZeroDeck SHA |
| `F25` real plugin corpus | Compatibility table conventions intact in `docs/architecture/compatibility-matrix.md` | Selecting 5–10 licensed real plugins, testing versions/digests, publishing Pass/Partial/Fail/Untested |
| `F30` full bench campaign | `F31` CI artifact upload for `smoke` runs; honest `N/A` policy preserved | Running `>=30` startups / `>=5` idle / `>=1,000` RPCs / cgroup v2 CPU / 0–20 plugins on real hardware |
| `F38` first signed alpha | Green P0 fixes + Deferred Register + release-readiness note (calling out `v0.1.8-beta.*`) | Dispatching `release.yml` from protected `main`, signing with `release-signing`, physical smoke |
| `F20` privilege split | ADR-0009 preserved intact; no unsafe `User=` unit rewrite | Designing helper root boundary, readable generation contract, and bidirectional rollback journal |
| `F21` backend sandbox | Threat-model residual risk remains accurate | Designing `bubblewrap`/seccomp profiles against real plugins from `F25` |
| `F23` supply-chain drills | Existing pin/license/attestation checks intact (`zerodeck-policy`, `zerodeck-release`) | SBOM generation, compiler/sysroot hashes, reproducible dual-build comparison, offline key-rotation drill |
| `F28` Decky migration | Accurate pre-release, port `1337`, and data-preservation wording in docs | Live Decky → ZeroDeck swap and return validation on a real device |

---

## 3. Over-Scoped / Underspecified Items & Reviewability Risk

### Quantitative Reviewability Risk

At `95d8508`, `apps/daemon/` contains **17 production `.blood` files totaling 14,712 lines** (plus `package.blood` at 27 lines, and 15 test files totaling **9,710 lines**). Five files account for **70% (10,285 / 14,712 lines)** of production daemon code:

| File | Lines | Touched by P0/P1 fixes (`now-*`) | Touched if `F13`–`F17` added |
|---|---:|---|---|
| `apps/daemon/plugin_runtime.blood` | 3,748 | `F03`, `F04`, `F06` | Massive split (`F13`) + phase enum (`F06`) |
| `apps/daemon/worker.blood` | 2,200 | `F12` (small guard) | Split into supervisor (`F13`) |
| `apps/daemon/admin_runtime.blood` | 1,839 | — | Codec churn (`F16`) + wiring (`F13`) |
| `apps/daemon/dispatch.blood` | 1,307 | — (or minor counter hook) | Full `CallCoordinator` breakup (`F13`) |
| `apps/daemon/main.blood` | 1,191 | `F04`, `F07`, `F08`, `F09`, `F18` | Reactor rewrite (`F14`) + startup split (`F17`) |

- **If you ship everything the review proposes in one PR (38 items):** dozens of files across `apps/daemon` (rewriting >10k lines), `packages/runtime/gateway_http`, `apps/controller`, `apps/cli`, `frontend`, `hosts/python`, `deploy/systemd`, `bench`, `.github/workflows`, `justfile`, and `docs/`. That is effectively **unreviewable**, breaks bisectability, mixes behavior changes with mechanical moves, and guarantees painful conflict loops across parallel agents.
- **With the recommended 19-item PR (8 `now-in-code`, 8 `now-partial`, 3 `docs/tooling-only-now`):** edits are surgical and localized to ~6 daemon production files (`config.blood`, `main.blood`, `plugin_runtime.blood`, `worker.blood`, `filepicker.blood`, `assets.blood`), 3 `gateway_http` files (`gateway.blood`, `ws_queue.blood`, `ws_loop.blood`), 1 Python file (`settings.py`), 2 frontend files (`inventory-sync.ts`, `plugin-loader.ts`), `justfile`, `fuzz-nightly.yml`, `ci.yml`, and targeted docs/tests. That is still a **large** PR (~1,000–2,000 net lines including tests), at the upper edge of what one reviewer can verify carefully — which is exactly why nothing structural should be added.

### Hard Boundaries on Specific Over-Scoped Items

| Item | Why bundling with P0 fixes is bad | Safe incremental slice now | Deferred beyond this PR |
|---|---|---|---|
| **F13** (split daemon monolith) | Refactors the exact 5 hotspot files (`plugin_runtime.blood`, `worker.blood`, `dispatch.blood`, `main.blood`, `admin_runtime.blood`) needed for `F03`/`F04`/`F06`/`F07`/`F08`/`F09`/`F12`. Reviewers cannot tell a bug fix from a move. | **None** in this PR (do not move files). | Follow-up PR: mechanical extraction of `CallCoordinator` state owners with characterization tests and zero behavior change. |
| **F14** (event-driven reactor) | Changes loop timing, polling, and `pkg/http` interactions globally without a full baseline; risks subtle wakeup/starvation bugs for HTTP, WS, CEF, DNS, and shutdown. | **None** in this PR. | Profile idle wakeups and RPC `p95` under `F30`, then design unified polling/adaptive ticks. |
| **F15** (reduce copies / linear scans) | Underspecified ("evaluate without inferring Blood clones deeply"); premature before profiling real plugin counts. | **None** in this PR. | Profile with 0/1/5/10/20 fixtures; add indexes/deadline queue only where measured. |
| **F16** (decouple codecs) | Touches stable DTOs, CLI, daemon, and admin code for maintainability with zero P0 urgency. | **None** in this PR. | Expand codegen only when new stable contracts appear; keep Decky v1 wire. |
| **F17** (startup / readiness split) | Alters `/readyz` and systemd `Type=notify` semantics relied on by `exec-current` and updater qualification. | **None** in this PR. | Design `core_ready` vs `plugin_ready` against a 10-plugin startup fixture. |
| **F19** (systemd hardening) | Untested `NoNewPrivileges`/`ProtectSystem`/`CapabilityBoundingSet`/`KillMode` edits can silently break root plugins, updater runs, or orphan cleanup. | **None** in this PR. | Dedicated systemd/SteamOS matrix testing root plugins, updater, and subprocess descendants. |
| **F26** (Steam bridge layer) | Reworks an already-tested ADR-0021 boundary without real Steam Deck / ESM data. | **None** in this PR. | Only modify in response to concrete `F24`/`F25` failures. |
| **F27 / F28** (UX, onboarding) | `F27` bundles UI redesign, error copy rewrites, and a versioned `doctor --json` + redacted export workflow (while `doctor --json` already exists!). `F28` requires real Decky installs to validate migration. | **`F28` docs check only**: verify `README.md` and `docs/guides/steamdeck.md` stay honest about pre-release, port `1337`, and uninstall preservation. | UI simplification, `doctor` schema versioning + redacted export, and live Decky → ZeroDeck migration test. |
| **F32** (unify `deploy/perf` and `bench`) | Explicitly deferred by `bench/README.md` until V2 covers `deploy/perf` behaviors; premature removal creates churn without parity. | **None** in this PR. | Revisit after `F29`/`F30` deliver bench V2. |
| **F36** (`notes/` and `justfile` cleanup) | `justfile` is 1,062 lines (46 KB) and `notes/` is 11 files (~408 KB); moving or rewriting them creates huge noisy diffs unrelated to correctness. | **None** in this PR (only ensure this new note passes `docs-links`). | Dedicated DX PR to split helper scripts and archive/index historical notes. |

---

## 4. What the Review Got Wrong or Missed (Product / Architecture)

### 4.1 Audit of `Confirmado` Claims (Actual Evidence Strength)

| Finding | Review label | Actual strength at `95d8508` | Nuance to preserve in the PR |
|---|---|---|---|
| **F01** | Confirmado por log | **Strong (log-verified)** | `justfile:1049-1061` and `fuzz-nightly.yml` clearly invoke `blood test --fuzz {{ seconds }}s {{ target }}`. Because the reviewer had no Blood binary, verify Blood `0.0.24`'s exact `--fuzz`/`--seeds` syntax before finalizing the recipe. |
| **F02** | Confirmado por reprodução | **Real bug, slightly overstated operational scope** | `hosts/python/zerodeck_py_host/settings.py:18-88` genuinely uses per-instance `threading.Lock()` and overwrites corrupt JSON on subsequent write (`test_runner.py:569` only checks preservation right after `read()`). However, reproduction used two separate Python instances; normal single-worker plugins usually keep one instance per file, and the mutable `mgr.settings` dict is public Decky API — any fix must track deletions without breaking direct dict writes. |
| **F03** | Confirmado por fluxo | **Static-verified (not dynamically reproduced)** | `plugin_runtime.blood:1579-1610` unambiguously calls `remove_path_quiet` on journal, backups, plugin tree, and optional data, then returns `.Ok("true")` unless `strip_plugin_from_settings` fails; `lstat_optional` (`234-239`) swallows every error as `.None`. Classify as a real code defect confirmed statically, and back the fix with an injected I/O failure test. |
| **F04** | Confirmado por fluxo | **Static-verified (not dynamically reproduced)** | `set_plugin_disabled` (`1450-1486`) and `set_plugin_order_managed` (`1489-1501`) mutate `coord.disabled_plugins`/`coord.plugin_order` before `persist_loader_settings`, and `persist_settings_if_dirty` (`main.blood:648-661`) ignores `.Err(_)`. Note that `inventory_revision`/`plugin_mutation_dirty` are *not* bumped on error, while `settings_json`/`settings_dirty` stay mutated. |
| **F07** | Confirmado por fluxo | **Stronger than hedged ("provavelmente")!** | Direct inspection proves this definitively: `main.blood:962` assigns `now_secs: .Some(std.sys.Clock.now() / 1_000_000_000u64)` once at startup. `std.sys.Clock.now()` is monotonic (used for deadlines in `main.blood:1041`, `plugin_reconcile.blood:478`), while `server.blood:1311` already calls `std.time.wall_ns()` every step for the `Date` header. Comparing civil `If-Modified-Since` (~`1.79e18` ns) against frozen monotonic uptime in `gateway.blood:390` causes `since.ns > now_s * 1e9` to return `false` every time. |
| **F08** | Confirmado estruturalmente | **Static-verified** | `main.blood:1030-1065` clearly maps `server.step()` errors to `keep_http = false` (exit `0`) and ignores `ws_loop.step_at()` errors via `if ... is .Ok(report)`. |
| **F09** | Confirmado estruturalmente | **Static-verified, latency unmeasured** | `main.blood:174` runs `precompute_filepicker` before `coord.handle_call_with`; `filepicker.blood:53-91` lists/`resolve`s/`stat`s every entry before filtering; `assets.blood:104` calls `opened.read_all(MAX_ASSET_BYTES)` before `gateway.blood:401` checks `is_not_modified`. |
| **F06** (nuance) | Risco | **Partially overstated "dual path" wording** | Live daemon (`main.blood:1071`) calls `process_ws_message_with_jobs` (`async_install = true`). The synchronous wrapper (`process_ws_message`, `async_install = false`) is called only by tests (`vertical_slice_tests.blood:329`, `wiring_tests.blood:309`), not live production traffic. The missing canonical-name reservation hypothesis across the async swap window remains worth testing and fixing. |
| **F27** (nuance) | Melhoria | **Under-credits existing implementation** | `zerodeckctl doctor --json` already exists (`apps/controller/doctor.blood:121-165`, `apps/cli/render.blood:343`) and is consumed by `dashboard.blood` and pinned by `cli_tests.blood:645`. What is actually missing is a `schema_version` field and an explicit redacted-export flow. |

### 4.2 Topics Missed by the Review That Matter for Alpha

1. **`VERSION` `0.1.7` vs higher historical pre-Blood tags (`v0.1.8-beta.1`, `v0.1.8-beta.2`, `qualification-allowlist.json` `v0.1.8`):** The review notes "`VERSION` 0.1.7 vs no published Blood release," but misses that the repo already contains tags `v0.1.1`–`v0.1.4`, `v0.1.8-beta.1`, and `v0.1.8-beta.2`, plus a `v0.1.8` entry in `deploy/update/qualification-allowlist.json` (`deploy/update/RELEASE.md:105-109`). For `F38`, the first Blood alpha must explicitly address SemVer ordering, channel selection, and downgrade/rollback behavior relative to those historical tags.
2. **Branch-protection required checks vs optional/preview checks:** `.github/workflows/ci.yml` keeps five required check IDs (`blood`, `infra`, `python`, `frontend`, `docker`). `lifecycle` is an extra requirement for preview publishing (not a required `main` check), and `privileged` and `website` are separate jobs. The review does not distinguish these when prescribing CI gates.
3. **Release-archive and repository `docs-links` rules:** `justfile:888` runs `zerodeck-release docs-links check . --require README.md --require docs/README.md --require docs/guides/steamdeck.md`, `deploy/update/tests/release.sh:134` checks the unpacked archive wrapper (`ARCHIVE-README.md.in` → `README.md` via `docker_package.blood:371`), and `apps/release/docs_links.blood:601` ignores `docs/superpowers/` — **not** `notes/`. Any doc added under `notes/` is scanned by `docs-links`.
4. **Existing ADR constraints touched by proposed changes:**
   - **ADR-0002** (`0002-bounded-plugin-calls.md`): timeouts bound the loader without retrying; timed-out Python calls keep running.
   - **ADR-0004** (`0004-backup-and-restore.md`): backups cover `settings/` and `data/`, *never* plugin code, and are not atomic against concurrent writers. `F22`'s pre-upgrade snapshot idea must clarify whether it reuses or supersedes ADR-0004.
   - **ADR-0009** (`0009-rootless-migration-requires-a-privileged-helper.md`): explicitly forbids converting `zerodeck.service` to `User=<host>` directly and makes `F20` a separate lifecycle-gated release.
   - **ADR-0021** (`0021-native-qam-adapter.md`): already defines the reversible adapter, `window.__zerodeckQamMode`, visible overlay fallback, and physical-Deck gate.
   - **ADR-0022** (`0022-qam-admin-authorization.md`): pins `ZERODECK_ADMIN_AUTH=cli-only`, single-slot plan + `admin-apply.env`, and `zerodeck-authorize` Polkit gate.

### 4.3 Ways Literal Implementation Could Regress Existing Guarantees

- **`F18` blind non-loopback rejection:** Breaks the runtime Docker container and CI smoke! `docs/architecture/wire-protocol.md:22` documents that the container binds `0.0.0.0` inside its namespace and relies on loopback-only port mapping (`127.0.0.1:1337:1337`). Gate the rejection on managed mode or an explicit opt-in flag/env var.
- **`F02` naive read-modify-write merge:** Resurrects deleted keys or drops direct mutations to `mgr.settings` before `commit()` (Decky API). Track mutations/deletions explicitly instead of blindly merging old disk JSON on top of current state.
- **`F09` altering `filepicker` wire shape:** Changing the response schema for pagination would break Decky v1 compatibility (`wire-protocol.md`). Keep pagination strictly additive/opt-in.
- **`F09` replacing descriptor-relative opens with `realpath`:** Any asset caching or early conditional-GET shortcut must still validate and read through `SafePath.open` (descriptor-relative `openat` + `O_NOFOLLOW`), never plain path resolution.
- **`F12` automatic restart/replay on saturation:** Retrying ambiguous calls violates ADR-0002. Mark degraded / reject new work; never replay side effects.
- **`F13` / `F14` / `F16` violating `zerodeck-policy graph`:** Pulling `pkg/http` outside `packages/runtime/gateway*`, enabling `allow_ffi` on `pkg/http`, touching `std.crypto` anywhere, leaking I/O into `caps: []` domain packages, or adding `contracts` to `apps/recover` breaks policy checks (`apps/policy/graph.blood`).
- **`F31` / `F33` adding millisecond CI thresholds:** Violates `bench/README.md` and `docs/architecture/performance-budget.md` honest-metrics policy on noisy shared runners.

---

## 5. Recommended Single-PR Structure

Execute the 19 active findings on **one branch** in **5 internal waves** with **≤2 concurrent agents per wave** (so parallel Blood builds do not thrash the VPS). Shared hotspot files (`apps/daemon/main.blood`, `apps/daemon/plugin_runtime.blood`, `justfile`, `.github/workflows/ci.yml`) are reconciled by **one integration worker** at the end of Wave 4 / in Wave 5.

### Internal Wave Plan

| Wave | Concurrency | Goal & Findings | Primary Files | Expected Test Evidence | Exit Criteria |
|---|---|---|---|---|---|
| **1 — Isolated non-daemon fixes** | 2 agents | **Agent A (`F02`):** Python `SettingsManager` locking, deletion-safe persistence, corrupt-file preservation.<br>**Agent B (`F10`, `F11`):** `InventorySync` per-epoch chains; `plugin-loader.ts` ESM top-level comments + timeout diagnostic. | `hosts/python/zerodeck_py_host/settings.py`, `hosts/python/tests/test_runner.py`; `frontend/src/inventory-sync.ts`, `frontend/src/decky/plugin-loader.ts`, frontend tests. | Python matrix / `unittest` (all 30+ existing + new race/corruption tests); `just check-frontend` (`biome`, `tsc`, `build`, `node --test`). | Both lanes green with zero daemon overlap. |
| **2 — Daemon state truth & reactor exit** | 2 agents | **Agent A (`F03`, `F04`, `F22` partial, `F37` partial):** Honest `uninstall_plugin_managed`, `ENOENT`-aware `lstat_optional`, prepare→persist→commit for `disable`/`order`, bounded `persist_settings_if_dirty`, minimal failure counters, failpoint tests.<br>**Agent B (`F07`, `F08`, `F18`):** Live `wall_ns()` for `If-Modified-Since`, `ExitReason` non-zero exit on fatal reactor error, managed-mode non-loopback bind guard (container opt-in preserved). | `apps/daemon/plugin_runtime.blood`, `apps/daemon/config.blood`, `apps/daemon/main.blood`, `packages/runtime/gateway_http/gateway.blood`, `server.blood`, daemon/gateway tests. | `blood test --engine native apps/daemon` + `packages/runtime/gateway_http`; injected-clock `304`, fatal-step exit code, non-loopback managed rejection, uninstall/settings I/O failure tests. | Core P0/P1 daemon correctness tests green. *(Integration note: both touch `main.blood` in disjoint regions; rebase/merge cleanly before Wave 3.)* |
| **3 — Resource bounds & I/O ordering** | 2 agents | **Agent A (`F05` partial, `F12` partial, `F37` partial):** `WsDetachQueue` cap + active+detach ceiling + rejection counters; hung-worker saturation tracking via `in_flight_calls` + degraded state.<br>**Agent B (`F06` partial, `F09` partial):** Canonical name reservation across async install swap + collision test; admit-before-`precompute_filepicker` + conditional-GET check before 16 MiB asset read. | `packages/runtime/gateway_http/ws_queue.blood`, `ws_loop.blood`, `apps/daemon/worker.blood`, `apps/daemon/plugin_runtime.blood`, `apps/daemon/filepicker.blood`, `apps/daemon/assets.blood`, `apps/daemon/main.blood`. | Loopback WS saturation stress test, hung-vs-healthy worker test, same-name/hint install collision test, 304 zero-read test, `SafePath` tests unchanged. | All bounded-resource and non-regression tests green. |
| **4 — Fuzz, CI artifacts, docs & skip audit** | 2 agents | **Agent A (`F01` partial, `F31`):** Fix `justfile` `_fuzz-all` & `fuzz-nightly.yml` (verified against Blood `0.0.24` CLI, independent targets, fail on 0 executed); add `bench/results/**` artifact upload + summary to `ci.yml` `blood` job (no thresholds).<br>**Agent B (`F28`, `F34`, `F35` partial):** Verify/tighten pre-release/port-1337/data-preservation docs, record Blood `0.0.24` upgrade discipline, classify all 27 Blood test skips with reasons. | `justfile`, `.github/workflows/fuzz-nightly.yml`, `.github/workflows/ci.yml`, `README.md`, `docs/guides/steamdeck.md`, `docs/` contributor/testing note. | `just lint-infra`; real fuzz smoke run showing `executed > 0` for both targets; `just docs-links`; `ci.yml` syntax/pin checks. | Fuzz runs non-zero tests; docs links pass; no ms thresholds added. |
| **5 — Single integration & full-gate pass** | 1 agent | Reconcile shared files (`main.blood`, `plugin_runtime.blood`, `justfile`, `ci.yml`), verify no stray pt-BR text, run full policy + test + build + runtime/lifecycle matrix, finalize PR body with Deferred Register. | Shared integration edits only (no new features). | `just check-policy`, `just check-blood`, `just check-python`, `just check-frontend`, `just lint-infra`, `just docs-links`, `just smoke` / `check-runtime`, `just test-privileged`, `just test-lifecycle`, `just test-recovery`, `just check-website`. | Full CI green on every job; Deferred Register attached; zero loosened tests. |

### Mergeability Checklist

The PR is mergeable only when **all** of the following hold:
- [ ] All CI jobs green: required checks (`blood`, `infra`, `python`, `frontend`, `docker`) **plus** `lifecycle`, `privileged`, and `website`.
- [ ] `zerodeck-policy graph`, `zerodeck-policy license`, and `zerodeck-release versions check` pass unchanged.
- [ ] `just docs-links` and archive docs-links self-test (`deploy/update/tests/release.sh`) pass intact.
- [ ] Fuzz campaign smoke (`archives` and `ws_session`) reports `executed > 0` for both targets (not `exit 2` / zero tests).
- [ ] No existing test weakened, skipped, or deleted; 27 pre-existing skips classified with explicit reasons.
- [ ] No pt-BR text in any tracked file (English-only repository docs/code/comments).
- [ ] No unrequested edits to `VERSION`, lockfiles, crypto/FFI allowlists, or `deploy/systemd/zerodeck.service`.
- [ ] Deferred Register below is pasted verbatim into the PR description.

### Deferred Register (Paste into PR Body)

- `F13` — deferred because splitting `CallCoordinator` and `plugin_runtime.blood` (3,748 LOC) touches the same hotspots as the P0 fixes and breaks PR reviewability; next step: dedicated behavior-preserving refactor PR with characterization tests first.
- `F14` — deferred because replacing the 5 ms HTTP / 1 ms WS polling loop risks wakeup/starvation regressions without measured baselines; next step: profile idle wakeups and RPC `p95` under `F30` before designing an event-driven poller.
- `F15` — deferred because clone/scan optimization lacks profiling data across realistic plugin counts (`CallCoordinator` already has O(1) pending maps); next step: profile 0/1/5/10/20 fixtures in `F30`.
- `F16` — deferred because expanding generated codecs across daemon/admin/CLI adds churn without P0 payoff; next step: migrate opportunistically as new stable contracts are added while preserving Decky v1 wire.
- `F17` — deferred because separating `core_ready` and `plugin_ready` changes `/readyz` and systemd `Type=notify` semantics consumed by `exec-current` and updater qualification; next step: design and test against a 10-plugin startup fixture.
- `F19` — deferred because systemd hardening directives (`NoNewPrivileges`, `ProtectSystem`, `CapabilityBoundingSet`, `KillMode`) can break root plugins, updater transactions, and subprocess cleanup if enabled blindly; next step: run a systemd/SteamOS compatibility matrix with real workers and descendants.
- `F20` — deferred because rootless/privilege-split operation is explicitly scoped as a separate, lifecycle-gated release by ADR-0009; next step: design the privileged helper, readable generation contract, and bidirectional rollback journal.
- `F21` — deferred because progressive backend sandboxing (`bubblewrap`/seccomp/namespaces) requires real plugin compatibility data; next step: design opt-in profiles after `F25` qualifies a plugin corpus.
- `F23` — deferred because SBOM generation, compiler/sysroot hash attestation, reproducible dual-build verification, and key-rotation drills are post-alpha release-security work; next step: run a dedicated supply-chain hardening PR and offline key-rotation drill.
- `F24` — deferred because physical QAM QA requires a Steam Deck and cannot be satisfied by CI or headless browsers; next step: execute all 60 rows of `docs/architecture/qam-qa.md` on SteamOS stable/beta hardware before claiming native QAM support.
- `F25` — deferred because real third-party plugin qualification requires licensed external artifacts and runtime/device testing; next step: assemble 5–10 representative plugins and publish a versioned matrix in `docs/architecture/compatibility-matrix.md`.
- `F26` — deferred because refactoring `frontend/src/steam/*` and `qam/native/*` before physical Steam/ESM evidence risks breaking the tested ADR-0021 adapter; next step: adjust only in response to `F24`/`F25` findings.
- `F27` — deferred because `zerodeckctl doctor --json` already exists and UI reduction/schema versioning/redacted export UX depend on real operator feedback; next step: ship `schema_version` + redacted export and UI tightening after `F24`/`F25`.
- `F29` — deferred because qualifying `decky` and `decky-rust` targets requires operator-provided release artifacts, isolation specs, and licensing review per `bench/README.md`; next step: build bench V2 target adapters with explicit artifact provenance.
- `F30` — deferred because publication-grade benchmarking (`>=30` startups, `>=5` idle sessions, `>=1,000` RPCs, cgroup v2 CPU, 0–20 plugins) cannot run honestly on shared CI runners; next step: run the full campaign on dedicated Linux/Steam Deck hardware.
- `F32` — deferred because `bench/README.md` keeps `deploy/perf` intact until V2 covers its behaviors; next step: unify or retire `deploy/perf` after `F29`/`F30`.
- `F33` — deferred because numeric latency targets (`<5 ms` ping / `<10 ms` echo) are ungrounded before a full baseline exists; next step: set real budgets from `F30` hardware measurements (keeping idle Game Mode power/wakeups primary).
- `F36` — deferred because rewriting the 1,062-line `justfile` or reorganizing the 11 historical files (~408 KB) in `notes/` adds pure diff noise to a correctness PR; next step: execute a dedicated DX/documentation hygiene PR.
- `F38` — deferred because publishing the first signed Blood alpha requires `release-signing` secrets, protected `main` execution, and resolving SemVer ordering against historical pre-Blood tags (`v0.1.8-beta.1`, `v0.1.8-beta.2`, `qualification-allowlist.json` `v0.1.8`); next step: dispatch `release.yml` after this PR merges and verify clean install, upgrade, offline rollback, and recovery.

### Realistic Effort Estimate

With ≤2 concurrent worker agents per wave on the VPS (accounting for Blood build times, rebase/integration of shared daemon files, and CI/review feedback cycles):

- **Implementation + local tests (Waves 1–4):** `8–12` worker sessions (2 sessions per wave × 4 waves, plus 0–4 retries for Blood `0.0.24` fuzz CLI surprises, failpoint harnesses, or flake fixes).
- **Integration + full-pipeline CI green (Wave 5):** `2–3` worker sessions.
- **Human/independent review rounds & fixups:** `2–4` review rounds (`2–5` additional worker sessions).
- **Total realistic range:** **`12–20` worker sessions across `2–4` review/CI rounds** for the recommended 19-item PR. Trying to force all 38 items into one PR is not meaningfully estimable as a single PR — it would turn into a multi-week stalled branch requiring constant rebasing and device pauses (`F24`/`F25`/`F30`/`F38`).
