# WP-0.2 Concurrency, RPC, `/fetch` & Non-Blocking I/O Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Unify HTTP/WS call admission, fix `WsSyncCache` waiter/timeout semantics, decouple long-running plugin operations with graceful shutdown, harden `WSRouter` deadlines/jitter, fix `/fetch` streaming timeouts & SSRF edges, and eliminate synchronous filesystem I/O from Tokio async worker threads.

**Architecture:** All changes preserve existing wire protocol framing, `SafePath`, `atomic_write`, and SSRF invariants while moving blocking syscalls onto `spawn_blocking`/`tokio::fs`, gating `WsSyncCache` execution slots strictly on leaders, tracking active `PluginManager` admin mutations with in-memory `operation_id` guards, and sending WS `Close` frames on daemon shutdown.

**Tech Stack:** Rust 1.100.0 (Edition 2024, `tokio`, `axum`, `reqwest`), TypeScript 7 (`node:test`), Docker-first `just check`.

## Global Constraints

- Clean-room MIT code only.
- Workspace lints (`clippy::pedantic` `-D warnings`, `rustfmt.toml`, `#![forbid(unsafe_code)]` where declared).
- Do not break existing wire contracts in `docs/architecture/wire-protocol.md`.
- Do not modify `Dockerfile`, `compose.yaml`, `justfile`, `.github/**`, or bump versions.

## Review Focus

- Joined `FULL_SYNC` waiters in `WsSyncCache` must never consume `permits` or `global_call_slots`, and a leader execution timeout must return `CallTimeoutError` to both the leader and joined waiters.
- `WSRouter` reconnect jitter must keep backoff bounded within `[0.5 * base, base]` and must not affect deterministic unit tests when a fixed `random` hook is supplied.
- `/fetch` must allow steady streaming downloads that exceed `fetch_response_timeout` while still returning `504` when upstream headers stall and closing idle streams whose chunk interval stalls.
- Blocking `std::fs` calls must not run directly on Tokio runtime threads in `static_files`, `handle_cef_status`, `spawn_cef_persistence`, `update_status`, `download_to_file`, or `uninstall_plugin`.

---

### Task 1: Unify HTTP/WS admission and fix `WsSyncCache` slot & timeout semantics
- **Files:** `crates/zerodeck-server/src/routes/legacy.rs`, `crates/zerodeck-server/src/ws_sync.rs`, `crates/zerodeck-server/src/ws/socket.rs`, `crates/zerodeck-server/src/lib.rs`
- [ ] Write failing tests for HTTP `/methods/call_plugin_method` respecting `global_call_slots`, `FULL_SYNC` waiter not holding extra semaphore permits, and leader execution timeout producing `CallTimeoutError` for joined waiters.
- [ ] Implement slot acquisition in `legacy.rs` and leader-only slot acquisition + execution-scoped timeout in `ws_sync.rs` / `ws/socket.rs`.
- [ ] Verify GREEN.

### Task 2: Graceful WebSocket shutdown & in-memory `operation_id` registry
- **Files:** `crates/zerodeck-server/src/state.rs`, `crates/zerodeck-server/src/ws/socket.rs`, `crates/zerodeckd/src/main.rs`, `crates/zerodeck-core/src/manager.rs`
- [ ] Write failing tests for WS `Close` frame on `state.begin_shutdown()`, task completion wait, and `PluginManager` rejecting conflicting concurrent operations on the same target while recording `operation_id`.
- [ ] Implement shutdown broadcast + active-task tracker in `AppState`/`ws/socket.rs`/`zerodeckd` and `OperationRegistry` in `PluginManager`.
- [ ] Verify GREEN.

### Task 3: `WSRouter` reconnect jitter, pending queue cap, and default operation deadlines
- **Files:** `frontend/src/wsrouter.ts`, `frontend/src/index.ts`, `frontend/tests/wsrouter.test.ts`
- [ ] Write failing tests for jittered reconnect delays, `maxPendingCalls` rejection when offline/flooded, and per-route/default call deadlines.
- [ ] Implement `random` + jitter, `maxPendingCalls`, and default/admin call deadlines in `WSRouter` and `index.ts`.
- [ ] Verify GREEN.

### Task 4: Fix `/fetch` streaming timeout, AWS IPv6 IMDS block, and HTTPS downgrade guard
- **Files:** `crates/zerodeck-core/src/http_policy.rs`, `crates/zerodeck-core/src/tests/http_policy.rs`, `crates/zerodeck-server/src/fetch.rs`, `crates/zerodeck-server/src/lib.rs`
- [ ] Write failing tests for `fd00:ec2::254` SSRF rejection, `https -> http` redirect refusal, and steady multi-chunk stream exceeding `response_timeout` without aborting mid-body.
- [ ] Implement header-phase + chunk-idle timeouts and IPv6 IMDS / downgrade checks.
- [ ] Verify GREEN.

### Task 5: Offload blocking filesystem I/O from Tokio async tasks
- **Files:** `crates/zerodeckd/src/main.rs`, `crates/zerodeck-server/src/routes/mod.rs`, `crates/zerodeck-server/src/routes/static_files.rs`, `crates/zerodeck-server/src/update_status.rs`, `crates/zerodeck-core/src/installer.rs`, `crates/zerodeck-core/src/manager.rs`
- [ ] Write failing/regression tests verifying `spawn_cef_persistence` skips redundant `remove_file` calls when state stays non-`safe_mode`, `update_status` reads async, and `download_to_file` / `uninstall_plugin` / `static_files` work cleanly without blocking Tokio.
- [ ] Implement `spawn_blocking` / `tokio::fs` across those paths.
- [ ] Verify GREEN via `just check`.
