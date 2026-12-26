# 0002 — Bound plugin calls without retrying them

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The supervisor awaited a worker reply without a deadline, so one stuck method occupied the caller
and its admission slot forever. Unbounded call concurrency and IPC queueing let a plugin or client
also grow memory and starve other work. A timeout does not prove the Python method stopped.

## Decision

Every call runs under an end-to-end deadline. `ServerConfig::rpc_timeout` (60 s, from
`ZERODECK_RPC_TIMEOUT_SECS`) starts when a WebSocket call is admitted or a legacy HTTP call begins,
and covers the per-connection slot, the global slot, worker readiness, the per-plugin slot, IPC byte
reservation, queueing and the reply. `SupervisorConfig::call_timeout` applies the same budget from
the supervisor's entry to the plugin slot, worker readiness, byte reservation, IPC write and reply.
Install and uninstall administration calls use a separate 30-minute budget
(`ServerConfig::install_timeout`): cancelling a large download/extraction at the plugin-call deadline
could leave a running worker and in-memory inventory disagreeing with the restored tree. On expiry a
plugin call receives `CallTimeoutError` (WebSocket) or `504` (legacy HTTP).

Admission and resource use are bounded at each layer:

- One WebSocket connection runs at most 64 calls at once and queues at most 1024 more; beyond that,
  a call is rejected with `TooManyPendingCalls`. At most 256 calls run across all connections.
- One plugin runs at most 16 calls at once by default (`SupervisorConfig::max_concurrent_calls`);
  extra calls wait for a slot inside the same deadline.
- One plugin may have at most 8 MiB of caller IPC bytes waiting in its writer queue by default
  (`SupervisorConfig::max_queued_call_bytes`). A call whose encoded IPC line exceeds 4 MiB is
  rejected with `CallTooLarge` before entering the queue.
- Waiters are removed by an RAII guard on every exit path, including cancellation by an outer
  deadline. Byte reservations are released the same way, so a late reply is ignored rather than
  retained until the worker exits.
- The Python host dispatches at most 32 IPC calls concurrently by default (`--max-in-flight`) and
  reserves a slot before reading the next line, applying backpressure instead of accumulating
  unbounded tasks.

The worker keeps running after a timeout, and the loader never retries a mutating call
automatically.

## Consequences

- A stuck plugin no longer wedges the daemon; the panel shows the error.
- A saturated connection rejects new calls immediately; global or per-plugin saturation waits until
  the call deadline and then times out.
- Memory and task growth are bounded, and oversized calls fail before they consume queue capacity.
- Byte backpressure can surface as a timeout under sustained load; that is a resource decision, not
  a retry.
- The method may still run and produce side effects after the caller sees the timeout.
- `FULL_SYNC` keeps its at-most-once replay rule; a timed-out call is not replayed.

## Status

Accepted; revised in place to record end-to-end deadlines and resource budgets.
