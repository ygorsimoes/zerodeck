# 0002 — Bound plugin calls without retrying them

## Context

The supervisor awaited a worker reply without a deadline, so one stuck method occupied the caller
and its admission slot forever. A timeout does not prove the Python method stopped.

## Decision

Every call runs under `SupervisorConfig::call_timeout` (60 s, `ZERODECK_RPC_TIMEOUT_SECS`). On
expiry the waiter is dropped and the caller receives `CallTimeoutError` (WebSocket) or `504` (legacy
HTTP). The worker keeps running, and the loader never retries a mutating call automatically.

## Consequences

- A stuck plugin no longer wedges the daemon; the panel shows the error.
- The method may still run and produce side effects after the caller sees the timeout.
- `FULL_SYNC` keeps its at-most-once replay rule; a timed-out call is not replayed.

## Status

Accepted.
