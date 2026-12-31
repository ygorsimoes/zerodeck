# ZeroDeck threat model

This document records what ZeroDeck protects, who it trusts, and which guarantees stop where. It is
the reference for security reviews and for deciding whether a proposed change needs hardening. The
security policy and disclosure process are in [`SECURITY.md`](../../SECURITY.md); the wire contracts
are in [`wire-protocol.md`](wire-protocol.md).

## Scope

In scope:

- `zerodeckd` (HTTP/WebSocket server, plugin manager, installer, CEF supervisor)
- the out-of-process Python plugin workers and the `socketpair()` IPC between them and the daemon
- the `@zerodeck/frontend` bundle injected into Steam's CEF page and the plugin frontends it loads
- `zerodeckctl` (managed install, update, rollback, privileged plugin adoption)
- the release and update pipeline that produces and signs these artifacts

Out of scope (see [Out of scope](#out-of-scope)): kernel, firmware and physical attacks; a
compromised Steam client or root account; arbitrary network exposure of the daemon.

## Assets

| Asset | Why it matters |
|---|---|
| Plugin code and its `settings/` and `data/` | Integrity of what runs; user data accumulated by plugins |
| User's home directory and Steam files | Reachable by any process running as the device user |
| Steam UI session | The loader injects code into the page that renders it |
| Ephemeral auth token | Authorizes mutating daemon routes, including plugin install |
| Update trust root (`/etc/zerodeck/trusted-root.json`) and the release signing key | Whoever controls them controls root-level code on every installation |
| Daemon availability | A plugin must not be able to wedge the loader |

## Actors and trust

| Actor | Trust | Notes |
|---|---|---|
| Steam UI page (`https://steamloopback.host`) | Trusted | It loads plugin frontends, so **plugin JavaScript runs with this trust**. |
| Device owner / local unprivileged user | Trusted | Can read `/auth/token` on loopback; the token is not a boundary against them. |
| Any other process running as the same user | Treated as the user | Including a compromised plugin backend. |
| Plugin author | Untrusted | Code runs as the unprivileged user; `"root"` plugins are a deliberate operator decision. |
| Remote web page in a browser | Untrusted | Must not be able to use the loopback API or read its token. |
| Update/download host | Untrusted | Can serve bytes, cannot choose them. |
| Compromised maintainer account or CI job | Partially trusted | Mitigated by protected `main`, restricted signing environment, immutable releases. |
| Root / kernel / systemd | Trusted | The daemon runs as a systemd service and relies on the OS boundary. |

## Trust boundaries

```mermaid
flowchart LR
    Web["Remote web page<br/>(untrusted)"] -. "CORS + Host guard" .-> Daemon
    Steam["Steam CEF page<br/>steamloopback.host<br/>(trusted)"] <-->|"HTTP/WS + token"| Daemon["zerodeckd<br/>(root under systemd)"]
    Steam --> PluginFE["Plugin frontends<br/>(same page trust)"]
    Daemon <-->|"JSON lines<br/>socketpair"| Worker["Plugin worker<br/>(unprivileged uid)"]
    Worker --> PluginFS[("plugins/, settings/, data/")]
    Daemon --> Jail[("SafePath jail")]
    Daemon --> AdminPlan[("state/admin-plan.json<br/>0600 root")]
    AdminPlan --> AdminUnit["zerodeck-admin.service<br/>(root oneshot)"]
    Authorizer["OS authorizer / Polkit wrapper<br/>(outside the Steam page)"] --> AdminPlan
    Updater["zerodeckctl<br/>(root, offline)"] --> Signed[("signed channels<br/>+ trusted root")]
    Updater --> PluginRoot[("root-owned plugin store")]
    ReleaseCI["Release CI<br/>(signing env)"] --> Signed
```

The important consequences:

- Crossing from the Steam page into the daemon is an authorization boundary for **web pages**, not
  for local processes: the token is handed to any local client that asks `/auth/token`.
- Crossing from the daemon into a worker is a privilege boundary (`uid`/`gid` drop), not a sandbox
  boundary: the worker still runs as the device user with the user's filesystem and network access.
- Crossing from a plugin frontend into the page is not a boundary at all: plugin JavaScript shares
  the page with the loader and Steam's globals.
- The root-owned plugin store and the signed update channel form the boundary for privileged code.
- QAM administration is not authorized by the page token or by a React confirmation. A plan is a
  typed, expiring, single-use document; the root service requires `authorized_at` from an
  OS-mediated authorizer outside the Steam page. The default is `cli-only`.

## Threats and mitigations

| # | Threat | Mitigation | Residual risk |
|---|---|---|---|
| 1 | A remote web page asks `/auth/token` or drives the API through DNS rebinding | `Host` loopback guard; CORS restricted to `https://steamloopback.host`; mutating routes require `X-Decky-Auth` (or `?auth=` only for `/ws` and `/fetch`); traversal tokens rejected before routing | A browser extension or a local process is not stopped |
| 2 | A local process reads the token and installs code | Accepted: a same-user process can already run code as the user | Not mitigated |
| 3 | Plugin archive escapes its directory (Zip-Slip, symlink, absolute path, oversized entry) | `enclosed_name()`, entry and size limits, symlink rejection, staged extraction, `0755`/`0644` permissions, atomic swap | A malicious plugin placed directly on disk by the user bypasses archive checks |
| 4 | A plugin reads or writes files outside its own directory | `SafePath` jails static, asset, data and picker routes | Workers are not sandboxed: they can open any file the user can read and any path the user can write |
| 5 | A symlink is swapped between path validation and file open | On Unix, `SafePath.open` (`packages/platform/storage/safe_path.blood:352`) walks each component with `openat` and `O_NOFOLLOW`, pins the root device/inode, and serves metadata and bytes from the opened descriptor | Hardlinks and plugin-owned writable trees remain outside the jail's guarantees; a hardlink can still name an inode outside the root |
| 6 | Plugin frontend reads the token or calls Steam internals | None: it runs in the trusted page and must, by contract, call the loader API | Plugin frontends are as powerful as the loader UI. Treat a malicious frontend as a page compromise |
| 7 | Plugin backend escalates to root | `uid`/`gid` drop unless `plugin.json` declares `"root"`; root plugins start only from a root-owned, non-symlinked tree checked on every launch (including restarts); the authenticated UI cannot install, replace or remove `"root"` code | A `"root"` plugin is root. Only adopt reviewed archives |
| 8 | A compromised update host substitutes an archive or replays an old channel | Ed25519-signed channels; pinned trusted root outside the generation; size and digest in the signed document; immutable releases; build-provenance attestations; `min_updater`; channel and descriptor metadata is authenticated with the pinned root before renewal, including a monotonic authenticated `sequence`, so a writer without the key cannot get tampered data re-signed; qualification evidence is bound to the source SHA/ref, release id and release asset digests; release planning ignores preview tags and mutable releases; channel signing runs only from protected `main`; preview uploads are bound to the signed descriptor; symlinked metadata paths are rejected; the installer verifies the pinned helper, signed manifest and both archives before mutation, preflights disk space, and records an authenticated generation inventory that upgrades/previews verify before activation; Python workers disable bytecode writes so normal runtime cannot invalidate the inventory; offline rollback uses a retained generation | Whoever can sign, or modify `main` and read signing secrets, can ship root code |
| 9 | `/fetch` or a plugin install is used for SSRF | `OutboundHttpPolicy`: loopback and link-local/metadata ranges blocked, DNS-rebinding pinning, redirect limits, sensitive-header stripping, per-hop checks | Upstream servers still see the request; the policy is not a general-purpose egress firewall |
| 10 | A plugin call hangs and wedges the daemon | End-to-end deadline starts at call admission (`contracts.limits.RPC_TIMEOUT_NS`, 60 s) and covers local and global slot waits, worker readiness, the per-plugin slot, IPC byte reservation, queueing and the reply; expired waiters are removed by an RAII guard. `update_worker_degradation` tracks timed-out physical wire calls above `WORKER_SATURATION_HEADROOM` (`0`) and logs `worker.degraded` / `worker_hung_saturation` once after `WORKER_DEGRADED_AFTER_NS` (`5 s`) | Observability only (ADR-0002 unchanged): the method may keep running inside Python, timeouts bound the loader rather than plugin work, and no call is replayed or worker restarted automatically |
| 11 | A plugin floods the daemon or exhausts memory | Per-connection 64 in-flight + 1024 queued calls, 256 calls globally, 16 calls per plugin, 8 MiB queued caller IPC bytes per plugin, 4 MiB IPC lines, 16 MiB WebSocket messages, 32 concurrent Python dispatches; bounded WS active+detached ceiling (`DEFAULT_WS_MAX_CONNECTIONS=256`) and detach queue caps (`DEFAULT_WS_DETACH_QUEUE_MAX_ITEMS=256`, `DEFAULT_WS_DETACH_QUEUE_MAX_BYTES=16 MiB`) with `503` pre-101 / `1013 capacity exceeded` post-101 refusal and queued bytes counted in retained-byte accounting; bounded request bodies, download caps and log lines | Bounded hardening only: no global rate limit or cross-category byte reservation yet; a local process can still create many connections or cause local DoS |
| 12 | CEF injection is redirected to another debugger or page | Loopback-only debugger and WebSocket validation on the same host/port; `Runtime.evaluate` allowlist; confirmations bound to instance, target and attempt; heartbeat expiry; safe mode that does not gate `/healthz` or `/readyz` | A compromised Steam process is out of scope |
| 13 | The token leaks through logs | Request spans redact the `auth` query value; tokens are never logged | Log files are readable by the service owner |
| 14 | An update fails or is interrupted, leaving the plugin store broken | Durable `.zerodeck-install-<dir>.json` journal written before the swap with `prepared`, `published` and `confirmed` states; startup trusts the journal rather than target existence, rolls an unconfirmed candidate back to the parked tree or removes a first install, cleans up only a confirmed journal, preserves an unjournaled parked tree beside a target, and fails closed on ambiguity; reconciliation failure stops startup unless `--check-config` | Data migrations run by the new version are not rolled back with the code; an ambiguous store needs operator action |
| 15 | A native backend escapes its plugin tree or gains root | Discovery rejects absolute/traversing/symlinked/non-executable backends; `root` + `backend` is refused; the executable runs with the host uid/gid and a `0600` socket in a root-owned `0711` directory (or the plugin's `0700` data directory when the daemon is unprivileged) | A native backend is still untrusted code running as the device user, with the same filesystem/network access as a Python backend |
| 16 | A plugin or page requests a privileged QAM action | Typed closed enums; no shell/path/URL input; single-slot expiring plan; confirmed-generation/source-anchor/host-digest binding; external authorization outside the page with explicit plan confirmation; the daemon verifies the exact id, refuses a live operation lease, reserves the operation before consuming the plan and writes a root-owned apply env file; the service revalidates expiry, single use and `authorized_at`; `cli-only` default returns a handoff command; Polkit action restricted to `zerodeck-authorize admin authorize --plan <uuid>` | A plugin can consume a plan the user already authorized for its exact target; it cannot create or change authorization. This is accepted and recorded in [ADR 0022](adr/0022-qam-admin-authorization.md) |

## Guarantees by boundary

- **Daemon API:** every mutating route requires the ephemeral token; browser origins other than
  Steam's are rejected; non-loopback `Host` values are rejected. The server binds `127.0.0.1` by
  default; `load_config` rejects non-loopback `SERVER_HOST`/`--host` (anything other than
  `localhost`, `127.0.0.0/8`, or `::1`/`[::1]`) unless `ZERODECK_ALLOW_NON_LOOPBACK` is explicitly
  set to `1` or `true` (there is no separate managed-mode flag; the runtime container sets
  `ZERODECK_ALLOW_NON_LOOPBACK=1` behind its loopback-only `127.0.0.1:1337:1337` port mapping).
  Enabling a non-loopback bind is an explicit operator decision that exposes `/auth/token` to that
  network because a remote client can spoof a loopback `Host` header. A CEF
  bootstrap report is accepted only for the daemon instance, target and attempt the supervisor
  created, and its text is capped at 200 characters, so a page cannot overwrite another attempt's
  diagnosis.
- **Plugin files:** every served path and picker listing resolves inside a canonicalized root;
  served bytes and metadata come from the descriptor opened through the jail; the installer swaps a
  fully validated staging tree, journals the replacement and records its artifact digest.
- **Plugin execution:** a non-`"root"` plugin never starts as root; its environment is rebuilt from
  an explicit `DECKY_*` map rather than inherited.
- **Privileged code:** only a root-controlled plugin store, the root-only `adopt-plugin` path and
  the QAM admin service (after external authorization) change what runs as root.
- **Updates:** a generation is activated only from an immutable release whose archive matches the
  signed channel, and rollback never needs the network.

## Assumptions

- One person owns the device and the OS user account. Other processes running as that user are not
  treated as a separate security principal.
- Steam serves its UI from `steamloopback.host` and the page content is not attacker-controlled.
- Root is controlled by the operator; only root can write systemd drop-ins and `/etc/zerodeck`.
- The daemon is deployed with its default loopback bind; setting `ZERODECK_ALLOW_NON_LOOPBACK=1`
  with a non-loopback `SERVER_HOST` or publishing the container port on a non-loopback interface
  exposes the token.
- Plugin directories are writable only by the intended user, and privileged store directories only
  by root.

## Out of scope

- Kernel, firmware, hypervisor, physical-access and side-channel attacks.
- A compromised Steam client, systemd, Python interpreter or root account.
- Protecting one unprivileged plugin from another: they share a user, so one plugin can read and
  corrupt another's files and data.
- Confidentiality of files already readable by the device user, including plugin bundles and data.
- Availability against a local denial of service (connection floods, fork bombs, disk filling).
- Any deployment bound to a non-loopback interface or exposing the daemon port outside loopback.

## Residual risks to track

Hardlinks and plugin-owned writable trees remain outside the path jail's guarantees: a hardlink can
name an inode outside the root, and plugin code still has the user's full filesystem access. The
Python worker also still runs timed-out work; the deadlines and byte budgets bound what the daemon
waits for and queues, not what plugin code does after the caller gives up.

1. **No plugin sandbox.** Backends run as the user with full filesystem and network access. A
   sandbox (`bubblewrap`/seccomp or per-plugin namespaces) and a privileged-helper split are the
   long-term direction; they must be designed against the compatibility matrix before adoption.
2. **Frontend plugins share the Steam page.** There is no isolation between plugin JavaScript,
   the loader and Steam globals; a malicious frontend is a page compromise.
3. **Filesystem TOCTOU and hardlinks.** Descriptor-relative opens with `O_NOFOLLOW` close the
   symlink-swap path for files the daemon serves, but hardlinks and plugin-owned writable trees
   remain outside the jail's guarantees.
4. **Local token access is by design.** Do not describe the token as authentication against the
   local user.
5. **Timeouts do not cancel work.** The Python worker still runs a timed-out call and may still
   have side effects; the loader never retries it automatically. `worker.degraded` logs sustained
   orphaned wire calls (`> 5 s`), but does not reject new calls or restart the worker.
6. **Root plugins are root.** The ownership check protects the launch path, not the code's behavior.

## Review triggers

Update this document when a change:

- adds a route, a transport, or a new trust boundary;
- changes how the token is issued, scoped or checked;
- changes plugin privilege, launch validation or IPC;
- adds a filesystem read or write path, a download source or an archive format;
- changes the install journal, reconciliation or startup failure policy;
- changes RPC deadlines, admission limits or IPC byte budgets;
- changes CEF discovery, injection or confirmation;
- changes QAM administration, plan storage, authorization or `zerodeck-admin.service`;
- changes channel signing, trust roots or the updater's authorization model;
- introduces a sandbox, a privileged helper or a new process identity.

Security-sensitive changes should cite the threat they address or accept, and add the test that
pins the mitigation.
