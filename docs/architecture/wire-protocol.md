# ZeroDeck clean-room wire and plugin compatibility protocol

This document defines the public wire, IPC, HTTP and filesystem contracts required for full Decky
Loader plugin compatibility. It is a technical reference; see the
[documentation map](../README.md) for user guides, compatibility evidence and security policy.

**Contents:** [HTTP and WebSocket server](#1-http--websocket-server-1270011337) ·
[Plugin backend IPC](#2-plugin-backend-ipc-json-lines-over-unix-domain-socket--inherited-fd) ·
[Plugin manifests, settings and Python runtime](#3-plugin-manifests-settings--python-runtime)

## 1. HTTP & WebSocket Server (`127.0.0.1:1337`)

### Authentication & CORS
- `GET /auth/token` returns the daemon's ephemeral CSRF token (`text/plain`) plus
  `X-ZeroDeck-Capabilities: full-sync-at-most-once,qam-status-v2` and a matching
  `Access-Control-Expose-Headers`, so the Steam-origin frontend can negotiate safe replay and
  structured QAM status before reconnecting.
- Protected HTTP endpoints require header `X-Decky-Auth: <token>` (or `?auth=<token>` on `/ws` and `/fetch`).
- `GET /readyz` requires `X-Decky-Auth` and returns a JSON object without filesystem paths. The stable activation contract is the six fields `{"version", "build_id", "python_host_ready", "frontend_ready", "safe_mode", "invocation_id"}`. `frontend_ready` is `true` only when the resolved `frontend_dir` exists and contains `index.js`; it is `false` when no frontend directory is configured or when `index.js` is missing. `safe_mode` is `true` when the daemon was started with `--safe-mode` and does not execute plugins. It is the local activation readiness contract for the loader generation itself; unrelated plugin failures do not gate it, and a missing frontend does not change the HTTP status. The live payload additively exposes operator diagnostics: `plugins_ready`, `plugins_starting`, `plugins_failed`, and `startup_phases` (`preflight_ms`, `discovery_ms`, `listener_ms`, `python_probe_ms`, `workers_spawn_ms`, `workers_ready_ms`, `python_probe_done`, `workers_starting`, `workers_ready`, `workers_failed`). Consumers must ignore unknown fields; additional additive fields may appear without breaking activation. `GET /healthz` remains an unauthenticated liveness probe.
- CORS origin allowlist: `https://steamloopback.host` with `allow_credentials = true`.
- `Host` allowlist (DNS-rebinding defense): every request carrying a `Host` header must name a loopback host (`localhost`, `127.0.0.0/8`, or `[::1]`, any port); anything else gets `403 Forbidden`.
- Bind policy: `SERVER_HOST`/`--host` selects the bind address and defaults to `127.0.0.1`. `load_config` rejects any non-loopback bind host (anything other than `localhost`, `127.0.0.0/8`, or `::1`/`[::1]`) unless `ZERODECK_ALLOW_NON_LOOPBACK` is set to `1` or `true`. There is no separate managed-mode flag. Exposing a non-loopback bind makes `/auth/token` reachable to clients that can spoof the loopback `Host` header. The runtime container sets `ZERODECK_ALLOW_NON_LOOPBACK=1`, listens on `0.0.0.0` inside the container, and relies on its loopback-only port mapping (`127.0.0.1:1337:1337`).
- The `?auth=` token is redacted from HTTP request trace spans.
- `/ws` and `/fetch` are **not** public. `/fetch` accepts the token as `?auth=<token>` or `X-Decky-Auth`; `/ws` requires `?auth=<token>` (browsers cannot set headers on a WebSocket upgrade).
- Token comparison is constant-time, and `..` path segments (including percent-encoded `%2e%2e`), backslashes (`\` / `%5c`), and encoded null bytes (`%00`) are rejected with `403 Forbidden` and never treated as public.
- Public/allowlisted paths (`GET`/`HEAD` only, except `/auth/token` and `/healthz`): `/auth/token`, `/healthz`, `/frontend/*`, `/static/*`, `/locales/*`, `/steam_resource/*` (CSRF-exempt; routes are allowlisted but no handler is implemented yet), `/plugins/load_main/*`, `/plugins/{name}/frontend_bundle`, `/plugins/{name}/assets/*`, `/plugins/{name}/data/*`, `/plugins/{name}/dist/*`.

### Static, Plugin Asset & Frontend Bundle Routes
All file routes percent-decode path segments, reject empty/`..`/backslash/null-byte segments, canonicalize against per-root `SafePath` jails, and stream bytes with extension-based `Content-Type` (`js`/`mjs` -> `text/javascript; charset=utf-8`, `css`, `json`, `html`, `svg`, `png`, `jpg`/`jpeg`, `webp`, `woff2`, `wasm`, `gif`, `ico`, `avif`, `ttf`, `otf`, `woff`, `map`, `txt`, `mp3`, `ogg`, `wav`, `mp4`, `webm`, fallback `application/octet-stream`):
- Every file response (`200` and `304`) carries `X-Content-Type-Options: nosniff` and a second-precision `Last-Modified`. A `GET`/`HEAD` with `If-Modified-Since` at or after the file's mtime gets `304 Not Modified` with no body; unparsable or future validators (compared against the live `std.time.wall_ns()` wall clock internally; monotonic clocks remain for deadlines) are ignored. Conditional GET checks `AssetMetadata` (`fstat` via the `SafePath` descriptor) before reading the payload, so `304` responses skip reading the file body. The frontend bundle routes (`/plugins/load_main/{name}`, `/plugins/{name}/frontend_bundle`) are exempt: they always send `Cache-Control: no-store` and never answer `304`.
- `GET /frontend/{*path}`: serves from the resolved `frontend_dir`. Resolution is: (1) a non-empty `ZERODECK_FRONTEND_DIR` only when it names an existing directory (if it is missing or is not a directory, resolution stops at `None` without falling through); (2) otherwise `frontend/dist` relative to the daemon working directory; (3) otherwise `/workspace/frontend/dist`; (4) otherwise `None` (all builds use this chain). The daemon logs a warning when `frontend_dir` is `None` (`zerodeckd warning: no frontend directory configured (set ZERODECK_FRONTEND_DIR or build frontend/dist); /frontend/* will return 404`) or when the directory has no `index.js` (`zerodeckd warning: frontend directory <dir> has no index.js; /frontend/* will return 404`). With no resolved directory, `/frontend/*`, `/static/*` and `/locales/*` return `404`. The startup log line reports the resolved paths in `frontend_dir=<path|none> frontend_ready=<bool> python_host_dir=<path> update_root=<path>` alongside `version`, `plugins_dir`, `discovered` and `python_host_ready`; these paths are not included in `/readyz`.
- `GET /static/{*path}`: serves from `<frontend_dir>/static`.
- `GET /locales/{*path}`: serves from `<frontend_dir>/locales`.
- `GET /plugins/load_main/{name}` and `GET /plugins/{name}/frontend_bundle`: resolve `{name}` (`manifest.name` first, falling back to directory name) and serve `<plugins_dir>/<dir>/dist/index.js` with `Content-Type: text/javascript; charset=utf-8` and `Cache-Control: no-store`. They return `403 Forbidden` when the plugin is not loadable (safe mode, or disabled in `loader.json`).
- `GET /plugins/{name}/dist/{*path}`: serves from `<plugins_dir>/<dir>/dist`; `403 Forbidden` unless the plugin is loadable.
- `GET /plugins/{name}/assets/{*path}`: serves from `<plugins_dir>/<dir>/assets`; `403 Forbidden` unless the plugin is loadable.
- `GET /plugins/{name}/{*path}`: Decky-compatible Rollup public path; resolves the file inside
  `dist/` first, then `assets/`, both behind the plugin `SafePath` jail, and returns `403 Forbidden`
  unless the plugin is loadable. It is public for `GET`/`HEAD`
  because plugin bundles load images and fonts by plain URL without custom headers.
- `GET /plugins/{name}/data/{*path}`: serves from `<data_dir>/<dir>`. This route stays public (no auth token), a compatibility decision kept for Decky parity: plugin frontends load their own data files by plain URL. Files are served read-only and every path goes through the `SafePath` jail, so traversal and symlink escapes are rejected.

### `/fetch` Streaming CORS Proxy
- `ANY /fetch?fetch_url=<url>` (authenticated via `?auth=<token>` or `X-Decky-Auth`):
  - Requires non-empty `fetch_url` (`400 Bad Request` if missing/invalid or non-`http`/`https` scheme) and caps inbound request bodies at `16 MiB` (`413 Payload Too Large`).
  - **SSRF & Redirect Policy:** Allows `http`/`https` only. Rejects loopback (`127.0.0.0/8`, `::1`, `localhost`, `*.localhost`), unspecified (`0.0.0.0/8`, `::`), multicast, and link-local/metadata (`169.254.0.0/16`, `fe80::/10`, including IPv4-mapped IPv6 forms) across initial URL validation, DNS resolution, and up to `5` manual HTTP redirect hops (`403 Forbidden`), stripping `Authorization`, `Cookie`, `Cookie2`, `Host`, `Proxy-Authorization`, and `WWW-Authenticate` across cross-origin redirects. Default upstream timeouts: `10 s` connect (`fetch_connect_timeout`), `60 s` response (`fetch_response_timeout`). Permits private RFC1918 / ULA LAN ranges (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7`) for local-network plugins.
  - **Header Translation:** Strips `host`, `x-decky-auth`, `x-decky-fetch-excluded-headers`, hop-by-hop headers, `content-length`, `accept-encoding`, `cookie`, and any comma-separated header names in `X-Decky-Fetch-Excluded-Headers`. Unwraps `X-Decky-Header-<Target>` into `<Target>` on the upstream request (blocking `host`, `x-decky-auth`, `content-length`, `accept-encoding`, and all hop-by-hop headers: `connection`, `keep-alive`, `proxy-authenticate`, `proxy-authorization`, `te`, `trailers`, `transfer-encoding`, `upgrade`).
  - **Response Streaming:** Streams upstream status, non-hop-by-hop response headers (stripping upstream `Access-Control-*` headers so daemon CORS policy stays authoritative), and body bytes. Upstream timeouts return `504 Gateway Timeout`; other transport errors return `502 Bad Gateway`.

### Legacy HTTP Methods (`POST /methods/{method_name}`)
- `POST /methods/ping`: returns `200 OK` `{ "success": true, "result": "pong" }`.
- `POST /methods/get_plugins`: returns `200 OK` `{ "success": true, "result": ["<plugin_name>", ...] }` in `pluginOrder` + directory order.
- `POST /methods/call_plugin_method`: accepts JSON `{ "plugin_name": string, "method_name": string, "args"?: object | array, "legacy"?: bool }`.
  - When `legacy` is omitted, infers `api_version == 0` from the target plugin's `plugin.json`; omitted `args` defaults to `{}` (legacy) or `[]` (`api_version >= 1`).
  - Rejects empty or `_`-prefixed private methods (`400 Bad Request`), unknown plugins (`404 Not Found`), and disabled, passive, blocked (launch policy refused, see `failure_reason`), failed, or stopped workers (`503 Service Unavailable`).
  - Returns `200 OK` `{ "success": true, "result": <value> }` on success, or `200 OK` `{ "success": false, "result": { "name": string, "error": string, "traceback": string | null } }` when the Python plugin raises an exception.

### WebSocket Router (`/ws?auth=<token>`)
Messages are JSON objects keyed by integer `type`:

| `type` | Name | Direction | Fields |
|---:|---|---|---|
| `-1` | `ERROR` | Server -> Client | `id`, `error: { name, error, traceback }` |
| `0` | `CALL` | Client -> Server | `id`, `route`, `args` |
| `1` | `REPLY` | Server -> Client | `id`, `result` |
| `2` | `DISCARD` | Server -> Client | `id` |
| `3` | `RECEIVED_RESPONSE` | Client -> Server | `id` |
| `4` | `FULL_SYNC` | Client -> Server | `messages: CallMessage[]` |
| `5` | `EVENT` | Server -> Client | `event`, `args` |

Implemented WS routes:
- `utilities/ping` -> `REPLY` `"pong"`.
- `utilities/filepicker` with positional `[path?, include_files?, filter?, extensions?, show_hidden?, max_entries?, include_folders?]` or 1-element options object -> lists entries within `SafePathSet` (`$DECKY_USER_HOME`/`$HOME`, `/run/media`, `$UNPRIVILEGED_PATH`/`$DECKY_HOME`), returning `{ path, realpath, files: [{ name, path, realpath, isdir, size, modified }], truncated }`. Symlink targets escaping allowed roots are omitted; a requested path outside every allowed root fails with `PathEscapeError`, whose message lists all allowed roots.
- `loader/get_plugins` with no arguments (or any argument without `include_revision: true`) -> `REPLY` array of `PluginSummary` `{ "name", "version", "load_type", "disabled", "loadable", "passive", "state", "failure_reason", "revision" }` ordered by `pluginOrder`. Passing a one-element options object `[{ "include_revision": true }]` returns `{ "revision": <integer>, "plugins": PluginSummary[] }`, where the inventory `revision` is a non-negative monotonic snapshot counter whose first revision is at least `1` (the daemon uses the live `PluginManager` even in `--safe-mode`, so `inventory_snapshot` increments from `1`; `revision: 0` remains reserved for static/unversioned payloads in the frontend contract) that lets a client discard a refresh older than an event already applied. `disabled` is the persisted `loader.json` preference; `loadable` is the effective permission to execute the plugin now, false in safe mode even when `disabled` is false. `revision` on a summary is the artifact identity recorded at install time (`null` for plugins not installed by ZeroDeck); a reinstall of the same version changes it. `failure_reason` names why a worker is refused or failed: a launch-policy refusal (the Python worker host is unavailable, a `"root"` plugin tree or import root is not root-only, or a host path is unsafe), a startup failure (import, migration, timeout, early `_main` failure), or a crash-loop stop. A launch-policy refusal makes calls fail with `PluginBlockedError`; a startup or runtime failure leaves the worker retrying until the crash-loop guard marks it `Failed`.
- `loader/call_plugin_method` with `args: [plugin_name, method_name, ...positional_args]` -> dispatches `legacy: false`. Private `_`-prefixed methods are rejected with `PermissionError`.
- `loader/call_legacy_plugin_method` with `args: [plugin_name, method_name, kwargs_object?]` -> dispatches `legacy: true` (defaults omitted kwargs to `{}`).
- `loader/reload_plugin` with `args: [plugin_name]` -> restarts the plugin worker cleanly and replies `true`. If the refreshed `plugin.json` renames the plugin onto a name another plugin directory already owns, the reload fails with `DuplicatePluginNameError` and both plugins stay as they were.
- `loader/install_plugin` & `utilities/install_plugin` with positional `[url_or_path, name?, version?, sha256?, install_type?, user_confirmed?, directory?]` or 1-element spec object `{ url_or_path (aliases: url, artifact, path), name?, version?, sha256 (alias: hash)?, install_type?, user_confirmed?, directory (alias: directory_hint)? }` -> stages and verifies ZIP archives (up to `128 MiB` by default; `http(s)://` subject to SSRF policy + mandatory SHA-256 unless `developer.allow_unverified_installs` is `true`; `file://`/local paths via `SafePathSet` requiring SHA-256 or `user_confirmed: true`), downloads `package.json` `remote_binary` assets into `<plugin_dir>/bin/<name>` (`0755`, up to `256 MiB` each by default), writes `.zerodeck-install-<dir>.json` with the candidate's unique install identity, swaps atomically, keeps the replaced tree until the new backend reports ready, and replies `{ name, directory, version, sha256, replaced_existing }`. An in-flight async install reserves its canonical plugin name and target directory; conflicting installs or admin operations touching that identity fail with `OperationConflictError` until the owning job finishes or times out. A crash or failed readiness rolls the candidate back at startup or immediately; an ambiguous journal stops startup instead of promoting unknown code. Installs have a separate 30-minute administration deadline, not the 60-second plugin-call deadline.
- `loader/uninstall_plugin` with `args: [plugin_name, purge_data?]` (or `{ plugin_name, purge_data? }`) -> runs `_unload` + `_uninstall`, removes the install journal (only when owned by the target) and parked trees, deletes `plugins/<dir>`, preserves `settings/` and `data/` unless `purge_data: true`, strips `pluginOrder` / `disabledPlugins`, emits `loader/plugins_changed`, and replies `true`. Deletion distinguishes `ENOENT` from real I/O errors; if removing the journal, backups, plugin tree or requested `data/` fails, the route returns `ERROR` (`BackendError`) with a message prefixed `uninstall_partial_purge:` instead of reporting `true`. A `"root"` plugin (stored or incoming) is refused by `install_plugin`/`uninstall_plugin` with `PluginAdministrationRequiredError` when the daemon runs as root: privileged code is installed, replaced and removed only by the root-only `zerodeckctl adopt-plugin` command.
- `loader/enable_plugin` / `loader/disable_plugin` with `args: [plugin_name]` (or `{ plugin_name }`) -> atomically updates `disabledPlugins`, starts or stops the plugin worker, emits `loader/plugins_changed`, and replies `true`.
- `loader/set_plugin_order` with `args: [plugin_order: string[]]` (or `{ plugin_order | pluginOrder | order }`) -> atomically updates `pluginOrder`, emits `loader/plugins_changed`, and replies `true`.
- `loader/get_settings` with `args: []` or `[dotted_key?]` (or `{ key? }`) -> returns the full `loader.json` object or dotted-path value (`null` if absent).
- `loader/set_setting` with `args: [dotted_key, value]` (or `{ key, value }`) -> atomically writes a dotted key path in `loader.json` (rejecting direct writes to `pluginOrder`, `disabledPlugins`, and `disabled_plugins` with `ValueError`) and replies `true` only after the durable flush (fsync + rename + directory sync) succeeds; the reply is deferred while the write is in flight, and terminal persistence failure returns `ERROR` `BackendError` with `settings_persist_failed`.
- `zerodeck/health` with `args: []` -> `REPLY` array of `{ "name", "state", "pid", "rss_bytes", "cpu_seconds" }` for every discovered plugin. `pid` is the supervised worker's process id and the metrics are `null` off Linux or while the worker is not running. Read-only, so `FULL_SYNC` may replay it.
- `zerodeck/update_status` with `args: []` -> `REPLY` `{ "installed": { "version", "build_id", "safe_mode", "python_host_ready" }, "update": { "outcome", "checked_at", "channel", "valid_until", "available", "failure" } }`. `update` mirrors `state/update-check.json`, written by `zerodeckctl update --check-only`: `outcome` is `available`, `up_to_date` or `failed`, plus the panel-only `never` (no check recorded) and `unreadable` (malformed or unsupported schema). `available` is `{ "version", "digest", "channel" }` and `failure` is a coarse code (`unreachable`, `rejected`, `expired`, `invalid`). The route carries no path and never fetches, stages or activates a release. Read-only, so `FULL_SYNC` may replay it.

Server-to-client `EVENT` (`type: 5`) frames:
- `loader/plugin_event`: `args` is `[{ "plugin": string, "event": string, "args": Value[] }]` emitted by a worker's `decky.emit(...)`, matching `WSRouter` listener spreading (`listener(...data.args)`).
- `loader/plugins_changed`: `args` is `[PluginSummary[], { "revision": <integer>, "resync"?: true, "skipped"?: <integer> }]` (summaries use the same shape as `loader/get_plugins`, including `failure_reason` and artifact `revision`) broadcast after plugin install, uninstall, enable, disable, order changes, debug manifest updates, a launch-policy refusal or clearing it, or a worker startup failure. The inventory `revision` increases monotonically per daemon process and resets when the daemon restarts; clients must reset their revision tracking on reconnect. When a lagged loader-event receiver is collapsed to a fresh snapshot, the event carries `resync: true` and the number of dropped events in `skipped`, and the snapshot may be applied even at the same revision as the last applied snapshot.
- `zerodeck/resync`: `args` is `[{ "source": "loader/plugin_event", "skipped": <integer>, "revision": <integer>, "plugins": PluginSummary[] }]` emitted when the per-connection plugin-event receiver lags its broadcast; it replaces the lost event window with a complete inventory snapshot. A client may apply an explicit resync at the same revision as its last applied snapshot, but must ignore revisions older than the last applied one. In live inventory, including `--safe-mode`, revisions start at `1` and increase monotonically; `revision: 0` remains reserved for static/unversioned payloads in the frontend contract, and repeated revision-`0` snapshots remain applicable.
- `zerodeck/plugin_reloaded`: `args` is `[{ "plugin": string, "directory": string }]` broadcast when the debug watcher reloads a `"debug"` plugin backend.
- `zerodeck/frontend_reloaded`: `args` is `[{ "plugin": string, "directory": string }]` broadcast when the debug watcher detects changes under a `"debug"` plugin's `dist/` directory.

If a plugin worker crashes or stops while a call is in flight (or is in `BackingOff`/`StartupTimeout`), the server responds with `DISCARD` (`2`) for that call ID.

A call that does not finish within the daemon's fixed call budget (`contracts.limits.RPC_TIMEOUT_NS`, `60 s`) is answered with `ERROR` `CallTimeoutError`. The waiter is dropped and the worker keeps running: the method may still be executing inside it, so the loader never retries the call on its own.

`FULL_SYNC` and `RECEIVED_RESPONSE` semantics (`WsSyncCache`, default capacity `256`, TTL `300 s`):
- Every inbound call is keyed by `(session, call.id, call.route, canonical_args_json)`.
- `session` comes from the optional `session` query parameter of the `/ws` upgrade (the frontend sends one `crypto.randomUUID()` per page load, stable across reconnects). It must be 1-64 characters of `[A-Za-z0-9-]`; any other value is rejected with `400 Bad Request` (after the auth check). Connections that omit it share one legacy namespace. This keeps a new page load, whose call ids restart at 1, from receiving another session's cached reply.
- A `CALL (0)` is a new request: when no cache entry exists it executes. An explicit `CALL` is never
  converted into a replay.
- A `FULL_SYNC (4)` entry is a replay of a call the client already wrote to an earlier connection.
  If an identical call is in flight, the replay joins that execution and receives its single result
  without spawning duplicate work. If it completed and was not acknowledged, the cached
  `REPLY`/`ERROR`/`DISCARD` frame is returned immediately without re-executing the call.
- If the daemon has no recorded outcome (restart, TTL expiry, capacity eviction, or a
  `RECEIVED_RESPONSE` acknowledgment), a replay executes only when its route is in the
  side-effect-free allowlist (`contracts.routes.REPLAY_SAFE_ROUTES` is the source of truth):
  `utilities/ping`, `utilities/filepicker`, `loader/get_plugins`, `loader/get_settings`,
  `zerodeck/health`, `zerodeck/update_status`, `zerodeck/system/status`, and
  `zerodeck/system/operation`. Every other route, including all plugin methods, is treated as
  potentially mutating and answered with `ERROR (-1)` named `IndeterminateCallOutcome`, whose
  message says the call may already have been applied. That error is not cached, so an explicit
  `CALL` with the same id can still execute as a new request.
- The frontend negotiates `full-sync-at-most-once` from `/auth/token` before replaying. Calls created
  while the socket was down were never sent and go out as `CALL`, not as `FULL_SYNC`. When a daemon
  does not advertise the capability, the frontend rejects locally the sent calls whose connection
  dropped with `IndeterminateOutcomeError` instead of replaying them.
- `RECEIVED_RESPONSE (3)` evicts completed cached entries matching `id` within the connection's session only.
- Each inbound `CALL` and replayed call runs in its own spawned task so slow plugin calls never starve WebSocket keepalive `pong` handling.

Connection limits:
- Inbound messages and frames above 16 MiB (`contracts.limits.WS_MAX_MESSAGE_BYTES`) close the connection.
- The server sends a WebSocket `ping` every 30 s (`ws_session.DEFAULT_PING_INTERVAL_NS`); a client that has not answered the previous ping with a `pong` by the next one is disconnected. Browsers answer pings automatically.
- `WsDetachQueue` enforces a global active+detached WebSocket ceiling (`DEFAULT_WS_MAX_CONNECTIONS = 256`) and bounded detach queue limits (`DEFAULT_WS_DETACH_QUEUE_MAX_ITEMS = 256`, `DEFAULT_WS_DETACH_QUEUE_MAX_BYTES = 16 MiB`). Upgrades exceeding capacity receive HTTP `503` (`"WebSocket capacity exceeded"`) before the `101` handshake; detached sockets rejected after `101` close with RFC 6455 code `1013` (`"capacity exceeded"`). Queued detached bytes count toward the daemon's retained-byte admission check.
- Each connection runs at most 64 calls at once (`contracts.limits.WS_MAX_IN_FLIGHT_CALLS`); up to 1024 more wait for a free slot (`contracts.limits.WS_MAX_QUEUED_CALLS`). A `CALL`, or a message inside `FULL_SYNC`, that arrives while in-flight + queued calls are at that limit is answered immediately with `ERROR (-1)` named `TooManyPendingCalls`; the rest of a `FULL_SYNC` batch is still processed. Waiting calls never block the connection, so keepalive pongs and other frames keep flowing.
- Clients reconnect with exponential backoff (1 s doubling up to 30 s, reset after a successful open) and fetch a fresh token from `/auth/token` before each attempt.

### CEF Supervision

Steam integration has its own lifecycle and never gates daemon liveness or the updater readiness contract.

`/auth/token` advertises the daemon protocol as `full-sync-at-most-once,qam-status-v2`. Clients must
use the structured `qam` object only when `qam-status-v2` is present; older daemons keep the legacy
`qam_ready` boolean. `qam-admin-v1` is an *effective controller* capability: it appears only in
`SystemStatus.capabilities` after the daemon probes the installed controller, and privileged controls
must also require a non-`unavailable` `admin_authorization`. The auth header never promises admin
support on its own.

- `GET /cef/status` requires `X-Decky-Auth` and returns
  `{state, reason, reason_code, attempt, context, qam_ready, qam, consecutive_failures, retry_in_ms, client, last_failure?, environment?}`.
  `state` is one of `waiting_for_steam`, `attaching`, `bootstrapping`, `active`, `incompatible`,
  `backoff`, `safe_mode`, or `disabled`. `qam_ready` remains the compatibility boolean; `qam` carries
  `{surface, phase, registered, mounted, visible, reason?}` with `surface` in
  `none|native|overlay` and `phase` in `waiting|prepared|ready|degraded|failed`. A native tab that is
  registered while the QAM is closed is `ready` with `mounted=false`, `visible=false`; closing the
  QAM is never a failure. `reason_code` is the stable category for `reason`
  (`debugger_unavailable`, `debugger_timeout`, `no_eligible_context`, `context_gone`,
  `bootstrap_failed`, `confirmation_timeout`, `waiting_for_qam_mount`, `heartbeat_lost`,
  `runtime_incompatible`, `safe_mode`); clients branch on the code and only display the message.
  It is absent on responses from older daemons, so absence means `unknown`. `client` carries
  `{runtime, strategy?, reason?}` from the injected page bootstrap, and `last_failure` preserves a
  bounded structured failure when one exists. The DTO reserves an optional `environment` object
  (`os`, `client_channel`, `client_running`, `cef_marker`); the current Blood daemon omits it, and
  `doctor` reports the host OS, Steam marker and Steam integration checks separately. These fields
  explain the host; they never decide whether the panel can boot, and a refused connection is never
  used to infer that the marker is absent. `/healthz` and `/readyz` keep their existing meaning in
  every state.
- `POST /cef/reset` requires `X-Decky-Auth`, clears the in-memory safe-mode state, and returns
  `{reset, status}`. `ZERODECK_DISABLE_CEF=1` keeps the supervisor in `disabled`.
- The injected frontend confirms over `/ws` with `zerodeck/cef/confirm` and one object argument
  `{instance, context, attempt, qam_ready?, qam?}`. Only the current daemon instance, CEF target and
  attempt id are accepted; any other confirmation returns `StaleCefConfirmation`. `qam` is the
  structured lifecycle; `qam_ready` is the legacy shorthand. A confirmation with no mounted panel and
  no registered tab records liveness but keeps `bootstrapping`; a prepared native patch is `active`
  with `qam_ready=false`, so it does not time out into backoff. A mounted panel, a registered tab or
  a prepared native patch enters `active`; `qam_ready` is only true once the panel content mounts.
- Active pages send `zerodeck/cef/heartbeat` with the same object every 10 s. A missing heartbeat
  for 30 s returns the supervisor to discovery, which creates a fresh attempt after a page reload
  or navigation. Heartbeats from a replaced attempt are rejected as stale.
- The supervisor discovers the `GamepadUI` target at the loopback debugger URL, requires a loopback
  `ws://` target on the same host and port as the configured debugger, and issues only
  `Runtime.evaluate` with the bootstrap script. Discovery and injection are single-flight; a new
  context cancels the previous attempt and creates a fresh one. The CDP deadline includes TCP
  connect and the WebSocket handshake.
- The injected `frontend/bootstrap.js` installs Steam's `SP_REACT`, `SP_REACTDOM` and `SP_JSX` from
  preinstalled globals or `webpackChunksteamui` before importing `index.js`; on a native ES module
  client it imports Steam's bounded, deduplicated module scripts and adopts their exports. If
  neither path yields React it loads the dependency-free `fallback.js` banner and never reports the
  panel as ready.
- `bootstrapping` has a 10 s confirmation deadline. Failures use 1 s to 30 s exponential backoff;
  three unexpected failures inside 60 s enter `safe_mode`, which is in-memory for the daemon
  process until `POST /cef/reset` or a service restart.

### QAM administration

Typed routes are available only when the daemon was built with an admin backend. They never accept a
shell command, executable path, release URL or arbitrary `zerodeckctl` string.

- `zerodeck/system/status` (read-only) returns `SystemStatus` with the confirmed runtime
  generation identity, selected/available release, `rollback_available`, `pinned`, active preview,
  operation, resumable `pending_plan`, structured QAM status, effective `admin_authorization` and
  capabilities. The identity is the confirmed generation, not `HostIdentity`; a managed update can
  replace it while the controller bundle stays unchanged.
- `zerodeck/system/check` performs or reports the signed update check and returns `AdminCheckResult`.
- `zerodeck/system/plan` accepts one `AdminAction` object and returns a single-use `AdminPlan` bound
  to the exact target, digest, preview, creation time and expiry. `ReleaseTarget::ExactVersion` is
  the internally tagged object `{"kind":"exact_version","version":"0.1.0"}`; the version may carry
  a leading `v`. `Switch` is an explicit channel change and may select a lower version from the
  requested channel, subject to data-schema, controller, quarantine and signature checks; automatic
  upgrades never downgrade.
- `zerodeck/system/authorize` accepts a plan id. It returns the plan when the external authorizer
  already recorded `authorized_at`; otherwise it answers `AdminAuthorizationRequired` with the
  exact `pkexec`/`sudo` command. A page token or React confirmation is never authorization.
- `zerodeck/system/apply` accepts any plan id and returns the persisted `AdminOperation`; the
  root-owned plan is the authority for the action, so upgrade, switch, preview, rollback and
  uninstall share one execution path. Without an external authorizer it answers
  `AdminAuthorizationRequired` with the exact safe CLI command.
- `zerodeck/system/operation` (read-only) returns the operation with the requested id or `null`,
  applying the same lease reconciliation as `status`.
- `zerodeck/system/cancel` accepts a plan id and removes only that unconsumed plan, so an expired or
  abandoned plan cannot wedge the single slot.
- `status` and `operation` are replay-safe; plan/apply/authorize/cancel never are.
- Plans live in `<root>/state/admin-plan.json`; progress lives in
  `<root>/state/admin-operation.json`; both are `0600` root-owned and atomic. A plan is single-slot,
  exact-target, expiring and contains `authorized_at` only after the external authorizer approves it.
  `source_generation` binds rollback and preview-source plans to the observed generation;
  `source_anchor` binds a full-preview return; `PlannedTarget.host_digest` binds the privileged host
  archive for exact/full-preview targets. Plan creation and the claim/operation reservation share a
  cross-process execution lock; the operation is reserved before the plan is consumed. Plans are
  refused while another operation lease is live, and consumed/expired plans are not exposed.
  The operation id is reused as the pending transaction id, so a committed journal result wins over
  an expired lease; a still-pending transaction keeps the operation live.
- The daemon validates the exact plan id, writes `<root>/state/admin-apply.env` atomically and starts
  `zerodeck-admin.service`. The unit reads `ZERODECK_ADMIN_PLAN` from that root-owned file and runs
  `zerodeckctl admin apply-env`, which consumes that exact id under the plan lock. It never re-reads
  whichever plan happens to occupy the slot. The daemon also verifies the plan and the absence of a
  live operation lease before starting the unit; the service revalidates expiry, single use and
  `authorized_at`. An operation that never reaches a terminal phase expires after 15 minutes and is
  recorded as failed instead of blocking the QAM forever.
- The daemon probes the installed controller's `admin capabilities` before advertising
  `qam-admin-v1`. A managed update that leaves an old controller hides the administrative controls
  instead of offering commands the host cannot execute.
- The external authorization CLI prints the root-owned plan and requires an explicit confirmation
  (interactive `yes`, or `--yes` in non-interactive use) before recording approval. Polkit is
  advertised only after the physical prompt/confirmation surface is marked verified with
  `ZERODECK_POLKIT_CONFIRMED=1`; the default remains `cli-only`.
- Without an authorizer the default is `ZERODECK_ADMIN_AUTH=cli-only`; the UI shows the exact
  `sudo ... admin authorize --plan <id>` or `pkexec .../zerodeck-authorize admin authorize --plan
  <id>` command instead of executing it. Polkit is advertised only when the wrapper, policy,
  `pkexec` and the physical confirmation marker are present.

## 2. Plugin Backend IPC (JSON Lines over Unix Domain Socket / Inherited FD)

Each line is a UTF-8 JSON object terminated by `\n` (up to 4 MiB per frame):

| `type` | Name | Direction | Fields |
|---:|---|---|---|
| `0` | `CALL` | Daemon -> Worker | `id` (UUID string), `method`, `args`, `legacy` (optional bool) |
| `1` | `RESPONSE` | Worker -> Daemon | `id`, `success`, `res`, `error` (optional) |
| `2` | `EVENT` | Worker -> Daemon | `event`, `args` |
| `3` | `STARTUP_PROBE` | Daemon -> Worker | `generation`, `probe` (`0` in the current daemon; the Python worker also acknowledges `1`) |
| `3` | `STARTUP` | Worker -> Daemon | `generation`, `status` (`ready` or `startup_failed` with `error`) |
| — | `CONTROL` | Daemon -> Worker | `uninstall: bool` |

When `success` is `false`, `res` holds the error message string and the worker adds `error: { "name": string, "traceback": string | null }` (the exception class name and formatted traceback), which maps onto the WebSocket `ERROR` frame's `name`/`traceback`. Receivers must treat `error` as optional and ignore it if malformed.

`STARTUP` is internal. The daemon supplies the opaque generation at launch and ignores reports for
any other generation. The worker answers the first probe through its IPC handler after import and
migration, subject to a 10-second startup deadline by default (`STARTUP_PROBE_TIMEOUT_NS`). The
current Blood daemon sends a single `STARTUP_PROBE` with `probe: 0` and treats the first `ready`
response for the matching generation as confirmation; it validates `type`, `generation` and
`status` but does not require a matching echoed `probe`, and it does not send a second probe or wait
a separate observation window. The Python worker acknowledges matching-generation probes `0` or `1`
and echoes the probe value. `startup_failed` (with optional `error`) fails the worker with that
error.

The daemon spawns each Python plugin over an anonymous Unix `socketpair()` FD (`--fd`, clearing `FD_CLOEXEC` in `pre_exec`) with a sanitized environment (`env_clear()`), `cwd` set to `DECKY_PLUGIN_DIR`, and `stdout`/`stderr` piped into structured `tracing` logs. The worker takes ownership of the inherited IPC socket FD and closes it on shutdown. On graceful uninstall (`Control { uninstall: true }` followed by socket write-half shutdown), the worker completes `_unload` and `_uninstall` before exiting; hung workers are terminated with `SIGKILL` after the shutdown grace timeout.

A compiled backend declared by `plugin.json` `backend` uses the same JSON lines over a Unix socket named by `DECKY_PLUGIN_SOCKET` instead of an inherited FD. The daemon binds the listener before launch. For a root daemon running the plugin as the host user, the socket lives in a root-owned `0711` directory outside plugin data, is `0600`, and is owned by the plugin user; an unprivileged daemon uses the plugin's `0700` data directory. The backend must connect before the startup timeout. The public SDK has no Python `StartupProbe`; readiness is a verified same-UID connection plus a short liveness observation (`250 ms`), which is weaker than the Python worker's startup-probe acknowledgment. `root` + `backend` is refused.

## 3. Plugin Manifests, Settings & Python Runtime

### `plugin.json`
```json
{
  "name": "Example Plugin",
  "author": "Author",
  "flags": ["debug", "root"],
  "api_version": 1
}
```
- `api_version` defaults to `0` when omitted. Legacy `api_version == 0` plugins support `@classmethod`, `@staticmethod`, and plain `Plugin` methods via keyword arguments.
- `"root"` in `flags` keeps effective `root` UID/GID; otherwise privileges drop (`setgroups`, `setresgid`, `setresuid` when running as `root`) to the resolved non-root host user.

### `package.json` (Optional)
- `version`: string
- `type`: `"module"` selects `ESMODULE_V1` (`load_type = 1`); otherwise `LEGACY_EVAL_IIFE` (`load_type = 0`).
- `remote_binary`: array of `{ "name": string, "url": string, "sha256hash"?: string }`.

### `settings/loader.json`
- `pluginOrder`: optional array of `plugin.json` `name` strings; listed plugins appear first in that order, with remaining plugins sorted deterministically by directory name.
- `disabledPlugins` (also accepts `disabled_plugins` on read, migrating on write): optional array of `plugin.json` `name` strings whose workers are not spawned and whose RPC calls return disabled errors.
- `developer.allow_unverified_installs`: optional boolean (default `false`); when `false`, remote archive installs and `remote_binary` downloads fail closed without a valid SHA-256 digest.
- Managed lifecycle keys (`pluginOrder`, `disabledPlugins`, `disabled_plugins`) must be mutated via `loader/set_plugin_order`, `loader/enable_plugin`, and `loader/disable_plugin` rather than `loader/set_setting`.

### Root Plugin Ownership Check
- When the daemon runs as root, every launch of a `"root"` plugin, including automatic restarts, checks that the plugin tree and all ancestors are owned by uid 0, are not group- or world-writable, and are not symlinks. Otherwise the plugin stays `Failed` with a `failure_reason` naming the path (`owned by uid N, not root`, `writable by group/others (mode 0oNNN)`, `symlink`, or `unreadable: ...`).
- The daemon enforces this ownership and ancestor check on every root-plugin spawn, including restarts; there is no command-line or environment bypass, and `loader.json` cannot disable it.

### Python Worker Modules & Environment
- `zerodeck-py-host` injects `decky` (and `decky_plugin` alias), `settings` (`SettingsManager` with `read()`, `commit()`, `getSetting()`, `setSetting()`, atomic writes, and corrupt-file preservation), and `helpers` (`get_ssl_context()`, `get_homebrew_path()`, `get_user()`).
- `<plugin_dir>/py_modules` is prepended to `sys.path` (`sys.path[0]`) when present, and synchronous plugin methods run on worker threads (`asyncio.to_thread`) so blocking I/O does not stall `emit()` or concurrent RPCs.
- Environment variables exported to plugin workers: `HOME`, `USER`, `DECKY_VERSION`, `DECKY_USER`, `DECKY_USER_HOME`, `DECKY_HOME`, `DECKY_PLUGIN_SETTINGS_DIR`, `DECKY_PLUGIN_RUNTIME_DIR`, `DECKY_PLUGIN_LOG_DIR`, `DECKY_PLUGIN_DIR`, `DECKY_PLUGIN_NAME`, `DECKY_PLUGIN_VERSION`, `DECKY_PLUGIN_AUTHOR`.
