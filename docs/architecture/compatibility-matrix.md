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
| `ConfirmModal` plugin children | Tested | `frontend/tests/decky-dfl.test.ts` (`ConfirmModal renders plugin children between the description and the actions`, `ConfirmModal renders children when title and description are absent`) | Children render between the description and the action row. |
| `DialogCheckbox` | Tested | `frontend/tests/decky-dfl.test.ts` (`DialogCheckbox renders a checked input with its label and description`, `DialogCheckbox tolerates value and selected aliases for checked`, `DialogCheckbox renders its disabled state`, `nextCheckboxState returns the toggled checked state`) | Accepts `checked`, `value` and `selected`; `onChange`/`onClick` receive the toggled state. |
| DFL `isKnownDflExport` | Tested | `frontend/tests/decky-dfl.test.ts` (`isKnownDflExport distinguishes implemented exports from diagnostics`) | Separates implemented exports from the diagnostic fallback. |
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
| `useQuickAccessVisible`, `toaster` | Partial | `frontend/src/qam/app.ts`, `view.ts`, `frontend/tests/qam-view.test.ts` | Visibility reflects the ZeroDeck panel, whether mounted in Steam's Quick Access Menu or the overlay, not Steam's own QAM tab state. |

## Transport and lifecycle

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| WebSocket `CALL`/`REPLY`/`ERROR`/`DISCARD` | Tested | `frontend/tests/wsrouter.test.ts`, `crates/zerodeck-server` tests | |
| `FULL_SYNC` at-most-once replay | Tested | `wsrouter.test.ts`, `crates/zerodeck-server/src/ws_sync.rs` tests | Mutating replays without a recorded outcome return an indeterminate error. |
| Reconnect with a fresh auth token | Tested | `wsrouter.test.ts` | One stable session id per page load. |
| End-to-end call deadline | Tested | `crates/zerodeck-plugin-host/src/lib.rs` (`rpc_timeout_reports_without_killing_the_worker`), `crates/zerodeck-server/src/lib.rs` (`ws_deadline_covers_the_whole_dispatch_not_only_the_worker_reply`, `http_call_timeout_answers_gateway_timeout`) | Starts at admission and covers slot waits, worker readiness, IPC reservation, queueing and the reply. The worker keeps running; the call is not retried automatically. |
| Per-connection and global call limits | Tested | `crates/zerodeck-server/src/lib.rs` (`ws_rejects_calls_beyond_pending_capacity`, `global_call_limit_bounds_calls_across_connections`) | 64 in-flight + 1024 queued per connection; 256 calls globally. Excess per-connection calls answer `TooManyPendingCalls`. |
| Per-plugin call slots and oversized-call rejection | Tested | `crates/zerodeck-plugin-host/src/lib.rs` (`per_plugin_call_slots_serialize_calls_beyond_the_limit`, `oversized_calls_are_rejected_before_entering_the_ipc_queue`) | 16 concurrent calls per plugin; calls over 4 MiB are rejected before entering the IPC queue. |
| Queued IPC byte budget | Tested | `crates/zerodeck-plugin-host/src/supervisor.rs` (`queued_bytes_blocks_until_capacity_is_released`) | 8 MiB of queued caller IPC bytes per plugin; the reservation is released when the writer dequeues the line. |
| Python worker dispatch concurrency | Tested | `hosts/python/tests/test_ipc.py` (`test_dispatch_concurrency_never_exceeds_max_in_flight`, `test_blocked_dispatch_stops_the_reader_at_the_cap`) | 32 concurrent dispatches by default (`--max-in-flight`); the reader stops at the cap to apply backpressure. |
| Interrupted plugin install recovery | Tested | `crates/zerodeck-core/src/tests/installer.rs` (`reconcile_rolls_back_a_published_but_unconfirmed_replacement`, `reconcile_removes_an_unconfirmed_first_install`, `reconcile_restores_a_prepared_tree_whose_target_was_already_parked`, `reconcile_refuses_to_guess_when_an_unconfirmed_candidate_lost_its_backup`, `reconcile_fails_closed_for_a_published_first_install_without_identity`, `reconcile_keeps_the_old_tree_when_a_prepared_swap_never_started`, `reconcile_preserves_an_ambiguous_legacy_backup`, `uninstall_state_cleanup_removes_the_journal_and_parked_trees`, `failed_confirmation_rolls_back_instead_of_reporting_success`), `crates/zerodeckd/tests/daemon.rs` (`daemon_refuses_to_start_with_an_ambiguous_plugin_installation`) | A durable journal rolls an unconfirmed candidate back, keeps a confirmed install and fails closed on ambiguity; `--check-config` stays read-only. |
| Descriptor-relative plugin file serving | Tested | `crates/zerodeck-server/src/lib.rs` (`http_static_and_plugin_routes_serve_mime_types_and_block_traversal`), `crates/zerodeck-platform/src/lib.rs` (`safe_path_open_serves_the_exact_object_inside_the_jail`, `safe_path_open_rejects_symlinks_and_parent_components`, `safe_path_open_rejects_directories_and_sockets`) | Static, asset and data routes serve bytes and metadata from the descriptor opened through the jail; symlinks, directories, FIFOs, sockets and traversal are rejected. Hardlinks remain outside the guarantee. |
| Plugin inventory and events | Tested | `plugin-loader.test.ts`, `crates/zerodeck-core/src/tests/manager.rs` | `loader/plugins_changed`, `zerodeck/plugin_reloaded`, `zerodeck/frontend_reloaded`. |
| Backend/enable/disable/reload/order RPCs | Tested | `crates/zerodeck-core/src/tests/manager.rs`, `crates/zerodeck-server` tests | |
| Safe mode (no third-party execution) | Tested | `crates/zerodeckd/tests/daemon.rs` (`safe_mode_lists_plugins_without_running_them`) | Install/enable/reload answer `SafeModeError`. |
| Panel interaction and failure isolation | Tested | `frontend/tests/qam-interaction.test.ts` | Clicking a plugin row selects it, the close control toggles the panel, a busy plugin disables its actions and shows progress, and a throwing panel renders the boundary fallback instead of unmounting the host. |

