# Steam compatibility and runtime hardening

> **For agentic workers:** this plan records the single-PR scope agreed for the 2026-12-02
> hardening cycle. Steps use checkbox syntax. Every behaviour change lands with the test that pins
> it; the required repository gate is `just check` (see AGENTS.md).

**Goal:** keep ZeroDeck bootable on both Steam module systems while making plugin installation,
RPC and file serving fail safely under crashes, cancellation and concurrency.

**Architecture:** keep the existing daemon/worker split and signed loader updater. Add durable
state around plugin replacement, propagate one monotonic deadline through every call boundary,
open plugin files relative to a verified directory descriptor, and detect the Steam client before
choosing a bootstrap path.

**Tech stack:** Rust 1.100 / tokio / axum / rustix, Python 3.10+ stdlib host, TypeScript + React
externals.

**Spec:** `docs/superpowers/specs/2026-11-28-project-stabilization-design.md` plus the public
contracts in `docs/architecture/`.

## Global constraints

- MIT clean-room implementation; no copied GPL/LGPL source.
- `zerodeck-protocol` has no internal dependencies; `zerodeck-platform` only depends on it.
- Plugin file access must go through `SafePath`; state writes use `atomic_write`.
- Timeouts do not cancel plugin work and mutating calls are never retried automatically.
- No new runtime dependency in `hosts/python`.
- The panel remains read-only for loader updates; `zerodeckctl` owns update/rollback.

## Review focus

- A crash between the two renames of a plugin replacement must never promote an unconfirmed tree.
- A call cancelled by an outer deadline must not leak a waiter or a queue-byte reservation.
- A symlink or directory swapped after validation must not change the bytes served.
- A missing or expired signed update check must be shown as unknown, never as up to date.
- A plugin frontend that loses a destructive control must not be able to complete the action.

## Tasks

### Task 1: DFL destructive-confirmation contracts (complete, `f409e02`)

**Files:** `frontend/src/decky/dfl.ts`, `frontend/tests/decky-dfl.test.ts`

- [x] Render `ConfirmModal` children after title/description.
- [x] Add `DialogCheckbox` with checked/value/selected compatibility, disabled state and
      `onChange`.
- [x] Export `isKnownDflExport` for blocking interfaces with known critical gaps.
- [x] Tests: markup ordering, children without title, checked-state variants, disabled, helper.

### Task 2: Durable plugin install journal (complete, `74659c8`)

**Files:** `crates/zerodeck-core/src/{installer,error}.rs`,
`crates/zerodeck-core/src/tests/installer.rs`, `crates/zerodeckd/{src/main.rs,tests/daemon.rs}`

- [x] Write `.zerodeck-install-<dir>.json` with schema, directory, candidate revision, parked
      tree and `prepared`/`published`/`confirmed` state before mutating the target.
- [x] Publish before readiness; confirm durably before deleting the parked tree.
- [x] `PendingReplacement` rollback is idempotent; `Drop` performs a best-effort rollback.
- [x] Startup recovery trusts the journal, not target existence; ambiguous legacy backups are
      preserved; a failed reconciliation stops daemon startup.
- [x] Tests: unconfirmed replacement, unconfirmed first install, prepared state, missing backup,
      legacy ambiguity, daemon refusal, `--check-config` remains read-only.

### Task 3: End-to-end RPC budgets (complete, `e94c3ab`)

**Files:** plugin host supervisor/config/error, server state/socket/legacy/errors, Python
`ipc.py`/`runner.py` (commit `9a2f7d5`).

- [x] One deadline per WebSocket call from admission through local/global slot, readiness, byte
      reservation, queue and reply.
- [x] Per-plugin concurrency (16) and outstanding call bytes (8 MiB); global WS calls (256).
- [x] Pending waiters and byte reservations are released by RAII on cancellation.
- [x] HTTP legacy calls have the same outer deadline and return 504.
- [x] Python host bounds dispatch at 32 and stops reading at the cap (backpressure).
- [x] Tests: outer deadline independent of worker timeout, global limit, per-plugin serialization,
      oversized call rejection, Python concurrency/backpressure/EOF.

### Task 4: Descriptor-relative plugin file serving (complete, `e94c3ab`)

**Files:** `crates/zerodeck-platform/src/safe_path.rs`, core manager, server static routes.

- [x] `SafePath::open` walks components with `openat` + `O_NOFOLLOW` relative to the verified
      root device/inode; the final object supplies both metadata and content.
- [x] Plugin dist/assets/data and frontend bundle routes use the opened object.
- [x] Broken symlinks report 404; escaping symlinks report 403; `HEAD` uses the same object.
- [x] Tests: exact-object read, symlink rejection, traversal rejection, existing MIME/traversal
      suite.

### Task 5: Steam module-system detection (complete, `414692b`)

**Files:** `frontend/src/steam/adapter.ts`, `steam-globals.ts`, `bootstrap.ts`,
`frontend/tests/steam-adapter.test.ts`

- [x] Detect preinstalled globals, Webpack and ESM library without mutating the page.
- [x] Prefer preinstalled React globals on either client.
- [x] An ESM client fails with an explicit "no ES module bridge" diagnostic instead of a
      misleading Webpack-only message; fallback UI still loads.
- [x] Tests: Webpack, ESM, globals preference, diagnostic wording.

**Limitation:** this task does not implement an ESM module bridge or a native Steam QAM tab.
Those require the upstream module-scope protocol and a physical Steam client; the diagnostic is
deliberately explicit until that work is validated.

### Task 6: Compiled native backends (complete, `710d0bf`)

**Files:** protocol manifest, core discovery, plugin-host spawn/supervisor.

- [x] Add optional `backend`, validate it as an executable inside the plugin tree, refuse `root`.
- [x] Launch it with `DECKY_PLUGIN_SOCKET` in a per-plugin 0700 directory and the same privilege
      drop/process-group/PDEATHSIG rules as Python.
- [x] Use the existing JSON-line pending-call machinery; treat connection acceptance as readiness
      for the public SDK, which has no Python startup probe.
- [x] Tests: discovery validation, root refusal, call/event/shutdown fixture. The manual
      connection-based readiness is documented as a public-SDK limitation.

### Deferred to a follow-up PR (explicit)

These were planned but are not shipped in this PR. They are not silently claimed as complete.

- **Rootless daemon and managed migration.** The managed update archive does not carry systemd
  units or the controller, so this needs a bootstrap/conversion transaction and VM coverage
  before changing `User=`. Tracked by the rootless/privileged-helper ADR.
- **Native Steam QAM tab.** Depends on a real Steam module-scope bridge and controller focus
  testing on device; the overlay panel remains the supported host.
- **Plugin store and provenance UI.** Needs the installer transaction to persist source metadata
  and a catalog policy; no second installer pipeline is acceptable.
- **Python prefork and native JSON encoder.** Conditional performance work: keep only with
  repeatable same-host measurements and no regression in isolation or shutdown.
- **Root plugin host split.** The current root-controlled adoption path remains the supported
  policy; the separate privileged helper is a security redesign, not a configuration toggle.

## Verification

- [x] Targeted suites for every touched crate.
- [x] `just check` on the final tree (run after the first integration; re-run after review fixes).
- [x] `just ci` is not required: no Docker, compose, justfile or workflow change.
- [x] Documentation matches the shipped code and names the tests that pin each claim.
