# 0008 — The page reports its runtime to the CEF supervisor

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The supervisor could only tell whether an injected page connected, timed out or crashed. A Steam
client whose UI runtime (Webpack, preinstalled globals or native ES modules) this loader build cannot
bootstrap looked like repeated bootstrap failures: the page never confirmed, the failure budget
tripped, and the daemon entered safe mode. The panel then disappeared for a reason that is really a
client capability mismatch, and a later Steam update could not clear it without an operator reset.

## Decision

`frontend/bootstrap.js` (and the module bootstrap it loads) reports one outcome per injection
attempt to `POST /cef/bootstrap`: `ready`, `incompatible` or `failed`, with the detected strategy and
a bounded reason. The report carries the daemon instance, CEF target and attempt id, and the daemon
rejects any report that does not match the current attempt. The route is a mutating endpoint and
therefore requires `X-Decky-Auth`.

An `incompatible` report moves the machine to a distinct `incompatible` phase:

- It does not add to the rolling failure budget and never triggers safe mode on its own.
- The diagnosis is cleared when the CEF target or its WebSocket URL changes (Steam restarted or
  recreated the page) and re-probed after `CefTiming::incompatible_probe` (60 s by default), so a
  client update can recover without restarting the daemon.
- A later report for an old attempt is stale; an `incompatible`/`failed` report that arrives after
  the panel is already active is ignored. A duplicated `incompatible` report for the same page is
  idempotent.
- `/cef/status` exposes `client.runtime`, `client.strategy` and `client.reason`, plus a stable
  top-level `reason_code` for discovery, attachment, confirmation and supervision outcomes.
  Discovery distinguishes a refused endpoint (`debugger_unavailable`) from a timeout
  (`debugger_timeout`) and a reachable endpoint with no eligible `GamepadUI` target
  (`no_eligible_context`). `environment.cef_marker` reports the marker's existence separately from
  the Steam PID and from the debugger connection, and reports `invalid` when the path exists but is
  not a regular file rather than treating it as enabled.
  `doctor` prints them under `steam integration`, including the top-level reason and a next action
  derived from the code, so a reachable Steam client with an unreachable debugger is not reported
  as merely `waiting_for_steam`.
- Missing Steam, a missing marker, an unreachable debugger and a missing target are expected
  prerequisites: they never consume the injection failure budget or enter safe mode. The
  supervisor re-probes them on its normal discovery interval.

## Consequences

- An unsupported client shows a diagnostic instead of safe mode; the fallback banner still loads.
- A transient loader failure keeps the existing backoff/safe-mode behaviour (`failed` outcome).
- The failure budget now measures loader failures, not page capability.
- The route adds no new trust boundary: it is loopback-only, token-protected and bound to an
  attempt the supervisor created.
- A client that never reloads is re-probed periodically; the probe does not load React or plugins.

## Status

Accepted.