## Packaging and Steam

| Contract | Status | Evidence | Notes |
|---|---|---|---|
| Packaged daemon + Python worker over WebSocket | Tested | `deploy/update/tests/runtime-smoke.mjs` (CI `docker` job) | Calls a real backend method through the protocol the frontend uses. |
| Compiled native backend (`plugin.json` `backend`) | Tested | `crates/zerodeck-plugin-host/src/lib.rs` (`supervisor_runs_native_backend_over_private_socket`, `native_backend_that_connects_then_exits_is_not_confirmed`), `crates/zerodeck-core/src/tests/discovery.rs` | Runs a plugin-relative executable over a `0700` data directory or root-owned `0711` socket directory, with a `0600` socket and `DECKY_PLUGIN_SOCKET`. Readiness is connection plus a short liveness window because the public SDK has no Python startup probe. `root` + `backend` is refused. |
| `"root"` plugin on a daemon without privileges | Tested | `crates/zerodeck-plugin-host/src/lib.rs` (`supervisor_refuses_root_plugin_when_the_daemon_is_unprivileged`) | Refused before the worker is spawned with `RootPluginRequiresPrivileges`; plugin code, settings and data are preserved for a later privileged daemon. |
| Packaged frontend bundle served by the daemon | Tested | packaged runtime smoke | Asserts `index.js`, `bootstrap.js` and `fallback.js` are non-empty; rendering is not executed. |
| Steam client module-system detection | Tested | `frontend/tests/steam-adapter.test.ts`, `frontend/tests/steam-esm.test.ts` (`resolves React from Steam module scripts without touching the page`, `the resolver prefers preinstalled globals over the module bridge`) | Webpack and preinstalled React globals bootstrap synchronously. A native ES module client resolves React, ReactDOM and JSX by importing Steam's own module scripts (bounded, deduplicated, failing closed). A physical Steam ESM build is not yet verified. |
| CEF runtime report and diagnostics | Tested | `crates/zerodeck-cef/src/state.rs` (`incompatible_runtime_is_reported_without_consuming_the_failure_budget`, `late_incompatible_report_cannot_downgrade_an_active_mount`, `a_new_context_clears_the_incompatible_diagnosis_immediately`), `crates/zerodeck-server/src/lib.rs` (`http_bootstrap_report_requires_auth_and_rejects_a_stale_attempt`), `frontend/tests/cef-report.test.ts` | `POST /cef/bootstrap` is bound to the current instance, context and attempt; an incompatible client does not enter safe mode and is re-probed on context change or after 60 s. |
| Host OS and Steam client channel | Tested | `crates/zerodeck-platform/src/environment.rs` tests, `crates/zerodeck-updater/src/doctor.rs` tests, `frontend/tests/qam-view.test.ts` (`diagnostics report SteamOS, the Steam client and an unsupported ESM client`) | `/cef/status` reports `environment` (os-release fields, client channel, client running, CEF marker), a stable top-level `reason_code`, and `client` (runtime, strategy, bounded reason). Discovery distinguishes refused, timed-out and reachable-without-target endpoints; expected prerequisites never consume the failure budget. `doctor` prints the top-level reason and next action in text and JSON. Missing or ambiguous values are reported as unknown; the OS channel never substitutes for the module system actually observed. |
| Explicit Steam CEF activation | Tested | `crates/zerodeck-updater/src/steam_integration.rs` tests, `crates/zerodeck-updater/src/main.rs` (`steam-preflight`), `deploy/update/install.sh` | The installer inspects the native Steam root and marker as the desktop user, offers an opt-in marker creation after an explicit decision, and records provenance. A pre-existing or changed marker is retained; uninstall removes only a recorded, still-empty, user-owned marker. The daemon and overlay remain independent of this step. |
| Signed install manifest and plan | Tested | `crates/zerodeck-updater/src/install_manifest.rs` tests, `crates/zerodeck-updater/src/bin/zerodeck-install.rs`, `deploy/update/tests/install.sh` | The detached signature is verified before fields are interpreted. Schema, channel, expiry, SemVer/tag identity, asset name/digest/size, downgrade and free-space requirements are enforced before download. A `--min-sequence` floor is enforced only when the caller supplies one; the unprivileged installer does not, so replay is bounded by expiry and the downgrade check. The helper is a pinned release asset and never mutates. |
| Unprivileged public status | Tested | `crates/zerodeck-updater/src/public_status.rs` tests, `crates/zerodeck-updater/src/main.rs` (`run_public_status`) | Every private state write refreshes a `0644` redacted sidecar with versions, digests, phase, preview and quarantine count. `zerodeck status` falls back to it when the private `0600` state is unreadable; no paths, URLs or journal text are published. |
| Preview bundle import | Tested | `crates/zerodeck-updater/src/preview_bundle.rs` tests, `crates/zerodeck-updater/src/main.rs` (`preview import/list/install --pr`) | A bundle is verified as one unit (signed descriptor, one payload archive, qualification naming the same run, attempt, SHA, artifact, digest and size) before an atomic copy under `previews/`. The copied bytes are verified again in their final layout. Import never stages or activates. An active preview can be replaced only with `--replace`; the original anchor and previous preview stay out of GC. Channel `update`/`upgrade` refuse while a preview is active, and `update --check-only` does not move trust state. |
| Preview verification, staging, activation and offline leave | Tested | `crates/zerodeck-updater/src/preview.rs`, `crates/zerodeck-updater/tests/stage.rs` (`local_archive_stages_the_same_verified_generation`), `crates/zerodeck-updater/tests/activation.rs` (`a_preview_activates_and_leave_clears_the_session`, `an_expired_preview_never_activates`) | A descriptor is verified against a separate opt-in keyring before any field is trusted; expiry, tested commit, run/attempt, artifact id, digest and size are enforced. A managed preview can be staged, activated through the normal apply/readiness/recovery path with a durable session, and left offline to its GC-protected anchor. Ordinary updates and rollbacks refuse while a preview is active. `preview leave --channel` selects the freshest signed release with the downgrade guard relaxed only for that explicit transition; it is implemented but not yet VM-qualified. |
| Desktop actions match the installed controller | Tested | `deploy/update/tests/install.sh` (`legacy-base`, `unknown-base`) | The installer probes the installed controller's own help and writes only supported privileged actions. A 0.1.1 controller gets `update` + `upgrade --start`, no `doctor`/`uninstall` entry, and a read-only user-run diagnostics helper. |
| Browser-executed frontend harness | Tested | `deploy/update/tests/browser-smoke.mjs`, `frontend/e2e/harness.ts`, required `docker` job | The `frontend` job builds and uploads `harness.js`/`e2e.html`; the required `docker` job copies those test assets into the disposable container and runs headless Chrome against the packaged daemon, the real worker RPC and a duplicated-mount check. The image and release archives never contain the harness, and a missing Chrome fails the gate. The Playwright suite remains the expanded host entry point. |
| Native Steam QAM tab | Partial | `frontend/tests/qam-native.test.ts` | The panel portals into a container Steam offers through `__zerodeckQamContainer` or `[data-zerodeck-qam-container]`, and keeps the overlay when none exists. A physical Steam client that exposes the container is not yet verified. |
| Physical Steam Deck / SteamOS behavior | Not yet | — | Optional, recorded in pull requests or release notes, never a merge gate. ESM bootstrap and native QAM still require a physical device before they are announced as supported. |

## Keeping this current

Add or update a row when a contract, a fixture or a suite changes. A "Tested" row must name the
suite that fails when the contract regresses; a "Partial"/"Not yet" row must state the limit so a
compatibility report can be triaged without reading the implementation.
