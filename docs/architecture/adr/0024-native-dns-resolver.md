# 0024 — Keep the native async DNS resolver shim (`dns_native`)

## Context

`packages/runtime/gateway_fetch` opens outbound HTTP/HTTPS connections inside the daemon's
non-blocking reactor loop. Before connecting, it resolves hostnames and passes every returned IP
address through `packages/platform/network_policy` (`validate_and_pin`) to prevent SSRF and DNS
rebinding. Because libc `getaddrinfo(3)` can block for seconds on unresponsive resolvers, DNS
lookups must run off the reactor thread and support cancellation when a request times out or is
aborted.

`packages/platform/dns_native` implements this contract with a 415-line C shim (`dns_native.c`,
listed in `apps/policy/graph.blood` `allowed_c_shims`). It provides:

- Non-blocking `zc_dns_resolve_start`, `zc_dns_resolve_poll`, and `zc_dns_resolve_cancel` entry
  points behind the `DnsClient` service (`DisabledDns` layer for tests).
- A fixed pool of 4 detached worker threads (`ZC_DNS_POOL_WORKERS = 4`) and a bounded waiting queue
  of 64 jobs (`ZC_DNS_QUEUE_CAP = 64`), returning an explicit error when the queue is full instead
  of spawning unbounded threads.
- Cooperative cancellation under mutex: queued jobs are unlinked immediately and free their queue
  slot; in-flight `getaddrinfo` jobs discard their result and return the worker when the libc call
  returns (avoiding unsafe `pthread_cancel`).
- `AF_UNSPEC` / `SOCK_STREAM` lookups with `AI_ADDRCONFIG` (plus a single fallback retry without
  `AI_ADDRCONFIG` for loopback-only container environments), deduplication, and a strict 64-record
  per-job cap (`recs[64 * 17]` bytes, where each record encodes address family plus raw IPv4/IPv6
  bytes).
- No socket opening, no dialing, and no global caching — every result is validated and pinned by
  `network_policy` before connecting.

Blood `0.0.28` exposes `std.sys.Dns.resolve(host: str) -> Vec<str>`, which is synchronous only and
provides no non-blocking handle, queue bound, or cancellation API (audit area F `EXT-26`).

## Decision

- **Keep `packages/platform/dns_native` and its `dns_native.c` shim** for all production DNS
  resolution (`EXT-26`).
- Do **not** call synchronous `std.sys.Dns.resolve` on the daemon reactor thread or wrap it in
  unbounded background threads.
- Retain `dns_native.c` in `allowed_c_shims` and the narrow `allow_ffi_exceptions` edge from
  `packages/runtime/gateway_fetch` to `dns_native` in `apps/policy/graph.blood`.

## Revisit triggers

Re-open this decision when **either** of the following is true:

1. Blood's `std.sys.Dns` adds an async/pollable, cancellable resolver handle compatible with the
   daemon reactor (or a bounded, cancellation-aware task pool in `std.tasks` proven not to leak
   blocked OS threads under stalled lookups).
2. `std.sys.Dns` preserves raw deduplicated IPv4/IPv6 results, loopback-container fallback
   behavior matching `AI_ADDRCONFIG` retry, and a bounded record cap so `network_policy` pinning
   remains unchanged.

## Consequences

- `dns_native.c` (415 lines, linking `pthread`) remains an audited, maintained C shim inside
  `packages/platform/dns_native`.
- Reactor latency stays insulated from slow or unreachable DNS servers, and concurrency/memory
  stay bounded (4 workers, 64 queued jobs, 64 records per job).
- `gateway_fetch` keeps explicit cooperative cancellation without waiting on `getaddrinfo` during
  request teardown.

## Status

Accepted. Records audit decision `EXT-26`.
