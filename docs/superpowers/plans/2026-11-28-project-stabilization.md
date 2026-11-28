# ZeroDeck stabilization and CI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans, or
> superpowers:subagent-driven-development if explicitly requested. Steps use checkbox
> (`- [ ]`) syntax for tracking. This plan is pending execution authorization.

**Goal:** Ship the approved release, CI, frontend, compatibility, and maintenance improvements
in one pull request, with automated evidence and optional physical Steam Deck testing.

**Architecture:** Keep the Docker-first `just` entry points and the existing Rust, Python and
frontend boundaries. Separate the required container checks from the parallel VM fixture build,
test the actual PR artifact as the update target, and keep privileged plugin adoption as an
offline administrative operation outside the daemon RPC interface.

**Tech Stack:** Rust 1.100.0, stdlib Python ≥3.10, TypeScript, pnpm 12.16.1, Node test runner,
Docker Buildx, GitHub Actions, Linux/systemd and KVM.

**Spec:** [ZeroDeck stabilization and CI design](../specs/2026-11-28-project-stabilization-design.md).

## Global constraints

- One PR, small Conventional Commits. Implement on a single feature branch after authorization.
- Follow `AGENTS.md`, including MIT clean-room, no new crate edges outside its graph,
  SafePath, atomic writes, checked archives, privilege drop, socketpair, CORS and auth.
- Preserve API/IPC contracts for existing plugins, new and legacy `FULL_SYNC`, and
  `/readyz` semantics. Keep Python host runtime dependencies empty and Steam React external.
- Keep required job IDs and names `rust`, `deny`, `python`, `frontend`, `docker`.
  Use public `just` recipes, Actions pinned by SHA, least-privilege permissions and
  `persist-credentials: false`. Treat caches as disposable and PR artifacts as test-only.
- Release Please owns versions. Never publish or promote a release as part of the PR verification.
  Stable's automated VM attestation still binds to the exact published managed digest.
- A physical Steam Deck is never a prerequisite. CI evidence is sufficient unless the reviewer
  requests specific additional evidence for that PR. No test result is inferred from a skipped run.

## Review focus

1. A bot-generated bump must update local lock entries without modifying third-party
   versions or the fuzz workspace's own `0.0.0` version — Task 2.
2. A failed/cancelled Python matrix or prerequisites that did not run must not give a
   green required signal on that commit — Task 3.
3. A same-looking archive from another build or an altered archive must be rejected
   before the VM boots — Task 4.
4. Late CEF signals or plugin snapshots must not resurrect stale UI or remove live
   listeners — Tasks 6–7.
5. A root-declared package, including a replacement of a non-root plugin, must not
   become executable as root through the authenticated frontend — Task 9.

## A. Release and CI

### Task 1 — Testing selection and optional physical testing policy

**Files:** `deploy/update/{update-channels.sh,RELEASE.md,COMPATIBILITY.md,QUALIFICATION.md,package-release.sh}`,
`deploy/update/tests/{update-channels.sh,archive.py,fixtures.sh,vm.sh,vm-ci.sh,README.md}`,
`.github/pull_request_template.md`, `README.md`, `SECURITY.md`, `deploy/perf/measure.sh`,
`docs/architecture/{performance-budget.md,plugin-frontend-abi.md}`, `frontend/src/qam/host.ts`,
and the update plans/specs in `docs/superpowers/` dated 2026-11-26 and 2026-11-27.

**Interfaces:** `just check-release`; `stable.json` and `testing.json` keep their formats.

- [ ] Add `test_testing_follows_release_api_order` cases to `tests/update-channels.sh`:
  API order `v0.10.0`, `v0.9.0` chooses `v0.10.0`; API order `v0.1.1`, `v0.3.0`
  chooses `v0.1.1`; an eligible prerelease first is accepted for Testing only.
  Include a draft and a mutable release before the eligible versions.
- [ ] Run `just check-release`; verify the misordered Testing case fails before the fix.
- [ ] Preserve response order for Testing in `release_tags()`; preserve Stable's existing
  SemVer and attestation rules. Rerun `just check-release`.
