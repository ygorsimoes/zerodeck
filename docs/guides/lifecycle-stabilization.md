# Lifecycle stabilization and qualification plan

Baseline review at `73c101a`. This checklist tracks the work required before promoting a
candidate. A checked item describes a specific implementation or observation. Promotion
requires the open gates too.

## 1. Public installation and authorization (P0)

- [x] Hand confirmation to the Rust process holding the verified plan. Keep the shell EXIT
  cleanup active, pass an exact tag from the versioned launcher and validate both endpoints.
- [x] Copy and hash the running helper and keyring in a private directory before elevated
  verification. Read private state there. Reject conflicting or pending state.
- [x] Exercise the public script with a loopback signed channel, an isolated helper wrapper,
  one transient HTTP failure and no persisted changes during check.
- [ ] Exercise the packaged script as an ordinary desktop user with a real sudo prompt, a
  denied prompt, noninteractive input, a root-owned 0700 state directory and a legacy install.
  Compare the plan, files, ownership and journal before and after each case. Verify the
  launcher in Desktop Mode, including cancellation and a missing asset.
- [ ] Run the public flow in Docker with the privilege boundary intact. Keep the privileged
  service and qualification harness isolated from ordinary CI jobs.

## 2. Trust and plan validation (P0)

- [x] Read typed trust, merge historical catalog floors in memory, preserve the trusted
  clock and key identity, and track exact descriptors separately by release tag.
- [x] Check the current generation, build, digest, expiry and trust under the maintenance lock.
  Store trust independently of recoverable files. Re-fetch both members of a mismatched
  signed pair once and fail closed.
- [ ] Run concurrent installers and advance trust, change the generation, revoke a preview
  or expire the descriptor while the prompt is open. Assert unchanged managed files and
  monotonic trust across failure, rollback and recovery.
- [ ] Validate migration with archived state from v0.1.4. Do not rely on its missing remote
  release for this fixture. Test a first-install failure after trust acceptance and before
  configuration is durable.

## 3. Transactions, repair and cleanup (P0)

- [x] Serialize managed staging and collection. Cover promotion and schema backup with the
  existing journal. Propagate recovery failures and finish same-generation transactions.
- [x] Exchange staged repair content with the installed directory when identity is recoverable.
  Keep a journal backup. Reject an unidentifiable generation.
- [x] Test a separate v0.1.9 install with signed public packages, a real daemon on a private
  port and simulated systemd. Observe trust, no restart on repeat, and recovery of a deleted
  frontend asset after forced reinstall.
- [ ] Inject failures before and after every durable boundary. Include a failing restore,
  missing release identity, power loss during repair and low space. Verify the prior service
  identity and readiness, independent unit enablement, timer state and retained rollback.
- [ ] Compare extracted file contents against authenticated package contents before reusing an
  existing generation. Structural checks and daemon readiness cover different properties.

## 4. Channels and publication (P0)

- [x] Reconcile missing historical releases before renewal and preserve their identity.
  Distinguish exact pins, followed channels and repair. Check signed preview scope, commit,
  expiry, revocations and digests before the baseline and check the approved descriptor again
  in the updated controller.
- [ ] Qualify a signed Beta and provision the independent preview keyring through the reviewed
  release process. The observed channels branch had Stable and Testing only. Never silently
  substitute either for Beta. Exercise managed and full previews, baseline-only failure,
  replacement and offline return. Verify the baseline controller understands the binding.
- [ ] Verify release immutability, tag, source commit, candidate evidence and every digest
  before publishing metadata. Verify that failed publication leaves the previous channel valid.

## 5. Transfer and performance (P1)

- [x] Reuse HTTP connections, hash while streaming, bound retries and avoid extracting a
  second installer. Bound unpacked bytes, entries, path depth, duplicates and permissions.
- [ ] Measure total and idle deadlines with a slow local server, truncated bodies and both
  Retry-After formats. Exercise 401, 403, 404, 429, 502, 503, 504 and digest mismatch.
- [ ] Compare free space with actual unpacked sizes, staging and backup costs per filesystem.
  Include separate tmpfs and home partitions. Record bytes, writes, peak RSS and duration
  for first install, no-op, update and repair on identical inputs before tuning concurrency.

## 6. CLI and diagnostics (P1)

- [x] Share six unit names, remove the generation controller false positive, show public
  snapshot identity, provide restart, authenticated CEF reset and desktop attempt reports.
  Exercise reversible shell configuration for a missing PATH entry.
- [ ] Extend reports with typed stage, build, error class and verified recovery outcome. Cover
  bootstrap failures before Rust launches, bounded retention, secret redaction and export.
  Verify verbose doctor, controller ownership, trust permissions, timers, CLI resolution,
  plugin storage, rollback availability and public/private diagnostics.

## 7. Steam runtime and Safe Mode (P0)

- [x] Probe SteamOS 3.9.5 SharedJSContext. The observed Webpack runtime exposed factories
  without a public cache. React 19.1.1, portal and client root were separate. Validate
  capability discovery with synthetic fixtures and a live read-only result check.
- [x] Key persisted Safe Mode by daemon build. Keep structured failure details for retries.
- [ ] Test same-build restart, legacy marker migration, rollback, explicit reset, delayed
  initialization, ESM, context replacement and reinjection on packaged assets. Record
  bootstrap time, attempt count and the original failure code.

## 8. Native QAM and plugins (P0/P1)

- [x] Identify one writable memo renderer candidate in the desktop client. Keep fallback
  and native status distinct. Initialize plugin storage as the desktop user.
- [ ] In Gaming Mode observe the actual tab container, registration, mounting and visibility.
  Exercise controller focus, close/reopen, cancellation, stale RPC replies, reconnect and
  operation recovery across daemon restart. Record idle CPU and listener counts.
- [ ] Exercise status, check, upgrade, channel switch, pin, preview entry and return,
  rollback, repair, doctor, logs, restart, plugin lifecycle and confirmed uninstall.
  Test Polkit approval, denial, timeout, replay and Desktop Mode fallback.
- [ ] Uninstall twice with the daemon down. Check personal data, foreign links, shell edits
  and plugin privilege boundaries. Repeat after a partially interrupted install.

## 9. Candidate gate

Run `just check`, then `just test-lifecycle` sequentially. They build different daemon
identities into the same target directory. Run the Docker recovery, privileged and Chromium
suites against the packaged candidate. Keep preview observations separate from the final
release evidence. Record the exact commit, build ID, digests, OS and Steam build, service
identity, measurements and test results. Keep the candidate in review until the physical
gates and the required CI jobs pass. Retain the prior signed release and a verified local
rollback generation throughout qualification.
