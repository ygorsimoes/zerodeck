# Decky contract compatibility matrix

What ZeroDeck currently guarantees for Decky plugin contracts, where each guarantee is tested, and
what is still missing. This matrix describes the code at the named test suites; it is not a promise
that every published plugin works. A plugin that depends on a "not yet" row is expected to render a
diagnostic instead of crashing the panel.

Statuses:

- **Tested** — exercised by an automated suite in this repository.
- **Partial** — works for the documented subset, with a known limit.
- **Not yet** — accepted by the compatibility layer but not applied, or not supported.

## Loading

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| ESM bundle (`package.json` `"type": "module"`) | Tested | `frontend/tests/plugin-loader.test.ts` (`ESM plugins load from the generation URL…`) | Module default export is called as a factory. |
| Legacy IIFE bundle (`frontend_bundle`) | Tested | `plugin-loader.test.ts` (`legacy IIFE plugins receive…`), `decky-api.test.ts` | Evaluated with indirect `eval`, including a trailing semicolon and source map. |
| Generation cache-busting | Tested | `plugin-loader.test.ts` (`a new artifact revision reloads…`), packaged runtime smoke | `.zerodeck-revision` digest identifies the installed artifact. |
| Failed plugin isolation | Tested | `plugin-loader.test.ts` (`one failing plugin does not prevent…`) | Errors surface through `DeckyPluginLoader.loadErrors()`. |
| Disable during import | Tested | `plugin-loader.test.ts` (`a disable event wins…`, `re-enabling…`) | A stale import never evaluates its factory. |
| `@decky/ui` `DFL` subset | Partial | `frontend/tests/decky-dfl.test.ts` | Unknown PascalCase exports render an explicit diagnostic. |
| `@decky/ui` module/scope resolution (`findModuleByExport`, `findScope`) | Not yet | — | The official runtime is LGPL-2.1 and is not redistributed; plugins get the diagnostic path. |
| `routerHook` route and patch application | Not yet | — | Registrations are stored but not applied to Steam's router. |

## `@decky/api` v2

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| `call` / `callable` → `loader/call_plugin_method` | Tested | `frontend/tests/decky-api.test.ts` | Legacy bundles use `loader/call_legacy_plugin_method`. |
| `addEventListener` / `removeEventListener` | Tested | `decky-api.test.ts`, `plugin-loader.test.ts` | Filtered by plugin and event name; listeners are disposed with the plugin. |
| `fetchNoCors` / `getExternalResourceURL` | Tested | `decky-api.test.ts` | Authenticated `/fetch` proxy with `X-Decky-Header-*` translation. |
| `openFilePicker`/`openFilePickerV2` | Tested | `frontend/tests/file-picker.test.ts`, `decky-api.test.ts` | Filters run locally on daemon listing entries, not DOM `File` objects. |
| `executeInTab` / CSS injection | Tested | `decky-api.test.ts` | Current page only. |
| `useQuickAccessVisible`, `toaster` | Partial | `frontend/src/qam/app.ts`, `view.ts`, `frontend/tests/qam-view.test.ts` | Visibility reflects the ZeroDeck overlay, which now has Plugins and ZeroDeck areas, not Steam's native QAM tab. |

## Transport and lifecycle

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| WebSocket `CALL`/`REPLY`/`ERROR`/`DISCARD` | Tested | `frontend/tests/wsrouter.test.ts`, `crates/zerodeck-server` tests | |
| `FULL_SYNC` at-most-once replay | Tested | `wsrouter.test.ts`, `crates/zerodeck-server/src/ws_sync.rs` tests | Mutating replays without a recorded outcome return an indeterminate error. |
| Reconnect with a fresh auth token | Tested | `wsrouter.test.ts` | One stable session id per page load. |
| Per-call deadline | Tested | `crates/zerodeck-plugin-host/src/lib.rs` (`rpc_timeout…`), server WS/HTTP tests | The worker keeps running; the call is not retried automatically. |
| Plugin inventory and events | Tested | `plugin-loader.test.ts`, `crates/zerodeck-core/src/tests/manager.rs` | `loader/plugins_changed`, `zerodeck/plugin_reloaded`, `zerodeck/frontend_reloaded`. |
| Backend/enable/disable/reload/order RPCs | Tested | `crates/zerodeck-core/src/tests/manager.rs`, `crates/zerodeck-server` tests | |
| Safe mode (no third-party execution) | Tested | `crates/zerodeckd/tests/daemon.rs` (`safe_mode_lists_plugins_without_running_them`) | Install/enable/reload answer `SafeModeError`. |

## Packaging and Steam

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| Packaged daemon + Python worker over WebSocket | Tested | `deploy/update/tests/runtime-smoke.mjs` (CI `docker` job) | Calls a real backend method through the protocol the frontend uses. |
| Packaged frontend bundle served by the daemon | Tested | packaged runtime smoke | Asserts `index.js`, `bootstrap.js` and `fallback.js` are non-empty; rendering is not executed. |
| Browser-executed frontend harness | Not yet | — | Planned; needs a DOM/browser runtime decision so CI runs the packaged bundle end to end. |
| Native Steam QAM tab | Not yet | — | The current QAM host is a page overlay; it works before Steam-internal integration. |
| Physical Steam Deck / SteamOS behavior | Not yet | — | Optional, recorded in pull requests or release notes, never a merge gate. |

## Keeping this current

Add or update a row when a contract, a fixture or a suite changes. A "Tested" row must name the
suite that fails when the contract regresses; a "Partial"/"Not yet" row must state the limit so a
compatibility report can be triaged without reading the implementation.