- [ ] Move still-applicable automated qualification rules into `RELEASE.md`; remove
  `COMPATIBILITY.md`, `QUALIFICATION.md`, their packaging/fixture entries and required
  member checks. A new manual archive without them passes; an old valid archive that
  contains them still passes. Add both cases to the release fixtures.
- [ ] Remove prescriptive physical gates and dead links from the listed docs, historical plans,
  specs, and comments. Preserve factual SteamOS limits, Linux VM instructions, and the distinction
  between the in-page overlay and the native Steam tab. Change the PR template to accept CI
  evidence and request logs, screenshots, build information or measurements only when physical
  validation is performed. Omit a mandatory evidence checkbox and a separate evidence directory.
- [ ] Run `just check-release` and scan tracked files with
  `git grep -niE 'hardware qualif|hardware evidence|Deck Stable|COMPATIBILITY\.md|QUALIFICATION\.md|deploy/update/evidence'`.
  Review remaining hits for obsolete policy. Commit the policy and channel changes separately.

### Task 2 — Make version bumps reproducible

**Files:** `release-please-config.json`, `.github/workflows/release-please.yml` if needed,
`deploy/update/tests/release-versions.py` (new), `justfile`, `deploy/update/RELEASE.md`.

**Interfaces:** `just check-release-versions` validates root/fuzz manifests and lockfiles and
the version markers owned by Release Please; aggregate it from `just check-release`.

- [ ] Add a fixture check for a `0.1.0` → `0.1.1` release bump. Assert the root and fuzz
  locks track local path crates; `zerodeck-fuzz` itself remains `0.0.0`; registry entries and
  checksums are unchanged; manifest, Dockerfile, Python and frontend versions agree.
  Run with the pinned Release Please version (17.6.0 at the audit) in a scratch checkout.
- [ ] Reproduce the stale-lock failure with the generated versions and `cargo metadata --locked`
  for both the workspace and `fuzz/Cargo.toml`. Record which files the pinned updater changes.
- [ ] Keep the single release strategy and add targeted `extra-files` updates for both locks.
  Use the GenericToml package-array selector only after asserting it against the pinned
  updater (its parser wraps scalar values). If the fixture disproves support, use a
  release-branch-only lock synchronization that commits the validated locks to the generated
  PR before merge. Limit writes to the bot-generated branch and the expected head SHA; keep
  release identity checks and test the generated diff. Do not repair locks during the publish build.
- [ ] Run `just check-release-versions`, `just check-release`, and locked Cargo metadata for
  both workspaces. Verify that the version fixture succeeds independently of GitHub caches.
  Commit `fix(release): synchronize Rust lockfiles on automated version bumps`.

### Task 3 — Make required CI evidence reliable and test the shipped container

**Files:** `.github/workflows/ci.yml`, `justfile`, `deploy/update/tests/runtime-smoke.mjs` (new),
`deploy/update/tests/fixtures/ci-echo/{plugin.json,main.py}` (new), `compose.yaml` if an isolated mount
override is necessary, `CONTRIBUTING.md`.

**Interfaces:** `just check-runtime <tag> [image]` runs the packaged image smoke, `dist`, both
archive validations and `verify-managed-image`. Default image is `zerodeck:runtime`.

- [ ] Test the smoke against a healthy fixture and one whose `echo` RPC fails. In a scratch
  workflow verify a failed matrix cell can't yield a skipped/successful required `python` result.
- [ ] In `ci.yml`, make `python` evaluate `needs.python-tests.result` and explicitly fail on a
  non-success. Keep all four interpreters. Run `just lint-infra` before the required Docker build
  so workflow and Compose lint cannot be silently ignored. Preserve the five required IDs and names.
- [ ] Add the new recipe and a standard-library Node smoke client. Run the pinned Node runtime
  in a container sharing the runtime service's network namespace, so the daemon sees a loopback
  request and no host Node install is required. Use an isolated temp home and test plugin.
  Assert `/healthz`, `/auth/token`, authenticated `/readyz` build identity and Python readiness,
  non-empty frontend entrypoints, and an actual `loader/call_plugin_method` round trip. Use bounded
  timeouts, clean up even on failure, and avoid printing the token.
