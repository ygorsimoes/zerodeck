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

## Threats and mitigations

| # | Threat | Mitigation | Residual risk |
|---|---|---|---|
| 1 | A remote web page asks `/auth/token` or drives the API through DNS rebinding | `Host` loopback guard; CORS restricted to `https://steamloopback.host`; mutating routes require `X-Decky-Auth` (or `?auth=` only for `/ws` and `/fetch`); traversal tokens rejected before routing | A browser extension or a local process is not stopped |
| 2 | A local process reads the token and installs code | Accepted: a same-user process can already run code as the user | Not mitigated |
| 3 | Plugin archive escapes its directory (Zip-Slip, symlink, absolute path, oversized entry) | `enclosed_name()`, entry and size limits, symlink rejection, staged extraction, `0755`/`0644` permissions, atomic swap | A malicious plugin placed directly on disk by the user bypasses archive checks |
| 4 | A plugin reads or writes files outside its own directory | `SafePath` jails static, asset, data and picker routes | Workers are not sandboxed: they can open any file the user can read and any path the user can write |
| 5 | A symlink is swapped between path validation and file open | Canonicalize-then-open inside the jail; writable trees are plugin-owned | TOCTOU remains possible on a tree an attacker can write concurrently; evaluate `openat2`/`O_NOFOLLOW` per route as the threat evolves |
| 6 | Plugin frontend reads the token or calls Steam internals | None: it runs in the trusted page and must, by contract, call the loader API | Plugin frontends are as powerful as the loader UI. Treat a malicious frontend as a page compromise |
| 7 | Plugin backend escalates to root | `uid`/`gid` drop unless `plugin.json` declares `"root"`; root plugins start only from a root-owned, non-symlinked tree checked on every launch (including restarts); the authenticated UI cannot install, replace or remove `"root"` code | A `"root"` plugin is root. Only adopt reviewed archives |
| 8 | A compromised update host substitutes an archive or replays an old channel | Ed25519-signed channels; pinned trusted root outside the generation; size and digest in the signed document; immutable releases; build-provenance attestations; `min_updater`; offline rollback uses a retained generation | Whoever can sign, or modify `main` and read signing secrets, can ship root code |
| 9 | `/fetch` or a plugin install is used for SSRF | `OutboundHttpPolicy`: loopback and link-local/metadata ranges blocked, DNS-rebinding pinning, redirect limits, sensitive-header stripping, per-hop checks | Upstream servers still see the request; the policy is not a general-purpose egress firewall |
| 10 | A plugin call hangs and wedges the daemon | Per-call deadline (`ZERODECK_RPC_TIMEOUT_SECS`, default 60 s) releases the waiter; per-connection in-flight/queued caps; bounded IPC and log lines; keepalive pings | The method may keep running inside Python; timeouts bound the loader, not plugin work |
| 11 | A plugin floods the daemon or exhausts memory | Bounded request bodies, download caps, bounded IPC lines, admission limits per connection | No global rate limit; a local process can still create many connections |
| 12 | CEF injection is redirected to another debugger or page | Loopback-only debugger and WebSocket validation on the same host/port; `Runtime.evaluate` allowlist; confirmations bound to instance, target and attempt; heartbeat expiry; safe mode that does not gate `/healthz` or `/readyz` | A compromised Steam process is out of scope |
| 13 | The token leaks through logs | Request spans redact the `auth` query value; tokens are never logged | Log files are readable by the service owner |
| 14 | An update fails or is interrupted, leaving the plugin store broken | Replaced tree is parked until the new backend reports ready; failed replacements restore the previous tree and restart its worker; parked and staging trees are reconciled at startup | Data migrations run by the new version are not rolled back with the code |

## Guarantees by boundary

- **Daemon API:** every mutating route requires the ephemeral token; browser origins other than
  Steam's are rejected; non-loopback `Host` values are rejected; the daemon refuses to bind a
  non-loopback address unless `--allow-non-loopback` is set explicitly.
- **Plugin files:** every served path and picker listing resolves inside a canonicalized root; the
  installer swaps a fully validated staging tree and records its artifact digest.
- **Plugin execution:** a non-`"root"` plugin never starts as root; its environment is rebuilt from
  an explicit `DECKY_*` map rather than inherited.
- **Privileged code:** only a root-controlled plugin store and the root-only `adopt-plugin` path
  change what runs as root.
- **Updates:** a generation is activated only from an immutable release whose archive matches the
  signed channel, and rollback never needs the network.

## Assumptions

- One person owns the device and the OS user account. Other processes running as that user are not
  treated as a separate security principal.
- Steam serves its UI from `steamloopback.host` and the page content is not attacker-controlled.
- Root is controlled by the operator; only root can write systemd drop-ins and `/etc/zerodeck`.
- The daemon binds loopback; publishing the container port on a non-loopback interface is an
  explicit operator decision that exposes the token.
- Plugin directories are writable only by the intended user, and privileged store directories only
  by root.

## Out of scope

- Kernel, firmware, hypervisor, physical-access and side-channel attacks.
- A compromised Steam client, systemd, Python interpreter or root account.
- Protecting one unprivileged plugin from another: they share a user, so one plugin can read and
  corrupt another's files and data.
- Confidentiality of files already readable by the device user, including plugin bundles and data.
- Availability against a local denial of service (connection floods, fork bombs, disk filling).
- Any deployment bound to a non-loopback interface with `--allow-non-loopback`.

## Residual risks to track

1. **No plugin sandbox.** Backends run as the user with full filesystem and network access. A
   sandbox (`bubblewrap`/seccomp or per-plugin namespaces) and a privileged-helper split are the
   long-term direction; they must be designed against the compatibility matrix before adoption.
2. **Frontend plugins share the Steam page.** There is no isolation between plugin JavaScript,
   the loader and Steam globals; a malicious frontend is a page compromise.
3. **Filesystem TOCTOU.** Validate-then-open remains exposed on trees an attacker can write
   concurrently. Harden per route before claiming path safety for hostile concurrent writers.
4. **Local token access is by design.** Do not describe the token as authentication against the
   local user.
5. **Timeouts do not cancel work.** A timed-out call may still be running in the worker and may
   still have side effects; the loader never retries it automatically.
6. **Root plugins are root.** The ownership check protects the launch path, not the code's behavior.

## Review triggers

Update this document when a change:

- adds a route, a transport, or a new trust boundary;
- changes how the token is issued, scoped or checked;
- changes plugin privilege, launch validation or IPC;
- adds a filesystem write path, a download source or an archive format;
- changes CEF discovery, injection or confirmation;
- changes channel signing, trust roots or the updater's authorization model;
- introduces a sandbox, a privileged helper or a new process identity.

Security-sensitive changes should cite the threat they address or accept, and add the test that
pins the mitigation.
