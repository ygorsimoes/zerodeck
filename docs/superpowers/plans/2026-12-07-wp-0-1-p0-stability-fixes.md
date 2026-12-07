# WP-0.1 P0 Stability & Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Resolve all P0 runtime, permission, IPC, CEF re-injection, QAM UI, and updater stability bugs identified in the codebase audit on a dedicated branch from `main`.

**Architecture:** Each fix addresses a concrete defect across five layers (`zerodeck-platform`, `zerodeck-plugin-host`, `zerodeck-cef`, `zerodeck-core`/`zerodeck-server`, `zerodeck-updater`, and `frontend/`) using strict RED-GREEN TDD and existing workspace abstractions without altering wire compatibility or security invariants.

**Tech Stack:** Rust 1.100.0 (Edition 2024, `tokio`, `axum`, `rustix`), TypeScript 7 (`react`, `node:test`, `jsdom`), Docker-first `just check`.

## Global Constraints

- Clean-room MIT code only; no GPL code copied.
- Workspace lints (`clippy::pedantic` `-D warnings`, `rustfmt.toml`, `#![forbid(unsafe_code)]` outside `zerodeck-plugin-host`).
- Security invariants preserved: `SafePath`, `atomic_write`, `0700`/`0711`/`0600` bounds, constant-time auth, loopback `Host` guard.
- Frontend uses `pnpm` + `@biomejs/biome` (`biome.json`) + `tsc --noEmit` + `node --test`.
- Do not modify `Dockerfile`, `compose.yaml`, `justfile`, `.github/**`, or bump versions manually.

## Review Focus

- Under `UMask=0077` as `root`, creating `/run/zerodeck/ipc/<uid>` or `settings/`/`data/`/`logs/` before any unprivileged plugin runs must still allow `host_user` traversal without granting write access to root-owned directories.
- Concurrent native backend spawns or restarts under `host_user` must never collide on socket path, unlink another plugin's socket, or accept connections from an unrelated UID/PID.
- Late-executing stale CEF injection bundles must remain rejected via `isSuperseded()`, while an already-active bundle receiving `zerodeck:cef-attempt` must adopt the new `{instance, context, attempt}` and stop the `safe_mode` deadlock.
- `zerodeckctl uninstall` must never delete `~/.local/bin/zerodeck`, shell PATH blocks, or `.desktop` files when cancelled or when no installation exists.
- `expected_version` in `installer.rs` must still succeed when `package.json` omits `version` (existing contract in `crates/zerodeck-core/src/tests/installer.rs:446`).

---

### Task 1: Fix `ensure_owned_dir` intermediate directory permissions under `UMask=0077`

**Files:**
- Modify: `crates/zerodeck-platform/src/privilege.rs:257-322`
- Modify: `crates/zerodeck-plugin-host/src/supervisor.rs:1355-1369`
- Test: `crates/zerodeck-platform/src/lib.rs` (unit tests) and `crates/zerodeck-plugin-host/src/supervisor.rs` (unit/privileged tests)

- [ ] **Step 1: Write failing test for `ensure_owned_dir` intermediate directory mode**
  Test that creating a nested path with `mode: Some(0o711)` applies traversable permissions (`0o711`) to newly created intermediate parent directories even under `umask(0o077)`.
- [ ] **Step 2: Run test to verify it fails**
  Run: `cargo test -p zerodeck-platform ensure_owned_dir`
- [ ] **Step 3: Implement intermediate dir `fchmod` in `ensure_owned_dir` and traversable base dirs in `ensure_plugin_dirs`**
  In `crates/zerodeck-platform/src/privilege.rs`, when `mode` is `Some(perms)`, apply `fchmod` with `perms | 0o711` (or `perms` when `owner == Some((0, 0))` / `perms`) on newly created intermediate directories in `missing`. In `crates/zerodeck-plugin-host/src/supervisor.rs:ensure_plugin_dirs`, ensure `settings_dir()`, `data_dir()`, and `logs_dir()` are created traversable (`0o755` if missing) before creating `<dir>`.
- [ ] **Step 4: Run tests to verify pass**
  Run: `cargo test -p zerodeck-platform -p zerodeck-plugin-host`
- [ ] **Step 5: Commit**

### Task 2: Isolate native backend sockets per plugin/spawn and verify `SO_PEERCRED`

**Files:**
- Modify: `crates/zerodeck-plugin-host/src/supervisor.rs:1263-1450`
- Test: `crates/zerodeck-plugin-host/src/supervisor.rs`

- [ ] **Step 1: Write failing test for unique native socket naming and `SO_PEERCRED` validation**
- [ ] **Step 2: Run test to verify it fails**
- [ ] **Step 3: Implement per-spawn unique socket filename in `spawn_native_worker` and `peer_cred()` verification (`uid` + `pid` when available) after `listener.accept()`**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 3: Fix `QueuedBytes::reserve` lost-wakeup race and `queued_bytes` leak on stopped worker