- [ ] Run `just check-runtime <tag>` against a freshly built image; verify the package and smoke
  pass and the unhealthy fixture fails. Verify skipped/failed prerequisites in Actions before merge.
  Commit `ci: make required checks fail on missing validation`.

### Task 4 — Run the VM on the exact PR artifact

**Files:** `.github/workflows/ci.yml`, `justfile`,
`deploy/update/tests/{build-candidate.sh,vm-ci.sh,vm.sh,qualification.sh,README.md}`,
`deploy/update/RELEASE.md`.

**Interfaces:** `docker` uploads the `ci-package` artifact with the smoke-tested manual and managed
archives and `SHA256SUMS.txt`; `vm-baseline` uploads the `vm-baseline` artifact with an older
fixture pair and its own checksum manifest. `vm` needs both and downloads them into separate
directories. `just test-updater-vm-ci <dist> <tag> <candidate> [<candidate-sha256>]` passes the
candidate hash to the harness.

- [ ] Add VM self-test cases for a candidate equal to the installed version, a tampered candidate,
  and a missing/corrupt checksum manifest in the automated artifact path. Run
  `just test-updater-vm-selftest` and confirm the new strict validation guards fail where absent.
- [ ] Build the older fixture in a parallel `vm-baseline` job. Use the existing scratch packaging
  recipe in `all` mode at `v0.0.0`, following the existing first-release qualification convention.
  Reject PR artifacts not newer than the fixture. Name artifacts by role, download exact names,
  and validate the files against each artifact's own manifest plus the expected PR build ID.
  Pass the PR managed archive as `--candidate`. Remove the fixed newer `0.1.1` build from `docker`.
- [ ] Use the selected Buildx builder explicitly for the CI fixture build, with the local Docker
  route remaining available for `just` users. Leave the stable qualification baseline selection
  and production attestation predicate unchanged.
- [ ] Run `just check-release` and the Linux/KVM workflow. Inspect the VM logs: bootstrap uses
  the lower fixture; update reports the packaged PR version/build/digest; rollback restores the
  fixture. The published Stable path still consumes its own verified candidate. Commit
  `ci: test the PR artifact in the updater VM`.

### Task 5 — Reduce cache overhead and expose diagnostics

**Files:** `.github/actions/dev-image/action.yml`,
`.github/workflows/{ci.yml,fuzz-nightly.yml,qualify-stable.yml}`,
`deploy/update/tests/{vm.sh,vm-ci.sh}`, `justfile`, `CONTRIBUTING.md`.

**Interfaces:** Job summaries report the commit, package digests, and completed VM scenarios.
VM `--work-dir` retains logs; upload only selected logs on failure, without guest keys or disks.

- [ ] Report setup, build, cache restore/export, package and VM timings as separate measurements.
  Reuse scenario timing already collected by `run_scenario()`. Capture logs for a controlled
  failed run and check they exclude SSH keys, auth tokens, seed images and VM disks.
- [ ] Remove duplicate `toolchain-dev` imports. Use one writer per Buildx scope and reuse
  caches from trusted `main` runs. Separate Cargo dependency caches from regular, instrumented
  coverage and fuzz build outputs. Key on OS/architecture and relevant pins/lockfiles;
  avoid broad cross-toolchain fallback. Cache the pnpm store only if it beats install time.
  Preserve separate root-test volumes and fuzz nightly corpus caching.
- [ ] Measure cold/warm runs and compare check latency, total job time and cache footprint with
  the spec baseline. If the VM remains the bottleneck, scope the synchronization hold in crash
  scenarios to the trial generation so it cannot delay the restored generation. Keep all nine
  scenarios, the power-off/reboot boundaries and guest readiness assertions.
- [ ] Run `just ci` and the Linux/KVM workflow; verify both a cache miss and warm restore run the
  same checks. Report measured data and variability rather than asserting the targets early.
  Commit `perf(ci): reduce redundant setup and report validation timings`.

## B. Loader lifecycle and compatibility

### Task 6 — Recover a failed CEF bootstrap in the same page

**Files:** `crates/zerodeck-cef/src/{supervisor,state}.rs`,
`crates/zerodeck-cef/src/bootstrap-page.js` (new),
`frontend/src/{bootstrap,index,fallback,steam-globals,wsrouter}.ts`, `frontend/src/qam/host.ts`,
`frontend/tests/cef-bootstrap.test.ts` (new), `docs/architecture/plugin-frontend-abi.md`.

