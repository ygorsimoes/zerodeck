# Lifecycle stabilization and qualification plan

Baseline review at `73c101a`. The work is split into three gates: implementation readiness
(Gate 1), candidate qualification (Gate 2), and release promotion (Gate 3). A checked item in
Gate 1 is covered by review and automated tests; checked items in Gate 2/3 require evidence from
the packaged candidate and the real device. Promotion requires all three gates.

| Gate | Scope | Evidence |
|---|---|---|
| [Gate 1](#gate-1--implementation-readiness) | Implementation readiness | Review and automated tests |
| [Gate 2](#gate-2--candidate-qualification) | Candidate qualification | Packaged candidate and Docker/Deck runs |
| [Gate 3](#gate-3--release-promotion) | Release promotion | Exact candidate, CI and physical evidence |

Related pages: [documentation map](../README.md) · [Steam Deck user guide](steamdeck.md) ·
[release runbook](../../deploy/update/RELEASE.md) · [compatibility matrix](../architecture/compatibility-matrix.md).

## Gate 1 — Implementation readiness

### 1. Public installation and authorization

- [x] Hand confirmation to the Blood process holding the verified plan. Keep the shell EXIT
  cleanup active, pass an exact tag from the versioned launcher and validate both endpoints.
- [x] Copy and hash the running helper and keyring in a private directory before elevated
  verification. Read private state there. Reject conflicting or pending state.
- [x] Exercise the public script with a loopback signed channel, an isolated helper wrapper,
  one transient HTTP failure and no persisted changes during check.
- [x] Publish one-command `install.sh` and `uninstall.sh` entry points from the latest immutable
  release; piped installs use `/dev/tty` for confirmation/sudo, and uninstall delegates to the
  installed public CLI with its terminal confirmation and personal-data preservation.
- [x] Make `--check` a logical signed-plan check without mandatory asset HEAD probes; asset
  availability and digests are verified during authenticated downloads.
- [ ] Exercise the packaged script as an ordinary desktop user with a real sudo prompt, a
  denied prompt, noninteractive input, a root-owned 0700 state directory and a legacy install.
  Compare the plan, files, ownership and journal before and after each case. Verify the
  launcher in Desktop Mode, including cancellation and a missing asset.

### 2. Trust and plan validation

- [x] Read typed trust, merge historical catalog floors in memory, preserve the trusted
  clock and key identity, and track exact descriptors separately by release tag.
- [x] Check the current generation, build, digest, expiry and trust under the maintenance lock.
  Store trust independently of recoverable files. Re-fetch both members of a mismatched
  signed pair once and fail closed.
- [x] Serialize managed maintenance transactions and revalidate signed plans, trust and the
  expected active generation under the maintenance lock before mutation; cover concurrent
  enqueue and preview baseline binding in the activation/preview tests.
- [ ] Run concurrent installers and advance trust, change the generation, revoke a preview
  or expire the descriptor while the prompt is open. Assert unchanged managed files and
  monotonic trust across failure, rollback and recovery.
- [ ] Validate migration with archived state from v0.1.4. Do not rely on its missing remote
  release for this fixture. Test a first-install failure after trust acceptance and before
  configuration is durable.

### 3. Transactions, repair and cleanup

- [x] Serialize managed staging and collection. Cover promotion and schema backup with the
  existing journal. Propagate recovery failures and finish same-generation transactions.
- [x] Exchange staged repair content with the installed directory when identity is recoverable.
  Keep a journal backup. Reject an unidentifiable generation.
- [x] Test a separate v0.1.9 install with signed public packages, a real daemon on a private
  port and simulated systemd. Observe trust, no restart on repeat, and recovery of a deleted
  frontend asset after forced reinstall.
- [x] Certify extracted authenticated package content with a protected local inventory and
  compare it before reusing an existing generation; upgrade, switch, preview, rollback, repair,
  no-op and explicit doctor paths distinguish layout, complete integrity and legacy-unverified
  generations. Python workers run with bytecode writes disabled so a normal plugin run cannot
  mutate a certified generation; activation tests cover tampered upgrades, legacy and tampered
  rollbacks, stage cache replacement and doctor integrity codes.
- [x] Preserve desktop data during rollback with an explicit test that creates a personal file
  during activation; restore service, recovery-service and check-timer enablement state.
- [x] Report committed cleanup failures as success with a warning and retain a committed journal
  for recovery retry; keep restore/cleanup idempotent.
- [x] Preflight actual peak storage on the update filesystem (managed tree, staging, repair
  backup, installed manual files and journal backups) and temporary filesystem (archive
  copies and extracted trees) before destructive mutations.
- [ ] Inject failures before and after every durable boundary with a failing restore, missing
  release identity, power loss during repair and real low-space filesystems. Verify the prior
  service identity/readiness and retained rollback across those runs.

### 4. Channels and publication

- [x] Reconcile missing historical releases before renewal and preserve their identity.
  Distinguish exact pins, followed channels and repair. Check signed preview scope, commit,
  expiry, revocations and digests before the baseline and check the approved descriptor again
  in the updated controller.
- [x] Renew only descriptors due for renewal so historical releases do not add GitHub API calls
  to every publication run.
- [x] Bootstrap the preview trust anchor from the authenticated installed baseline, bind the
  baseline generation and preview descriptor in the approved plan, require independent preview
  confirmation even on a baseline no-op, pass the descriptor digest as an explicit controller
  argument, and revalidate index expiry/revocations immediately before activation.
- [ ] Qualify a signed Beta and provision the independent preview keyring through the reviewed
  release process. Exercise managed and full previews, baseline-only failure, replacement,
  offline return and compatibility with the previous official baseline controller.
- [ ] Verify release immutability, tag, source commit, candidate evidence and every digest
  before publishing metadata. Verify that failed publication leaves the previous channel valid.

### 5. Transfer and performance

- [x] Reuse HTTP connections, hash while streaming, bound retries and avoid extracting a
  second installer. Bound unpacked bytes, entries, path depth, duplicates, permissions and
  normalized-path/collision checks.
- [x] Move the healthy no-op decision before temporary-space preflight so a healthy installation
  does not download, restart, extract or fail for space needed by work it will not perform.
- [ ] Measure total and idle deadlines with a slow local server, truncated bodies and both
  Retry-After formats. Exercise 401, 403, 404, 429, 502, 503, 504 and digest mismatch.
- [ ] Record bytes, writes, peak RSS and duration for first install, no-op, update and repair on
  identical inputs across tmpfs and home filesystems before tuning concurrency.

### 6. CLI and diagnostics

- [x] Share six unit names, remove the generation controller false positive, show public
  snapshot identity, provide restart, authenticated CEF reset and desktop attempt reports.
  Exercise reversible shell configuration for a missing PATH entry.
- [x] Expand desktop reports with schema, typed result (`success|noop|cancelled|failure`),
  stage, error code, target identity, warnings and recovery state when reported; the
  privileged helper returns its mapped stage/code, target and warnings through a bounded
  sentinel so the desktop report does not misclassify child failures as authorization errors.
  Preserve bounded retention and private permissions. Reconcile PATH integration with an
  existing record and make desktop link cleanup idempotent when the home is gone.
- [x] Show human-readable installation stages from verification through daemon readiness/commit,
  and map failures to a stage, stable error code, detail and next action in both CLI output and
  the structured report.
- [x] Validate `reset-cef` against the configured endpoint and require a semantic `reset: true`
  response.
- [ ] Cover bootstrap failures before the daemon launches, secret redaction/export, and verify verbose
  doctor, controller ownership, trust permissions, timers, CLI resolution, plugin storage,
  rollback availability and public/private diagnostics.

### 7. Steam runtime and Safe Mode

- [x] Probe SteamOS 3.9.5 SharedJSContext. The observed Webpack runtime exposed factories
  without a public cache. React 19.1.1, portal and client root were separate. Validate
  capability discovery with synthetic fixtures and a live read-only result check.
- [x] Key persisted Safe Mode by daemon build. Keep structured failure details for retries,
  and ignore markers written by another build in tests.
- [ ] Test same-build restart, legacy marker migration, rollback, explicit reset, delayed
  initialization, ESM, context replacement and reinjection on packaged assets. Record
  bootstrap time, attempt count and the original failure code.

### 8. Native QAM and plugins

- [x] Identify one writable memo renderer candidate in the desktop client. Keep fallback
  and native status distinct. Initialize plugin storage as the desktop user.
- [x] Recover pending plans and active administrative operations from `SystemStatus` after
  frontend reinjection in tests; closing the QAM is not treated as cancelling an operation.
- [ ] In Gaming Mode observe the actual tab container, registration, mounting and visibility.
  Exercise controller focus, close/reopen, cancellation, stale RPC replies, reconnect and
  operation recovery across daemon restart. Record idle CPU and listener counts.
- [ ] Exercise status, check, upgrade, channel switch, pin, preview entry and return,
  rollback, repair, doctor, logs, restart, plugin lifecycle and confirmed uninstall.
  Test Polkit approval, denial, timeout, replay and Desktop Mode fallback.
- [ ] Uninstall twice with the daemon down. Check personal data, foreign links, shell edits
  and plugin privilege boundaries. Repeat after a partially interrupted install.

## Gate 2 — Candidate qualification

- [ ] Run `just check`, then `just test-lifecycle` sequentially. They build different daemon
  identities into the same `.blood/` build cache.
- [ ] Run the Docker recovery, privileged and Chromium suites against the packaged candidate.
- [ ] Validate the packaged public installer with a real sudo prompt and Desktop Mode launcher.
- [ ] Qualify the packaged candidate on the Steam Deck: native QAM, physical controller, Gaming
  Mode Polkit, Safe Mode reset and offline preview return.
- [ ] Record exact commit, build ID, digests, SteamOS/Steam build, service identity, measurements
  and test results.
- [ ] Keep preview observations separate from final release evidence and retain the prior
  signed release plus a verified local rollback generation.

## Gate 3 — Release promotion

- [ ] Verify final tag, immutable release assets, signatures, provenance, metadata and rollback
  availability for the exact candidate.
- [ ] Confirm every required CI job and the Gate 2 physical evidence before promotion.
