# 0007 — Compiled native plugin backends use a private socket

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

Decky plugin backends are normally Python modules loaded by the worker host. A compiled backend can
avoid the interpreter and per-plugin Python memory, but it must not widen the privileged or
filesystem boundary of the loader. The public ecosystem contract for native backends is a
newline-delimited JSON stream over a Unix socket named by `DECKY_PLUGIN_SOCKET`.

## Decision

`plugin.json` may declare `"backend": "<relative executable path>"`. Discovery validates that the
path is relative, contains no `..`, NUL or backslash, has no symlink component, and ends at a
regular executable file inside the plugin directory. A manifest that combines `backend` with the
`root` flag is rejected; the loader never `execve`s plugin-controlled code as root.

A valid backend makes the plugin non-passive. For a root daemon running the plugin as the host user,
the supervisor binds `plugin.sock` in a root-owned `0711` directory outside the plugin's writable
data tree, then makes the socket `0600` owned by that user. An unprivileged daemon keeps the socket
in the plugin's `0700` data directory. The path-based permission change is safe because the parent
cannot be renamed by the plugin user. The supervisor launches the executable with
`env_clear()`, the sanitized `DECKY_*` environment, `current_dir` inside the plugin, a null stdin,
piped stdout/stderr, `kill_on_drop`, its own process group, the parent-death signal, and the same
uid/gid drop as a Python worker. The socket path is passed as `DECKY_PLUGIN_SOCKET`; the loader
never falls back to a predictable `/tmp` path if the path is too long.

Calls, replies and events reuse the existing pending-call, timeout, byte-budget and shutdown
machinery. The public SDK has no equivalent of the Python host's `StartupProbe`, so a native worker
is confirmed after its connection is accepted and a short liveness observation still finds the
process alive. A connect-then-exit backend is therefore not confirmed. `_unload`/`_uninstall`
follow the SDK contract: a control frame with `{"uninstall":true}`, then EOF, then process-group
termination after the shutdown grace period.

## Consequences

- A native backend no longer requires the packaged Python host at startup.
- Loader-managed RPC limits and crash-loop supervision apply unchanged.
- Readiness is weaker than a Python worker's two-probe observation; a backend that connects before
  it can serve calls will be reported ready. This is a documented SDK limitation, not a silent
  guarantee.
- Native plugins cannot be `root` plugins; that requires the separate privileged-helper design.
- The socket path must fit the platform's Unix-socket limit, or the launch fails closed.

## Status

Accepted.