**Interfaces:** Retain `CefInjectionInfo {instance, context, attempt}` and existing WebSocket
confirmation/heartbeat messages. Page bootstrap states are `pending`, `active`, and `failed`.
Only the current attempt can change state; active means the panel committed.

- [ ] Add `failed_first_injection_retries_same_context`, `stale_callback_cannot_mark_new_attempt_ready`
  and `active_context_is_reused` cases covering absent script execution, missing React globals, late
  callbacks, script error and daemon reconnect. Include a repeated-failure case that leaves one
  fallback and reaches the existing safe mode. Run frontend tests and `cargo test -p zerodeck-cef
  --locked`; verify the same-page regression fails before the fix.
- [ ] Put the page bootstrap function in `bootstrap-page.js`, embed it from the Rust supervisor,
  and execute that same script against a fake document in the Node tests. Make it reuse only an
  active mount. Tag pending scripts with `{instance, context, attempt}`. Retry with an
  attempt-specific module URL, remove stale nodes and ignore their callbacks.
- [ ] Gate side effects in `index.ts` on current ownership. `WSRouter.stop(): void` closes the
  owned socket, prevents queued reconnects and rejects pending calls; `QamHost.unmount(): void`
  removes its container/listener and releases the React root. Tear down an abandoned mount and
  its timers before retry. Confirm `qam_ready` only after React commits; keep server backoff,
  timeout, heartbeat and safe mode authoritative.
- [ ] Rerun the regression tests, existing 100-reinjection Rust test and `just check-frontend`.
  Commit `fix(cef): recover failed bootstrap attempts in the same page`.

### Task 7 — Reconcile frontend plugins after concurrency and reconnects

**Files:** `frontend/src/{index,wsrouter}.ts`, `frontend/src/decky/{api,plugin-loader}.ts`,
`frontend/src/qam/app.ts`, `frontend/tests/{plugin-loader,wsrouter,decky-api}.test.ts`.

**Interfaces:** Keep `PluginLoader.sync(summaries): Promise<void>` and `reload(name): Promise<void>`.
One inventory coordinator owns reads and `loader/plugins_changed`; `WSRouter.onOpen` fires
on every successful connection. Preserve `PluginSummary` and both reload event names.

- [ ] Add `concurrent_sync_initializes_factory_once`, `disabled_late_load_disposes_its_own_listeners`,
  `reconnect_refreshes_inventory` and `stale_snapshot_cannot_override_event` tests. Verify
  a lost acknowledgement after an enable/disable triggers a read-only refresh without repeating
  the mutation, and a backend reload keyed to the same version refreshes the intended plugin once.
- [ ] Make `index.ts` the sole owner of inventory subscription and `loader/get_plugins`. Refresh
  once on each open and after user actions whose outcome is indeterminate. Use revision checks to
  reject a refresh overtaken by a newer event or connection. Remove the panel's startup read.
- [ ] Make `PluginLoader.sync` reuse the promise for an in-flight package identity. Invalidate
  obsolete generations before making any side effects observable; scope disposal to the
  generation so an abandoned import cannot remove a newer connection. Serialize work per
  plugin name, leaving unrelated plugins independent. Use backend/plugin events as the single
  source of successful reload notifications; preserve local reload for frontend-only plugins
  where no backend reload applies.
- [ ] Run `pnpm --filter @zerodeck/frontend test` and `just check-frontend`. Assert neighbor
  plugins survive an import error and listeners, React instances and active definitions stay bounded.
  Commit `fix(frontend): reconcile plugin inventory and deduplicate initialization`.

### Task 8 — Improve panel diagnostics and desktop/game UI compatibility

**Files:** `frontend/src/{index.ts,decky/api.ts,qam/{app,host,view}.ts}`,
`frontend/src/qam/file-picker.ts` (new), `frontend/tests/{decky-api,qam-view}.test.ts`,
`frontend/tests/file-picker.test.ts` (new), `docs/architecture/{plugin-frontend-abi,wire-protocol}.md`,
`README.md`, `deploy/update/RELEASE.md`.