**Files:**
- Modify: `crates/zerodeck-plugin-host/src/supervisor.rs:379-398,640-655`
- Test: `crates/zerodeck-plugin-host/src/supervisor.rs`

- [ ] **Step 1: Write failing test for `QueuedBytes` concurrent reserve/release and `call_method` release on closed pending map**
- [ ] **Step 2: Run test to verify it fails**
- [ ] **Step 3: Pin and enable `self.notify.notified()` before loading `self.used` in `QueuedBytes::reserve`; release `queued_len` when `pending.closed` is true**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 4: Fix CEF re-injection `safe_mode` deadlock and stale `Active` `reason_code`

**Files:**
- Modify: `frontend/src/cef-attempt.ts`
- Modify: `frontend/src/index.ts:38-180`
- Modify: `crates/zerodeck-cef/src/state.rs:599-610`
- Test: `frontend/tests/cef-attempt.test.ts`, `crates/zerodeck-cef/src/state.rs`

- [ ] **Step 1: Write failing tests for `adoptCefAttempt` in `cef-attempt.test.ts` and `Active` `reason_code` clearing in `crates/zerodeck-cef/src/state.rs`**
- [ ] **Step 2: Run tests to verify they fail**
- [ ] **Step 3: Implement `adoptCefAttempt`, update `frontend/src/index.ts` to adopt `zerodeck:cef-attempt` `detail`, sync `window.__zerodeckBootstrap`, remove `#zerodeck-fallback` in `start()`, and clear `reason`/`reason_code` in `CefMachine::on_tabs` when `Active`**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 5: Fix QAM UI bugs (false ESM error, startup focus steal, global Escape, CSS `aria-selected`, component mount)

**Files:**
- Modify: `frontend/src/qam/app.ts:109-140,264-298`
- Modify: `frontend/src/qam/view.ts:286,549-555`
- Test: `frontend/tests/qam-view.test.ts`, `frontend/tests/qam-interaction.test.ts`

- [ ] **Step 1: Write failing tests for `QamApp` (no focus steal on initial closed mount, `Escape` ignored when closed) and `QamView` (no false error when ESM succeeds, `[aria-selected="true"]` CSS)**
- [ ] **Step 2: Run tests to verify they fail**
- [ ] **Step 3: Update `qam/app.ts` (`wasOpen` ref, `openRef` for `Escape`, `createElement(QamView, ...)`) and `qam/view.ts` (`[aria-selected="true"]`, non-error hint on successful ESM)**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 6: Fix `LegacyPluginApi.callServerMethod`, `handle_plugin_relative_file` `403`, and `.DS_Store` archive unwrap

**Files:**
- Modify: `frontend/src/decky/api.ts:444-446`
- Modify: `crates/zerodeck-server/src/routes/static_files.rs:127-132`
- Modify: `crates/zerodeck-core/src/installer.rs:1546-1555`
- Test: `frontend/tests/decky-api.test.ts`, `crates/zerodeck-server/src/tests/`, `crates/zerodeck-core/src/tests/installer.rs`

- [ ] **Step 1: Write failing tests for legacy `callServerMethod`, `PathEscape` returning `403` on `/plugins/<name>/<file>`, and `.DS_Store` alongside wrapper dir**
- [ ] **Step 2: Run tests to verify they fail**
- [ ] **Step 3: Implement fixes in `api.ts`, `static_files.rs`, and `installer.rs`**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 7: Fix `zerodeck-updater` `0o600` state modes, `uninstall` confirmation ordering, `logs` units, and `min_updater` message

**Files:**
- Modify: `crates/zerodeck-updater/src/schema.rs:1-70`
- Modify: `crates/zerodeck-updater/src/state.rs:190-270`
- Modify: `crates/zerodeck-updater/src/catalog.rs:523-549`
- Modify: `crates/zerodeck-updater/src/main.rs:788-805,1090-1140,2050-2062`
- Test: `crates/zerodeck-updater/tests/cli.rs`, `crates/zerodeck-updater/tests/catalog.rs`, `crates/zerodeck-updater/src/state.rs`

- [ ] **Step 1: Write failing tests for `0o600` `UpdateState`/`CatalogState` persistence, `logs` units, and `min_updater` blocked reporting**
- [ ] **Step 2: Run tests to verify they fail**
- [ ] **Step 3: Implement `Schema::MODE` (`0o600` for `UpdateState`/`CatalogState`), move `cleanup_user_integration_as_sudo_user` after `plan_uninstall` + confirmation, include `zerodeck-apply.service` and `zerodeck-recovery.service` in `journal_arguments`, and report `min_updater` requirement**
- [ ] **Step 4: Run tests to verify pass**
- [ ] **Step 5: Commit**

### Task 8: Full verification and PR creation

- [ ] **Step 1: Run `just check` and `just test-privileged`**
- [ ] **Step 2: Push `fix/wp-0-1-p0-stability` and open PR with `.github/pull_request_template.md`**
