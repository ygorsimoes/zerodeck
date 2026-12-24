# 0024 — Blood lifecycle persistence matches Rust; admin plans keep documented strict checks

## Context

The Blood lifecycle port mirrors frozen persisted contracts and Rust recovery/validation oracles.
Review found several places where Blood either invented wire values (recovery journal phases) or
tightened behaviour without recording the change. The journal, state, backup, trust, activation,
host and recovery adapters were aligned with their Rust oracles. One set of deliberate tightenings
remains in the pure admin plan package (`packages/lifecycle/admin/plan.blood`):

- `valid_plan` rejects `now_ns < created_at_ns` (`ClockRollback`) and requires
  `expires_at_ns > now_ns`; the protocol validator only checks `created_at > now + 300` and
  `expires_at > now`.
- `valid_plan` rejects a lifetime longer than `PLAN_WINDOW_NS` (300 s) and a plan whose
  `expires_at_ns <= created_at_ns`; the protocol validator rejects only `expires_at <= created_at`.
- `authorize` rejects a second authorization with `AlreadyAuthorized`; the Rust store overwrites
  `authorized_at` on every call.

## Decision

- `CheckUpdates` is accepted with the protocol's closed channel validation and source/anchor
  rejection, matching `zerodeck-protocol/src/admin.rs:339-392`.
- The clock/future-timestamp check, 300 s maximum lifetime and single-authorization rule are kept
  as intentional Blood hardening. Blood callers that need Rust's overwrite behaviour must create a
  fresh plan; the QAM flow never re-authorizes an already authorized plan.

## Consequences

- Persisted plans accepted by Rust with a future `created_at` (within +300 s), a lifetime over
  300 s, or a re-authorization will be refused by the Blood decision model; this is fail-closed and
  cannot widen privileges.
- Any future change to these rules requires updating this ADR and the boundary tests in
  `packages/lifecycle/admin/window_tests.blood`.

## Status

Accepted