**Interfaces:** API v2 file selection uses modes `0` (file) and `1` (directory) and resolves
`{path, realpath}`. The picker consumes the existing `utilities/filepicker` options/listing.
The QAM reads `PluginSummary.failure_reason` and sanitized display fields of `/cef/status`;
`zerodeckctl status` remains the offline source of updater state.

- [ ] Add tests for distinct backend/renderer failures, a component that throws on render,
  restoring focus after closing, file versus folder selection, extensions/predicates, hidden
  file toggles, result limits, cancellation and stale responses. Add a failure case returning
  `PathEscapeError`; it cannot cause the picker to return a selection. Keep both ESM and legacy
  load fixtures passing.
- [ ] Expose backend and frontend failures with distinct labels; reuse the frontend's React
  error-boundary pattern around plugin content and reset it by selection/generation. Show
  actions in progress, route errors, CEF detail and a concise troubleshooting route to the
  existing status command. Preserve keyboard focus, Escape/back dismissal and the fallback overlay.
- [ ] Implement the public API v2 positional picker from the 1.1.3 declarations; handle file and
  directory navigation through the existing jailed WebSocket listing. Preserve hidden-file and
  extension options, expose an “all files” toggle only when requested, and surface a truncated
  listing. Apply JavaScript predicates and regular expressions locally to returned entries,
  never send their executable form or filter out navigable directories with file extensions.
  Cancel/unmount/owner unload rejects once with `AbortError` and invalidates outstanding
  responses. Resolve directory identity from the returned listing and file identity from a
  returned entry. Do not infer legacy overloads or redistribute external code.
- [ ] Update the ABI coverage table with automated results and intentional gaps. Run
  `just check-frontend` and the existing server FilePicker integration cases with `just check-rust`.
  Commit `feat(frontend): add plugin diagnostics and the API v2 file picker`.

### Task 9 — Allow verified administrative adoption of privileged plugins

**Files:** `crates/zerodeck-core/src/{installer,manager,error,lib}.rs`,
`crates/zerodeck-server/src/ws/errors.rs`, `crates/zerodeck-updater/src/{main,plugin_adoption}.rs`
(`plugin_adoption.rs` new), `crates/zerodeckd/tests/daemon.rs`,
`crates/zerodeck-updater/tests/plugin_adoption.rs` (new),
`README.md`, `SECURITY.md`, `deploy/update/RELEASE.md`, `docs/architecture/wire-protocol.md`.

**Interfaces:** `zerodeckctl adopt-plugin --plugin-root <absolute root> --archive <absolute ZIP>
--sha256 <digest> --directory <existing folder id> --expected-name <manifest name>` (admin only).
`CoreError::PluginAdministrationRequired { name: String }` maps to
`PluginAdministrationRequiredError` on the existing RPC error channel.

- [ ] Write a privileged test that tries an RPC install of a root package, replacement of a
  regular plugin with one declaring root, and removal/replacement of an adopted root plugin.
  Assert refusal before worker shutdown or tree changes. Add offline tests for wrong digest,
  unexpected name, unsafe destination, running service, repeat/retry after failure and unchanged
  `homebrew` plugin inventory/settings/data/order after redirecting the code directory.
- [ ] Put the root-daemon mutation check in `PluginManager` after manifest validation and before
  any worker or live tree changes. Check both incoming and existing plugin flags. Preserve the
  normal unprivileged package flow and existing enable/disable/reload semantics for authorized code.
- [ ] Implement `adopt-plugin` with effective UID 0, the exclusive maintenance lock, an inactive
  managed service, a secure root-owned destination outside loader generations and a single safe
  directory component. Factor the trusted local archive path out of the existing installer:
  verify secure ancestors, read bounded bytes once, verify the mandatory digest before extraction,
  and share manifest, remote binary verification and staged atomic commit with the existing
  pipeline. Reject an existing target assigned to another manifest and leave unchanged state
  on failure. Verify manifest name, directory identity and ownership. Preserve
  runtime data: select the destination code tree with a root-controlled systemd drop-in, document
  staging every plugin from independently verified packages before switching, and retain the
  original tree for rollback. Never authorize a plugin based on an unprivileged manifest or
  copy a writable plugin tree into a trusted one.
