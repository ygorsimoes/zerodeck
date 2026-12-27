# Bench Plan Audit F — Upstream Competitors, Protocol, and Measurement Methodology

**Audited plan:** `/root/orca/state/specs/zerodeck-bench-plan.md`  
**ZeroDeck baseline:** `main` at `8d5ca8e` (MIT, Blood `0.0.24`)  
**Scope:** Read-only verification of upstream targets (`SteamDeckHomebrew/decky-loader` `v4.0.0`, `beallio/decky-loader` `v4.0.0-rust.7`), RPC wire protocol, ZeroDeck convergence/gaps, Steam Deck isolation risks, and measurement methodology. No third-party binaries were executed. No production code, tests, or docs were modified.

---

## Verdict Box

- **Both pinned upstream tags exist and are published, non-draft releases** with SHA-256-verified Linux x86_64 artifacts: `SteamDeckHomebrew/decky-loader` `v4.0.0` (`374ac9bb`, `PluginLoader` 33.69 MiB) and `beallio/decky-loader` `v4.0.0-rust.7` (`9bef19f9`, runtime ZIP 25.65 MiB / 68.67 MiB unpacked).
- **Both upstream repos are `GPL-2.0`:** black-box execution as separate unmodified programs is legal without copyleft propagation into ZeroDeck (MIT), and reading public wire/protocol specs is fine, but **never copy upstream code** into ZeroDeck or `bench/`.
- **Critical Steam Deck isolation flaw in the plan:** Official Decky `v4.0.0` has **no `DISABLE_CEF` flag**, hardcodes `http://localhost:8080` in `injector.py:12` and `http://localhost:1337/frontend/%s` in `helpers.py:53`, and calls `killall -s SIGTERM steamwebhelper` (`main.py:239-243`) if `window.deckyHasLoaded` is already set. Running official Decky "isolated" on port `1339` on a live Steam Deck **will attack the user's running Steam session**.
- **Both competitors run a 30-second startup timer that fires an outbound GitHub API check** (`updater.py:140`, `updater.rs:28`), landing squarely inside the `full` profile's 60 s idle window (and `scale`/`soak`). ZeroDeck does not.
- **Single-WS-session claim is only true for Official Decky**, not for the Rust fork or ZeroDeck: Official Decky unconditionally closes `self.ws` (`wsrouter.py:92-97`), while `beallio/decky-loader` keeps multiple anonymous sessions open (`transport.rs:139-174`) and ZeroDeck accepts multiple concurrent WS sessions (`ws_loop.blood:214,319,359`). Keeping a single WS session in the harness is still the right fairness choice.
- **`RECEIVED_RESPONSE` (`type: 3` ACK) is load-bearing, not optional:** both Official Decky (`wsrouter.py:52-58,150-152`) and Rust fork (`transport.rs:739-755`) retain every call response in `pending` memory until ACKed (or pruned by `FULL_SYNC`). Omitting ACK leaks memory throughout `rpc` and `soak`.
- **Subtle protocol traps will break a naive shared RPC client:** `loader/get_plugins` takes **0 args** on both competitors (ZeroDeck's `[{"include_revision": true}]` errors on both); `ERROR` frames use `"message"` on plugin errors vs `"error"` on `RouteNotFoundError` in both competitors, while ZeroDeck always uses `"error"`; `plugin.json` requires `author` + `flags` on both competitors (optional in ZeroDeck), and `api_version` defaults to `0` on both competitors (`1` in ZeroDeck).
- **"Install size" as specified is apples-to-oranges:** Official `PluginLoader` is a UPX-compressed PyInstaller onefile (`33.69 MiB`) that extracts to `/tmp/_MEIxxxxxx` at runtime; Rust fork ZIP (`25.65 MiB` / `68.67 MiB` unpacked) bundles CPython `3.14.8` plus ~6+ MiB of `.js.map` source maps and `install.py`; ZeroDeck (`2.9 MiB` daemon) uses system Python.
- **Small-sample tail quantiles are over-promised:** nearest-rank `ceil(q*n)-1` returns the **sample maximum** for `p95` and `p99` at `n=10`, and for `p99` at `n=50`; `p95` at `n=30` (`full` startup) is just the 2nd-largest run.
- **`full` profile math is borderline impractical if `scale` repeats `startup`:** `full` without soak is **~31 min** (1 run per non-zero `N`) or **~72+ min** (if 30 startup reps run per `N`), and adding `soak` across 3 targets adds **+3.05 hours**. `smoke` (~13–30 s for 1 target, ~1 min for 3) is CI-viable.

---

## 1. Target Capability Matrix

| Target | Tag exists? | Artifact & verified SHA-256 | License | Headless runnable (no Steam/systemd)? | Echo fixture compatible? | Session / ACK facts | Sources |
|---|---|---|---|---|---|---|---|
| **ZeroDeck** (`ygorsimoes/zerodeck`) | `main` = `8d5ca8e` (dev baseline; release binaries built in repo) | `zerodeckd` = **2.9 MiB** (Linux x86_64, per `docs/architecture/performance-budget.md:27`); system Python `>=3.10` | `MIT` | **Yes** — `ZERODECK_DISABLE_CEF=1`, `--host 127.0.0.1 --port <P>`, temp `HOME`/`DECKY_USER_HOME`/`UNPRIVILEGED_PATH`/`PRIVILEGED_PATH` | **Yes** (with explicit `api_version: 1`, `author`, `flags`, `package.json` `version`) | Multi-WS allowed; `type: 3` ACK evicts completed replay cache (cap `256`, TTL `300 s`) | `apps/daemon/config.blood:156-254`, `packages/runtime/gateway_http/ws_loop.blood:214`, `packages/runtime/replay/cache.blood:33-46` |
| **Decky Loader Official** (`SteamDeckHomebrew/decky-loader`) | **Yes** — `v4.0.0` (2026-12-16, commit `374ac9bbe242945d5a2bbe83deb23e16437dbf4e`) | `PluginLoader` **35,324,064 B (33.69 MiB)**, SHA-256 `e8f10df8b2f7e213c70edf64567575bcffffe361518b03b5b023f1e9688560b5` (verified by download + `sha256sum`, matches GitHub digest); PyInstaller onefile + UPX, embedded **Python 3.14.8** | `GPL-2.0` | **Conditional / Container-only** — **no `DISABLE_CEF` flag**; always polls `http://localhost:8080` every 5 s and invokes `killall -s SIGTERM steamwebhelper` if Decky already loaded. Must set `LINUX_SERVICE_MANAGER=none`, `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`, `UNPRIVILEGED_USER=<real user>`, `SERVER_PORT=<P>`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`. **Mark `not_comparable` on a live Steam host.** | **Yes** (must set `api_version: 1`, `author`, `flags`; if `package.json` exists, must have `"version"`) | **Single WS session** (closes prior `self.ws` unconditionally); `type: 3` ACK pops from unbounded `pending_responses` | [Release v4.0.0](https://github.com/SteamDeckHomebrew/decky-loader/releases/tag/v4.0.0), [build.yml:52-55](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/.github/workflows/build.yml#L52-L55), [wsrouter.py:92-97](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L92-L97) |
| **Decky Loader Rust fork** (`beallio/decky-loader`) | **Yes** — `v4.0.0-rust.7` (2026-12-23, commit `9bef19f95ecd049ab68df749bf8cbda8f1acbfbd`, tracks upstream `v4.0.0` `374ac9bb`) | `decky-loader-runtime-linux-x86_64.zip` **26,892,211 B (25.65 MiB)**, SHA-256 `e92af61ba8e3ad5265479c9f18c6c1e27171f9104e33ab6286afa566d8882e61` (verified against release digest and `SHA256SUMS`); unpacked **72,005,410 B (68.67 MiB)**, 337 entries; embedded **Python 3.14.8** (`DeckyPluginWorker` onedir + `_decky_native_json` 0.1.0) | `GPL-2.0-only` | **Yes** — explicit CLI (`--worker`, `--plugin-root`, `--homebrew`, `--user`, `--assets`, `--locales`, `--listen 127.0.0.1:<P>`), **`--inject-frontend false` default**, `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`. Self-contained ZIP (no Steam/systemd needed when invoked directly). Note: README says systemd required only for installed user service. | **Yes** (same manifest constraints as Official Decky; `--worker-mode fork` default shares launcher pages vs `exec` separate processes) | **Multi-WS for anonymous clients** (only closes prior socket with matching `?client_id=`); `type: 3` ACK removes from per-session `pending` | [Release v4.0.0-rust.7](https://github.com/beallio/decky-loader/releases/tag/v4.0.0-rust.7), [main.rs:36-135](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/main.rs#L36-L135), [transport.rs:139-174](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L139-L174) |

### Additional Verified Release Assets

**`SteamDeckHomebrew/decky-loader` `v4.0.0`** (other platforms recorded for completeness, not downloaded):
- `PluginLoader-arm64`: 34,493,272 B (`sha256:2c448e6610275d649f94e0e8c55b1b48b8f3cc49c591a7083e0a929d1ec2e5d6`)
- `PluginLoader-mac`: 14,773,040 B (`sha256:7cb6f76837e2de431503175062953fc55cbea519205d23668fa9d1502a67dae1`)
- Windows builds (`PluginLoader-win*.exe`): 15.3–15.7 MB each.

**`beallio/decky-loader` `v4.0.0-rust.7`** (all Linux x86_64 assets):
- `decky-loader-runtime-linux-x86_64.zip`: 26,892,211 B (`sha256:e92af61ba8e3ad5265479c9f18c6c1e27171f9104e33ab6286afa566d8882e61`)
- `build-result.json`: 1,154 B (`sha256:fb5ea8f3260daf969dad0e9cd79bc7bd0127eb0337a93c2ad49949084859f357`) — confirms `python: "3.14.8"`, `frozen: true`, `json_encoder.selected: "rust"`, `source_baseline.commit: "374ac9bbe242945d5a2bbe83deb23e16437dbf4e"`.
- `SHA256SUMS` and `decky-loader-runtime-linux-x86_64.zip.sha256`: 104 B each (`sha256:7cd7a7cd8261debc6bc1fa796f7290e099238205ab79f400bf96cf0dc7eed5de`).

ZIP contents breakdown (`decky-loader-runtime-linux-x86_64.zip`, inspected without extraction/execution):
- `decky-loader-runtime`: 9,444,128 B (9.01 MiB)
- `DeckyPluginWorker`: 5,271,072 B (5.03 MiB)
- `_internal/libpython3.14.so.1.0`: 33,607,856 B (32.05 MiB)
- `_internal/_decky_native_json.cpython-314-x86_64-linux-gnu.so`: 406,208 B
- `_internal/libstdc++.so.6`: 2,260,296 B, `_internal/base_library.zip`: 1,394,410 B
- `assets/` (includes `.js.map` source maps totaling ~6+ MiB, e.g., `chunk-zkMiUwRl.js.map` = 3,974,934 B and `chunk-TkIdG5Nn.js.map` = 1,218,093 B)
- `locales/` (25 JSON files), `install.py` (304,544 B), `process_observer.py` (4,070 B), `bundle.json` (75,731 B).

---

## 2. Protocol Evidence (Tag-Pinned Citations)

### Routes, Auth, and Middleware

| Mechanism | Official Decky `v4.0.0` | Rust Fork `v4.0.0-rust.7` | ZeroDeck `8d5ca8e` |
|---|---|---|---|
| `GET /auth/token` | Returns ephemeral UUID v4 `text/plain` ([main.py:98,175-176](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/main.py#L98), [helpers.py:22](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/helpers.py#L22)). Exempt only when exact `str(rel_url) == "/auth/token"` ([helpers.py:40](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/helpers.py#L40)). | Returns UUID v4 (or `--auth-file`) `text/plain` ([transport.rs:369,517-524](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L517-L524)). Exempt only with no query string ([transport.rs:627](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L627)). Enforces loopback `Host` & `Origin` ([transport.rs:584-614](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L584-L614)). | Returns 64-hex ephemeral token + `X-ZeroDeck-Capabilities: full-sync-at-most-once,qam-status-v2` (`docs/architecture/wire-protocol.md:14-18`, `apps/daemon/config.blood:304-308`). Enforces loopback `Host` allowlist. |
| `GET /ws?auth=<token>` | **Crashes with `KeyError` (HTTP 500) if `auth` query param is absent**; returns `403` on mismatch ([wsrouter.py:85-86](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L85-L86)). | Returns `403` if `auth` missing or wrong; accepts optional `?client_id=` (≤128 B) ([transport.rs:653-661](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L653-L661)). | Returns `403` if `auth` missing/wrong; accepts optional `?session=` (1–64 chars `[A-Za-z0-9-]`, else `400`) (`packages/runtime/gateway_http/ws_upgrade.blood:206-236`). |
| `utilities/ping` | `async def ping(self, **kwargs): return "pong"` ([utilities.py:55,216-217](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/utilities.py#L216-L217)). Call with `args: []`. | `exact(&args, 0)?; Ok(json!("pong"))` ([backend.rs:372-375](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/backend.rs#L372-L375)). **Rejects non-empty `args`.** | Returns `"pong"` (`apps/daemon/dispatch.blood:967-970`). |
| `loader/get_plugins` | `async def get_plugins(self)` — **takes 0 args**; returns `[{name, version, load_type, disabled}]` ([loader.py:101,139-141](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/loader.py#L139-L141)). | `exact(&args, 0)?` — **takes 0 args**; returns `[{name, version, load_type, disabled, error?}]` ([backend.rs:346-349](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/backend.rs#L346-L349), [workers.rs:566-592](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/workers.rs#L566-L592)). | Returns 9-field `PluginSummary[]` (or `{revision, plugins}` if `[{"include_revision": true}]`) (`apps/daemon/dispatch.blood:977-986`, `apps/daemon/worker.blood:60-65`). **Shared client must send `args: []`.** |
| `loader/call_plugin_method` | `args: [plugin_name, method_name, *rest]` ([loader.py:103,224-232](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/loader.py#L224-L232)) → `getattr(self.Plugin, method)(*args)` ([sandboxed_plugin.py:210](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/plugin/sandboxed_plugin.py#L210)). Rejects `_`-prefixed methods. | Same positional array; forwards `args[2..]` as raw JSON text without re-parsing ([backend.rs:350-360,424-452](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/backend.rs#L424-L452)). | Same positional array (`apps/daemon/dispatch.blood:669-721,1003-1005`). Rejects empty or `_`-prefixed methods with `PermissionError`. |
| Envelope `type` codes | `-1=ERROR, 0=CALL, 1=REPLY, 2=DISCARD, 3=RECEIVED_RESPONSE, 4=FULL_SYNC, 5=EVENT` ([wsrouter.py:14-24](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L14-L24)). | Identical integer codes ([transport.rs:739-755,836-852](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L739-L755)). | Identical integer codes (`packages/contracts/wire.blood:29-35`). |
| `ERROR (-1)` payload shape | **Inconsistent inside Decky itself:** `_call_route` emits `{"name", "message", "traceback"}` ([wsrouter.py:75](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L75)); `RouteNotFoundError` emits `{"name", "error", "traceback"}` ([wsrouter.py:147](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L147)). | Mirrors the exact same quirk: `"error"` for `RouteNotFoundError`, `"message"` otherwise ([transport.rs:845-851](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L845-L851)). | Always emits `{"name", "error", "traceback": null}` (`apps/daemon/dispatch.blood:17-19`, `packages/contracts/wire.blood:109-114`). **Client parser must accept both `error` and `message`.** |
| Single WS session vs multi-WS | **Single session:** `if self.ws != None: await self.ws.close()` ([wsrouter.py:92-97](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L92-L97)). | **Multi-session when anonymous:** assigns `SessionKey::Anonymous(connection_id)` if `AnonymousDefault` is live; only closes prior socket on duplicate `?client_id=` ([transport.rs:139-174](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L139-L174)). | **Multi-session:** `WsLoop` appends each adopted connection without closing older ones (`packages/runtime/gateway_http/ws_loop.blood:214,319,359`; tested at `gateway_tests.blood:663`). |
| `RECEIVED_RESPONSE (3)` ACK | **Required to free memory:** `write()` stores every reply in `self.pending_responses[call_id]`; only `type: 3` or `FULL_SYNC` omission pops it ([wsrouter.py:52-58,150-152,154-163](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/wsrouter.py#L52-L58)). | **Required to free memory:** `type: 3` calls `session.pending.remove(&call_id)` ([transport.rs:744-750](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L744-L750)). | **Bounded eviction:** `type: 3` evicts completed entries from `ReplayCache` (capacity `256`, TTL `300 s`, max bytes `64 MiB`; `apps/daemon/dispatch.blood:1183`, `packages/runtime/replay/cache.blood:33-50`). |
| Plugin static assets path | Serves `/plugins/{name}/assets/*` from `dist/assets/` ([loader.py:149-153](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/loader.py#L149-L153)). | Serves from `dist/assets/` ([transport.rs:1010](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/transport.rs#L1010)). | Serves from `<plugin_dir>/assets/` (`docs/architecture/wire-protocol.md:33`). Harmless for backend-only echo fixture. |
| **Hidden startup noise: updater timer** | `sleep(30)` then calls `check_for_updates()` (outbound HTTPS to GitHub), then every 6 h ([updater.py:140-146](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/updater.py#L140-L146)). **No disable flag.** | `INITIAL_CHECK_DELAY = 30s`, `UPDATE_CHECK_INTERVAL = 6h` ([updater.rs:28-29,82-98](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/updater.rs#L28-L29)). Can redirect via `--github-api` to dead loopback. | **No background updater loop in `zerodeckd`.** |

### Auth Token & Message ID Details

- On all three targets, the auth token is **reusable** for the lifetime of the daemon process (not one-time).
- Use monotonically increasing integer call IDs starting at `1` (both competitors accept `i64`; ZeroDeck expects `u64`).
- `CALL` payload requires `{"type": 0, "id": <int>, "route": "<route>", "args": [...]}`. Always send `"args": []` explicitly for zero-arg routes.
- ZeroDeck's `FULL_SYNC (4)` checks `(session, id, route, canonical_args_json)`; competitors key only by `id` (per session on Rust, global on Official). Using unique IDs per call avoids cross-target replay surprises.

### Echo Fixture Manifest Compatibility

The plan proposes `bench/fixtures/echo/{main.py, plugin.json, package.json}`. To load **unmodified** in all three targets:
- `plugin.json` **must** include `"name"` (non-empty string), `"author"` (string), `"flags": []` (array of strings), and `"api_version": 1`.
  - Why: Official Decky ([plugin.py:42-45](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/plugin/plugin.py#L42-L45)) and Rust fork ([workers.rs:1533-1583](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/workers.rs#L1533-L1583)) **fail** without `author` and `flags`, and default `api_version` to `0` (rejecting positional `loader/call_plugin_method`). ZeroDeck defaults `api_version` to `1` (`apps/daemon/worker.blood:149`), `author` to `""`, and `flags` to `[]` (`worker.blood:197`).
- `package.json`: optional on all three, **but if included it must contain `"version": "0.1.0"`** (Official Decky reads `package_json["version"]` unconditionally at [plugin.py:37](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/plugin/plugin.py#L37); Rust fork rejects a `package.json` without string/null `version` at [workers.rs:1600-1610](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/workers.rs#L1600-L1610)).
- `main.py`: `class Plugin: async def echo(self, value): return {"plugin": "<unique-name>", "value": value}` — matches `deploy/update/tests/fixtures/ci-echo/main.py` and works across all three loaders (with each generated copy `bench-echo-01..20` having a unique `plugin.json` `"name"` and matching directory name).

---

## 3. Comparability Matrix & Runtime Semantics

| Dimension | ZeroDeck (`8d5ca8e`) | Decky Official `v4.0.0` | Decky Rust `v4.0.0-rust.7` |
|---|---|---|---|
| Startup command (headless) | `zerodeckd --host 127.0.0.1 --port <P>` | `./PluginLoader` (PyInstaller onefile, extracts to `/tmp/_MEIxxxxxx` on every start) | `./decky-loader-runtime --worker ./DeckyPluginWorker --plugin-root ... --homebrew ... --user ... --assets ... --locales ... --listen 127.0.0.1:<P> --inject-frontend false` |
| Port override | `--port` / `SERVER_PORT` | `SERVER_PORT` (default `1337`) ([localplatform.py:37-38](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatform.py#L37-L38)) | `--listen` (default `127.0.0.1:1339`) ([main.rs:94-97](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/main.rs#L94-L97)) |
| Plugin dir / data overrides | `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `DECKY_USER_HOME`, `HOME` | `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `PLUGIN_PATH` ([localplatformlinux.py:232-270](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatformlinux.py#L232-L270)) | `--plugin-root`, `--homebrew` |
| Live reload watcher | Always-on watcher on `"debug"` plugins only | `LIVE_RELOAD=0` disables `watchdog` observer ([localplatform.py:40-41](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatform.py#L40-L41)) | `LIVE_RELOAD=0` disables watcher (explicit comment: *"benchmarks rely on a quiet backend"*, [workers.rs:1074-1076](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/workers.rs#L1074-L1076)) |
| CEF disable knob | `ZERODECK_DISABLE_CEF=1` | **None** — always attempts `http://localhost:8080` every 5 s | `--inject-frontend false` (default) |
| Chown side effect | None when unprivileged | `CHOWN_PLUGIN_PATH=0` required ([localplatform.py:31-32](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatform.py#L31-L32)) | `CHOWN_PLUGIN_PATH=0` required ([main.rs:130](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/main.rs#L130)) |
| Python runtime | **System** `/usr/bin/python3` (`>=3.10`, no third-party deps) | **Bundled** CPython `3.14.8` (PyInstaller onefile + UPX) | **Bundled** CPython `3.14.8` (PyInstaller onedir `_internal/`) |
| Worker spawn model | Per-plugin `python3` subprocess via inherited Unix `socketpair()` (`apps/daemon/worker.blood`) | Per-plugin `multiprocessing.Process` fork ([plugin.py:139](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/plugin/plugin.py#L139)) | `--worker-mode fork` (default: shared `DeckyPluginWorker` launcher forks workers) or `exec` ([main.rs:84-93](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/main.rs#L84-L93)) |
| Startup helper probe | `probe_python_host_detail` (`worker.blood:628-768`) | `python3 -c 'import sys; ...'` ([helpers.py:92-104](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/helpers.py#L92-L104)) | `DeckyPluginWorker --describe` unless `--sdk-version` & `--python-version` passed ([main.rs:380](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/main.rs#L380)) |
| Compiled/native plugins | Yes (`plugin.json` `backend`) | No | Yes (`plugin.json` `backend`, [workers.rs:1584](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/backend-rust/src/workers.rs#L1584)) |
| Non-root Docker execution | Yes | Yes **only with** `LINUX_SERVICE_MANAGER=none`, `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`, `UNPRIVILEGED_USER=<current>` (and **no** debugger listening on `:8080`) | Yes (with `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`, `--user <current>`) |
| Graceful shutdown timeout | `12 s` (`config.blood:7`) | `40 s` server drain (`main.py:249`) + `5 s` per-plugin SIGKILL grace (`plugin.py:182-186`) | `5 s` HTTP drain (`transport.rs:38`) |
| Plugin startup confirmation | **Doc drift:** `docs/architecture/wire-protocol.md:183` claims a 2 s observation + probe 1, **but** `apps/daemon/worker.blood:1718,1766-1774` only runs `probe: 0` for Python workers and marks `.Ready` immediately (`startup_phase == 3u8` / 2 s observe is native-backend-only at lines `1813,1837`). | No readiness handshake (`sys.exit(0)` on failure, `sandboxed_plugin.py:124`) | Worker startup handshake |

### Legal / GPL-2.0 Assessment

- `SteamDeckHomebrew/decky-loader` (`LICENSE`, GitHub API) is **`GPL-2.0`**.
- `beallio/decky-loader` (`backend-rust/Cargo.toml:10`, GitHub API) is **`GPL-2.0-only`**.
- ZeroDeck is **`MIT`**.
- **Safe:** Downloading official release artifacts externally at runtime (never committed/vendored into the repo), executing them as separate black-box processes via HTTP/WebSocket, and reading public behavior/protocols.
- **Unsafe / forbidden:** Copying code snippets, helper scripts, fixture templates, or unit files from either upstream repo into ZeroDeck or `bench/`. Do not vendor upstream binaries into git or container images shipped by ZeroDeck.

---

## 4. Isolation Risks on a Steam Deck

1. **Official Decky install footprint** ([dist/plugin_loader-release.service:10-14](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/dist/plugin_loader-release.service#L10-L14), [dist/uninstall.sh:8-19](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/dist/uninstall.sh#L8-L19)):
   - Binary: `${USER_DIR}/homebrew/services/PluginLoader` (typically `/home/deck/homebrew/services/PluginLoader`)
   - Data/plugins/settings/logs: `${USER_DIR}/homebrew/{plugins,settings,data,logs}`
   - Systemd units: `/etc/systemd/system/plugin_loader.service` (`User=root`, **`KillMode=process`** — stopping the unit does **not** automatically kill orphan plugin children!) and/or `${USER_DIR}/.config/systemd/user/plugin_loader.service`.
   - Note: `dist/install_release.sh` is deprecated and exits `1`; installation uses the external `decky-installer` repo.
2. **Rust fork install footprint** ([scripts/install-to-deck.sh:72,1131-1132](https://github.com/beallio/decky-loader/blob/v4.0.0-rust.7/scripts/install-to-deck.sh#L72)):
   - User-service deployment under `$homebrew/services/.decky-user-deploy/$unit` and `~/.config/systemd/user/plugin_loader.service` (no `sudo` for normal plugins).
   - Legacy migration state under `/var/lib/decky-loader-runtime/legacy-migrations/$target_uid/$unit`.
3. **Catastrophic live-Deck hazards if running Official Decky `v4.0.0` "side by side":**
   - **Hardcoded CEF attack:** `injector.py:12` hardcodes `BASE_ADDRESS = "http://localhost:8080"`; `helpers.py:53` hardcodes `http://localhost:1337/frontend/%s`. Even with `SERVER_PORT=1339`, an isolated `PluginLoader` **will connect to Steam's live CEF debugger on `:8080`**, see `window.deckyHasLoaded == true` (from the user's real Decky!), and execute `killall -s SIGTERM steamwebhelper` ([main.py:239-243](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/main.py#L239-L243), [localplatformlinux.py:225](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatformlinux.py#L225)).
   - **Systemd mutation at startup:** `main.py:88-91` unconditionally runs `systemctl start/stop steam-web-debug-portforward.service` unless `LINUX_SERVICE_MANAGER=none` is set ([localplatformlinux.py:11-26](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatformlinux.py#L11-L26)).
   - **Permission mutation:** `CHOWN_PLUGIN_PATH` defaults to `"1"` on both Official Decky and Rust fork, calling `chown -R` / `chmod 755` on the plugin tree (`plugin.py:50-60`, `main.rs:130`).
   - **`UNPRIVILEGED_USER` fallback to `deck`:** If `UNPRIVILEGED_PATH` is `/tmp/...` without `UNPRIVILEGED_USER`, Official Decky falls back to `'deck'` ([localplatformlinux.py:282-292](https://github.com/SteamDeckHomebrew/decky-loader/blob/v4.0.0/backend/decky_loader/localplatform/localplatformlinux.py#L282-L292)), crashing in `pwd.getpwnam('deck')` if no `deck` user exists (e.g. generic Linux / Docker).
   - **PyInstaller `/tmp/_MEIxxxxxx` leftover:** Official `PluginLoader` extracts ~35+ MiB to `/tmp` on every start and runs `chmod 755` on it (`main.py:8-9`); abrupt `SIGKILL` leaves stale `_MEI*` directories filling `/tmp` (often a small tmpfs on SteamOS!).
4. **Safe alternative:** Do **not** install Decky's systemd service to benchmark it. Run all three targets directly as plain unprivileged processes inside an isolated **network namespace** (or container with no `:8080` listener, e.g., `--network=none` + loopback) so Official Decky cannot reach Steam's debugger or GitHub. **Fairness impact:** running all three in the same isolated namespace/cgroup with the same absence of Steam keeps the comparison fair — just label the population `headless-netns` (never mix with Game Mode). Note that **ZeroDeck itself** should also run with `--network` isolated or `--github-api` redirected for Rust so the 30 s updater check behaves consistently.

---

## 5. Cross-Check Against ZeroDeck (`8d5ca8e`)

| Item | Plan claim | Actual ZeroDeck code | Verdict |
|---|---|---|---|
| Shared routes (`GET /auth/token`, `/ws?auth=`, `utilities/ping`, `loader/get_plugins`, `loader/call_plugin_method`) | Converge across all 3 | Confirmed, **with constraint**: send `args: []` for `get_plugins` and `ping`, and send `args: [plugin, method, arg]` for `call_plugin_method` (`dispatch.blood:669-721,967-986`). | **Confirmed with caveat** |
| First-party WS client primitives in `packages/runtime/cef_cdp` | RFC 6455 + SHA-1 exists, avoids `std.crypto` | Confirmed: `packages/runtime/cef_cdp/sha1.blood:1-4` (RFC 3174 SHA-1), `transport.blood:12-16,81-94`, `ws_client.blood:40-57` (masked client frames via `ws_session.encode_masked_frame`). | **Confirmed** |
| ACK `type: 3` semantics | Required | Confirmed: `dispatch.blood:1183` evicts completed entries from `ReplayCache`. | **Confirmed** |
| Single WS session | Plan cites Official Decky closing prior session | True for Official Decky; **not** true for ZeroDeck (`ws_loop.blood:214,319,359`) or Rust fork anonymous clients (`transport.rs:139-174`). Still safe to standardize on 1 WS connection. | **Partially overstated** |
| `ERROR` payload schema | Not mentioned | ZeroDeck emits `error.error` (`dispatch.blood:17-19`); competitors emit `error.message` (except `RouteNotFoundError` which uses `error.error`). Shared client must parse both. | **Gap flagged** |
| `plugin.json` / `package.json` defaults | "Same echo fixture" | ZeroDeck defaults `api_version=1`, `author=""`, `flags=[]`, `package.json.version=None` (`worker.blood:149,197,253-287`). Competitors require `author`+`flags`, default `api_version=0`, and require `version` if `package.json` exists. | **Gap flagged** |
| `ZERODECK_DISABLE_CEF=1` | Used for headless | Implemented in `apps/daemon/config.blood:251-254`. No equivalent exists in Official Decky. | **Asymmetry flagged** |
| Existing `deploy/perf/measure.sh` / `workload.py` | Smoke only, uses `ps %cpu`, RSS, HTTP `/methods/...` | Confirmed (`measure.sh:91-97`, `workload.py:121-129`). Note `workload.py:21` already points to `deploy/update/tests/fixtures/ci-echo` — good reference, just add `package.json` (or omit it). | **Confirmed** |
| `wire-protocol.md` 2 s startup probe | Doc mentions 2 s observation | **Doc drift:** Python workers in Blood daemon (`worker.blood:1718,1766-1774`) return `.Ready` on first `probe: 0` reply; only native backends wait `NATIVE_READINESS_NS` (`1813,1837`). | **Doc drift noted** |

---

## 6. Measurement Methodology Critique

### Memory: PSS via `/proc/<pid>/smaps_rollup` at 1 Hz vs `memory.current`
- **PSS is strictly better than RSS** for comparing fork-based loaders (`decky-rust --worker-mode fork`, `decky-official` `multiprocessing.Process`) against separate-process loaders (`zerodeckd` + `python3`), because shared `libpython`/`libc` pages are divided proportionally instead of multiplied by `N=20`.
- **What PSS misses:**
  - **PyInstaller `/tmp/_MEIxxxxxx` tmpfs footprint** (`Official Decky` extracts ~35+ MiB to `/tmp` on every start; that RAM shows up in `tmpfs`/cgroup `memory.current` shmem/file cache, **not** in process PSS!).
  - **Shared pages mapped outside the cgroup** (e.g., `libc`, `libpython` shared with unrelated processes on the host get credited fractionally — minor, and noted).
  - **Kernel memory** (pipe/socket buffers, epoll, inotify, slab) — captured by cgroup v2 `memory.current`, missed by `smaps_rollup`.
  - **CEF renderer cost** (correctly excluded and documented for v1 headless).
- **Double-counting:** Summing PSS across distinct PIDs inside one cgroup does **not** double-count pages shared strictly within that cgroup (Wait: read `smaps_rollup` sequentially over 20 PIDs is non-atomic, so rapid churn can cause small jitter; deduplicating by `(pid, starttime)` is mandatory).
- **"Sampled max" at 1 Hz is honest** as long as it is never called "peak" — short allocation spikes (e.g., during startup or a burst) will be missed between 1 s ticks. Sampling at **5–10 Hz** during startup/RPC or additionally recording cgroup v2 **`memory.peak`** (Linux 5.19+) eliminates that blind spot cheaply.

### CPU: cgroup v2 `cpu.stat` (`usage_usec`)
- `delta(usage_usec) / delta(monotonic_us) * 100` where `100%` = 1 logical core is **standard and correct**.
- **Exiting workers** are automatically retained in the cgroup's cumulative `cpu.stat`, fixing a classic `/proc/<pid>/stat` bug.
- **Idle CPU measurability problem:**
  - Over `3 s` (`smoke`), a single `10 ms` tick or one Python GC cycle adds `0.33%` CPU; over `15 s` (`quick`), Linux `cpu.stat` granularity and background timer wakeups dominate noise (`0.05%–0.2%`).
  - **Worse: Official Decky and Rust fork both fire an outbound GitHub updater check at `t = 30 s`!** In `full` (`10 s` settle + `60 s` idle = `70 s`), that TLS/HTTP/error spike lands **right in the middle of every idle session** unless blocked/redirected (Rust supports `--github-api`; Official Decky cannot disable it).
  - Recommend reporting **both** `idle` CPU over `>= 30 s` AND a `cpu_ms_per_1000_calls` metric under load (much higher signal-to-noise ratio than idle %).

### Statistics & Sampling
- **Nearest-rank quantile `ceil(q*n) - 1` (0-indexed):** mathematically valid, **but** check the sample sizes in §5:
  - `smoke`: `n=10` RPC → `ceil(0.95*10)-1 = 9` (**max!**), `ceil(0.99*10)-1 = 9` (**max!**). **Do not print p95/p99 at `n=10` — they are literally `max`.**
  - `quick`: `n=500` RPC → `p95` index `474`, `p99` index `494` (6th-highest) — defensible for quick triage. `startup n=5` → `p95` = **max**.
  - `full`: `n=2000` RPC per session (`n=10000` pooled over 5 sessions) → `p99` is rock solid. **`startup n=30`** → `ceil(0.95*30)-1 = 28` (2nd-largest run), high variance — plan correctly warns this is a small-sample estimate.
- **"Never average percentiles":** Sound rule. Also note: pooling all 5 RPC sessions mixes session-level variance with call-level variance — report **both** per-session summary (median of session p95s / range) and pooled empirical quantile with `n`.
- **Throughput = `successes / total_window_duration`:** Sound (with errors reported separately).
- **10 ms readiness polling:** Quantizes startup latency to `10 ms` steps; for a native daemon starting in `15–40 ms`, that is **25–67% measurement quantization error!** Drop polling interval to **`1–2 ms`** during the first `500 ms` of startup (then back off to `10 ms` afterward) — negligible CPU cost, eliminates quantization distortion.
- **ACK inside the measured path:** Keep `type: 3` ACK **outside** the per-call RTT timer (send ACK immediately after recording `end_ns` for sequential latency), and **inside** the window for pipelined throughput (so memory stays bounded and real steady-state work is measured).
- **Warm-up & balanced ordering:** `A/B/C, B/C/A, C/A/B` is good. Watch out for **page cache / tmpfs asymmetry**: Official Decky extracts PyInstaller `/tmp/_MEI*` into fresh temp space each start, while `zerodeckd` and `decky-rust` reuse cached executable pages. Recording `startup` clearly as "warm OS page cache process restart" (as the plan does) is honest.

### Harness Overhead & Timeouts
- **Single WS with 8 in-flight:** Reasonable fairness baseline because Official Decky closes extra connections. Note ZeroDeck caps: `WORKER_MAX_CONCURRENT_CALLS = 16`, `WORKER_MAX_IN_FLIGHT = 32`, `WS_MAX_IN_FLIGHT_CALLS = 64` (`packages/contracts/limits.blood:11-45`). So `in_flight = 8` stays below all daemon caps and tests pipelining without hitting backpressure — **however**, it may not saturate a fast async backend. Keep `8` for v1 parity; document that it measures *bounded-concurrency throughput*, not max saturation.
- **Timeouts:**
  - `5 s` per call: good for echo; note ZeroDeck's server keeps running a timed-out call up to `60 s` (`RPC_TIMEOUT_NS`).
  - `30 s` startup: **may be tight for Official Decky `v4.0.0` at `N=20` plugins** on slower storage/CPU (PyInstaller extract + 20 `multiprocessing` forks + `get_system_pythonpaths` + `watchdog`). Consider `60 s` startup deadline when `N >= 10`.
  - `10 s` shutdown: **shorter than Official Decky's `shutdown_timeout=40` (`main.py:249`)** and tight with 20 plugins × `5 s` SIGKILL grace (`plugin.py:182`). After `10 s` the harness must SIGKILL the entire process group/cgroup so no orphan workers leak into the next target's run!
- **Logging discipline:** Zero per-request logging, buffered flush outside window, equivalent `LOG_LEVEL` across targets (e.g. `INFO` or `WARNING` — note Official Decky defaults to `INFO` and logs per call only at `DEBUG` except errors). Good.

### Scenarios & "Install Size" Metric
- **Good v1 core:** `startup`, `idle`, `rpc` (ping + echo seq + echo pipelined), `scale (0/1/5/10/20)`.
- **Weak / misleading in v1:**
  - **"Install size"**: Must be split into **three explicit numbers** rather than one headline: (1) *compressed download/artifact bytes*, (2) *on-disk loader + frontend bytes (excluding `.js.map` source maps or flagging them separately)*, and (3) *runtime dependency note* (`bundled Python 3.14.8` vs `system Python >=3.10`). Comparing `2.9 MiB` vs `68.67 MiB` without that breakdown is misleading.
  - **`soak (60 min)`**: Useful as an opt-in script, **low ROI in v1** (3.05 h for 3 targets; official Decky's 6 h updater won't fire again, only its 30 s check fires). Keep opt-in only, and consider `15–30 min` as a practical default.
- **Missing useful v1 dimension:**
  - **Per-plugin marginal PSS breakdown** (`launcher/daemon PSS` vs `total workers PSS` at `N=1, 5, 20`) — directly explains *why* `fork` (`decky-rust`, `decky-official`) differs from independent `exec` (`zerodeckd`, `decky-rust --worker-mode exec`).
  - **Optional `decky-rust --worker-mode exec`** row (diagnostic only) to isolate the effect of `fork` vs Rust vs Blood!

### Profile Duration Estimates

Assumptions: fast target (`ZeroDeck`, `Rust fork`) ≈ `1 s` start+stop, `1 ms` seq echo, `0.5 ms` ping, `0.3 ms` pipelined; slow target (`Official Decky` PyInstaller onefile) ≈ `4 s` start+stop, `3 ms` seq echo, `1 ms` ping, `1 ms` pipelined (scales higher at `N=10/20`). `N=0` is not duplicated between `startup` and `scale`.

Because §5 is ambiguous on whether `scale` runs **1 startup per non-zero `N`** or **`startup` reps per `N`**, both are shown:

| Profile | Interpretation | Starts / target | RPC calls / target | 1 target (fast / slow) | All 3 targets (excl. soak) | + Opt-in soak (3 targets) |
|---|---|---:|---:|---:|---:|---:|
| `smoke` (CI) | 1 run / `N` | 5 | 45–60 | ~13 s / ~28 s | ~54 s (~0.9 min) | — |
| `smoke` (CI) | `startup` reps / `N` | 6 | 45–60 | ~14 s / ~32 s | ~60 s (~1.0 min) | — |
| `quick` (default) | 1 run / `N` | 9 | 1,650–2,200 | ~71 s / ~100 s | ~4.0 min | — |
| `quick` (default) | `startup` reps / `N` | 17 | 1,650–2,200 | ~79 s / ~132 s | ~4.8 min | — |
| `full` (publish) | 1 run / `N` | 42 | 33,000–44,000 | ~9.3 min / ~12.0 min | **~30.7 min** | **+183 min (+3.05 h)** |
| `full` (publish) | `startup` reps / `N` | 158 | 33,000–44,000 | ~21.2 min / ~29.7 min | **~72.1 min** (likely **90–120 min** at `N=10/20`) | **+183 min (+3.05 h)** |

**Takeaway:**
- `smoke` in CI (**< 1 min** for 1 target) is very practical.
- `quick` (**4–5 min** for 3 targets) is great for developer iteration.
- **`full` must explicitly pin `scale` to a smaller rep count** (e.g., `5` startups per non-zero `N`, not `30`) so a 3-target campaign stays around **~30–40 min** instead of ballooning to 1.5–2 hours before even touching `soak`.

---

## 7. Risk List & Recommended Corrections (Keep / Cut / Change)

| Area | Action | Rationale |
|---|---|---|
| **Official Decky CEF hazard** | **CHANGE (critical)** | Require network-namespace / container isolation (no `:8080` listener) for Official Decky; mark `not_comparable` on any host where Steam is running. Document `LINUX_SERVICE_MANAGER=none`, `CHOWN_PLUGIN_PATH=0`, `LIVE_RELOAD=0`, `UNPRIVILEGED_USER=<user>`. |
| **30 s updater timer noise** | **CHANGE (high)** | For Rust fork pass `--github-api http://127.0.0.1:1` (or isolate network); for Official Decky isolate network namespace so DNS/TLS never hits GitHub during `idle`/`scale`. Explicitly log this in `environment.json`. |
| **Shared RPC client edge cases** | **CHANGE (high)** | Pin `loader/get_plugins` and `utilities/ping` to `args: []`. Accept both `error.error` and `error.message` in `ERROR (-1)` frames. Require explicit `author`, `flags: []`, `api_version: 1` in `plugin.json`, and `"version"` in `package.json` if present. |
| **Install size metric** | **CHANGE (high)** | Split into (a) download archive size, (b) unpacked loader+frontend size (noting `.js.map` source maps separately), and (c) bundled-vs-system Python dependency column. Never show a single ratio comparing `2.9 MiB` to `68.7 MiB`. |
| **Startup readiness polling** | **CHANGE (medium)** | Poll every `1–2 ms` for the first `500 ms` (then `10 ms`) instead of flat `10 ms` throughout, eliminating 25–67% quantization noise on fast daemons. |
| **Memory sampling** | **CHANGE (medium)** | Add cgroup v2 `memory.current` + `memory.peak` (when available) alongside 1 Hz `smaps_rollup` PSS, specifically to catch Official Decky's `/tmp/_MEIxxxxxx` tmpfs extraction and short spikes. Record `daemon/launcher PSS` vs `worker PSS` in `scale`. |
| **`full` profile `scale` reps** | **CHANGE (medium)** | Disambiguate §5: specify `scale` startup reps explicitly (e.g., `1/3/5` for `smoke`/`quick`/`full`, not `30`). Keeps `full` at ~30–40 min instead of 90–120+ min. |
| **Quantiles at `n=10` / `n=5`** | **CHANGE (medium)** | Suppress `p95`/`p99` when `n < 20` / `n < 100` (or mark `= max (insufficient n)`). Add per-session median/IQR alongside pooled RPC quantiles. |
| **Timeouts at `N=20`** | **CHANGE (low)** | Raise startup timeout from `30 s` to `60 s` for `N >= 10`. On `stop()` timeout (`10 s`), SIGKILL the entire cgroup/process group (`cgroup.kill` or `-pgid`). |
| **Single WS session + ACK `type: 3`** | **KEEP (load-bearing)** | Required by Official Decky session replacement and both competitors' unbounded `pending` maps. Keep ACK outside seq RTT timing and inside throughput window. |
| **No-retry, no-composite-score, raw JSON** | **KEEP (load-bearing)** | Honest reporting, errors as data, explicit `not_comparable` status. |
| **Reuse `cef_cdp` primitives or stdlib Python adapter** | **KEEP** | Avoids `std.crypto` and new FFI while staying compliant with ZeroDeck graph/license policy. |
| **60 min `soak` in v1 scope** | **CUT / DEFER (or shorten)** | 3.05 h for 3 targets is heavy for v1; keep as opt-in only and note `15–30 min` is enough for initial leak checks. |
| **80–90% Blood target metric** | **CUT** | Plan itself admits it is not an acceptance criterion; remove the percentage framing to avoid artificial design distortion. |
| **Diagnostic `--worker-mode exec` for Rust fork** | **ADD (optional)** | One extra config row clarifies how much PSS difference comes from `fork` vs `exec` vs language runtime. |
