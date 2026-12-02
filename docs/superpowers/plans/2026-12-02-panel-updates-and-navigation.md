# Panel updates, navigation, plugin management and diagnostics Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show the result of the last signed update check in the Quick Access Menu, and reorganize the
panel around explicit Plugins and ZeroDeck areas without granting the UI new privileges.

**Architecture:** `zerodeckctl update --check-only` persists a small versioned document
(`state/update-check.json`) whenever it verifies the signed catalog. `zerodeckd` reads that document
and answers the read-only `zerodeck/update_status` WebSocket route, which returns the installed
identity plus the last check. The panel polls the route with the CEF readiness probe and renders
Updates and Diagnostics sections; install, channel changes and rollback stay in the CLI.

**Tech Stack:** Rust (updater, server, protocol), TypeScript + React (panel), `node:test`,
`just` inside the pinned Docker image.

**Spec:** [2026-12-02-panel-updates-and-navigation design](#approved-design)

## Global Constraints

- No new dependency and no new `unsafe`; `zerodeck-protocol` keeps zero internal dependencies.
- Update status is read-only from the UI: no network fetch, download, activation, restart or
  channel change may be triggered by opening the panel.
- The persisted document and the route carry only version, digest, channel, timestamps and coarse
  failure codes. No paths, tokens or raw error text.
- A missing, malformed or expired check must never render as "up to date".
- Panel copy stays in the existing Brazilian-Portuguese/English mixed convention of the repository:
  labels in Portuguese, protocol names unchanged.
- All checks run through `just check`; frontend changes also run `biome check`, `tsc --noEmit` and
  `node --test`.

## Approved design

- **Updates:** the panel shows the running version, the channel of the last check, the eligible
  release (if any), when the check ran and whether its authorization is still valid.
- **Navigation:** the panel has `Plugins` and `ZeroDeck` areas. `ZeroDeck` holds Updates and
  Diagnostics and works with zero plugins installed.
- **Plugin management:** selecting a plugin opens its detail. Management actions (enable/disable,
  reload, move) live in a collapsed native `details` section so opening a plugin and managing it are
  separate actions.
- **Diagnostics:** daemon readiness, Steam integration state, safe mode and Python-host readiness,
  plus per-plugin frontend/backend failures and worker resources. A diagnostics failure never
  breaks the rest of the panel.
- **Focus:** closing the panel returns focus to the element that had it; the panel exposes a visible
  focus ring and the plugin list is vertical.

## Review Focus

- The timer that runs `update --check-only` is packaged but not enabled by bootstrap; the panel must
  not imply that automatic checks are on.
- A check snapshot from a different channel must be labelled with its own channel, not the daemon's.
- A malformed or schema-unknown snapshot must show "unavailable", never an empty "up to date".
- The plugin selection must survive reconnect and inventory refresh, and fall back to the list when
  the plugin disappears.
- Opening the ZeroDeck area with no plugins must render Updates and Diagnostics.

---

### Task 1: Persist the signed update check

**Files:**
- Create: `crates/zerodeck-protocol/src/update.rs`
- Modify: `crates/zerodeck-protocol/src/lib.rs`
- Create: `crates/zerodeck-updater/src/update_check.rs`
- Modify: `crates/zerodeck-updater/src/main.rs`
- Modify: `crates/zerodeck-updater/src/lib.rs`

**Interfaces:**
- Produces: `zerodeck_protocol::update::{UpdateStatus, AvailableUpdate, UpdateOutcome, UPDATE_STATUS_SCHEMA}`
- Produces: `zerodeck_updater::update_check::{UpdateCheckStore, record_check}`

- [x] Write failing protocol and updater tests (round trip, atomic write, absent read).
- [x] Add the protocol document with `schema`, `checked_at`, `channel`, `outcome`, `available`
  (`version`, `digest`, `channel`), `valid_until` and `failure`.
- [x] Write the snapshot after a successful `update --check-only`; on catalog failures record only a
  coarse code, and keep the previous snapshot for local errors (lock, I/O, unsafe root).
- [x] Verify with `cargo test -p zerodeck-protocol update && cargo test -p zerodeck-updater update_check`.

### Task 2: Serve the status to the panel

**Files:**
- Modify: `crates/zerodeck-server/src/state.rs`
- Create: `crates/zerodeck-server/src/update_status.rs`
- Modify: `crates/zerodeck-server/src/lib.rs`
- Modify: `crates/zerodeck-server/src/ws/dispatch.rs`
- Modify: `crates/zerodeckd/src/main.rs`

**Interfaces:**
- Consumes: `zerodeck_protocol::update::UpdateStatus`
- Produces: `zerodeck_server::{UpdateCheckRead, read_update_check}` and the
  `zerodeck/update_status` route returning
  `{ "installed": { "version", "build_id", "safe_mode", "python_host_ready" }, "update": { "outcome", "checked_at", "channel", "valid_until", "available", "failure" } }`.

- [x] Write failing tests for missing, malformed and valid snapshots, and for the route being
  replay-safe (upgrade authentication is covered by the existing WS tests).
- [x] Read the snapshot at call time; map absent to `never` and invalid to `unreadable`.
- [x] Pass the update root from `ZERODECK_UPDATE_ROOT` via `ServerConfig::update_status_path`.
- [x] Verify with `cargo test -p zerodeck-server update_status`.

### Task 3: Rebuild the panel

**Files:**
- Modify: `frontend/src/qam/view.ts` (helpers `describeUpdate`, `formatCheckedAt`)
- Modify: `frontend/src/qam/app.ts`
- Modify: `frontend/tests/qam-view.test.ts`

**Interfaces:**
- Consumes: `zerodeck/update_status` reply.
- Produces: `describeUpdateStatus`, `formatBytes`, `UpdateEntry`, `DaemonInfo`.

- [x] Write failing panel tests: system tab without plugins, updated plugin list, collapsed
  management, update available/never/expired, ordering boundaries, diagnostics failures.
- [x] Add the tabs, vertical list, detail view, management `details`, Updates and Diagnostics.
- [x] Poll `zerodeck/update_status` (which also carries the installed identity) with the existing five-second read-only poll.
- [x] Restore focus on close and add a visible focus ring.
- [x] Verify with `pnpm exec biome check . && pnpm exec tsc --noEmit && node --test tests/`.

### Task 4: Documentation and full verification

**Files:**
- Modify: `README.md`
- Modify: `deploy/update/RELEASE.md`
- Modify: `docs/architecture/wire-protocol.md`
- Modify: `docs/architecture/plugin-frontend-abi.md`
- Modify: `docs/architecture/compatibility-matrix.md`

- [x] Document `state/update-check.json`, the route, the panel areas and the read-only boundary.
- [x] Refresh the README capabilities, roadmap and FAQ with a small number of emojis.
- [x] Run `just check` and keep the exit status.