- [ ] Run `just check-rust` and `just test-privileged`. Verify startup with the new path and then
  reversion to the old service configuration using a Linux fixture. Commit
  `feat(plugins): support verified administrator-controlled adoption`.

## C. Measurement and final review

### Task 10 — Measure real code paths in repeatable automated fixtures

**Files:** `deploy/perf/measure.sh`, `deploy/perf/workload.mjs` (new), `justfile`,
`crates/zerodeck-cef/src/supervisor.rs`, `docs/architecture/performance-budget.md`.

**Interfaces:** Keep `just perf` as the empty-plugin baseline. Add `just perf-workload` for a
controlled Linux fixture with a worker, CEF simulation and package install. Output a comparable
report with source commit, build identity, platform/profile, sample count and scenario.

- [ ] Add a smoke fixture that runs one worker, makes an RPC while a package stages, and cycles
  CEF targets. Test report fields and compute percentiles from a small known sample set.
- [ ] Use a monotonic clock and report actual measurement-window CPU, startup/panel timing,
  idle and peak RSS, FD counts across 100 reinjections, and RPC latency during installation.
  Keep the baseline and workload results separate. Preserve documented budgets and explicit strict
  mode for controlled runs; don't turn variable shared-runner timing into a required CI threshold.
- [ ] Run `ZERODECK_NATIVE=1 just perf` and `just perf-workload` in a comparable release
  build. Record the numbers and any specific slow boundary; adjust no worker limit without
  workload evidence. Commit `perf: measure CEF and plugin workloads`.

### Task 11 — Organize affected tests and verify the single PR

**Files:** `crates/zerodeck-server/src/lib.rs`, `crates/zerodeck-server/src/tests/` (new modules
only for touched HTTP and WS areas); all files from earlier tasks for final review.

- [ ] Record the server test inventory with `cargo test -p zerodeck-server --locked -- --list`.
  Move affected HTTP/readiness and WS lifecycle tests to matching test modules while retaining
  their assertions and configuration guards. Compare normalized test names/counts. Run
  `cargo test -p zerodeck-server --locked` and commit the move separately.
- [ ] Review the complete diff against the spec: crate graph, `FULL_SYNC`, privileged
  boundaries, light versus full VM paths, hardware-policy removal, and links in packaged docs.
  Review the checked-in fixture/package layout and release bump changes against both old and
  newly generated manual archives. Keep all edits in this one PR.
- [ ] On the final implementation commit run `just ci`; additionally verify the Linux/KVM
  run on the tested PR commit, the published-style package validation and the reported CI timings.
  The representative run must show the five required checks and full VM suite passing; physical
  evidence is optional. Summarize the automated checks and known compatibility limits in the PR.

## Status (2026-11-28)

Implemented and merged into PR #30 in this order: Testing channel order (Task 1), reproducible
release versions (Task 2), required-check evidence and the packaged runtime smoke (Task 3), the
exact-PR-artifact VM gate (Task 4), cache scopes and diagnostics (Task 5), CEF recovery (Task 6),
inventory ownership (Task 7), compatibility surfaces (Task 8), administrative adoption (Task 9),
the worker workload measurement (Task 10) and the readiness-test split (Task 11).

Deviations recorded during implementation:

- Task 2: the pinned Release Please `GenericToml` updater cannot select `[[package]]` entries
  (verified against 17.6.0), so lock synchronization is a repo-owned step on the release branch,
  now verified with `release-versions.py check` before it pushes. The fixture derives its version
  pair from the checkout so it also runs on a branch a release already bumped.
- Task 3: the smoke is `runtime-smoke.mjs` run by the pinned Node image in the daemon's network
  namespace, not a host Node/client; the image starts with a disposable home owned by its own user.
- Task 8: the picker is a DOM dialog, so its tests cover the pure query/filter/mode helpers and the
  dialog interaction remains manual; the legacy positional picker is wired through the loader.
- Task 10: `perf-workload` measures RPC latency, RSS and file descriptors. CEF cycling and
  concurrent package installation stay with the existing soak/fault-injection tests.
- Task 11: only the readiness tests moved; the rest of the large server test module remains.
