# Plugin Frontend ABI (Decky 3.x, `@decky/ui` 5.x)

This document records the public browser contract ZeroDeck implements for Decky plugin frontends.
It is derived from published plugin bundles and the public `@decky/api` / `@decky/rollup`
documentation, not from copied loader code.

## Baseline

- Decky Loader 3.x, `@decky/api` 1.x with API version 2, `@decky/ui` 5.x.
- Plugin bundles are built by `@decky/rollup` with Rollup, TypeScript and Vite-compatible ESM output.
- `@decky/api` and `@decky/manifest` are bundled into the plugin. The loader must provide the
  globals below before a plugin module is evaluated.
- ZeroDeck implements the API clean-room in `frontend/src/decky/`. It does not bundle `@decky/ui`,
  `@decky/api` or any other LGPL-2.1 code.

## Globals

| Global | Contract |
|---|---|
| `SP_REACT` | Steam's React instance. `react` imports in the plugin are rewritten to this global. |
| `SP_JSX` | Steam's JSX runtime (`jsx`, `jsxs`, `Fragment`). |
| `SP_REACTDOM` | Steam's ReactDOM (`createPortal`, `createRoot`, `flushSync`). |
| `DFL` | Compatibility surface for `@decky/ui` imports. See coverage below. |
| `DeckyBackend` | `WSRouter`-compatible client (`call`, `callable`, event listeners). |
| `__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit` | `connect(version, pluginName)` hook read by `@decky/api` at module evaluation. |
| `DeckyPluginLoader` | Loader instance exposing `plugins()` for the Quick Access Menu. |
| `__zerodeckFrontendBase` | Daemon frontend base URL set by the injected bootstrap before it loads `index.js`. |
| `__zerodeckQamMode` | Effective native QAM mode `off`, `auto` or `on`, injected before `index.js`. |

The injected `frontend/bootstrap.js` installs `SP_REACT`, `SP_REACTDOM` and `SP_JSX` from the
preinstalled globals or `webpackChunksteamui` before the loader is imported. On a native ES module
client it imports Steam's own module scripts (bounded to eight, deduplicated, shape-matched) and
adopts the runtime they export; it never bundles or downloads a third-party React. If neither path
yields React, it loads the dependency-free `frontend/fallback.js` banner, reports the runtime to the
daemon and never reports the panel as ready.

The injected page bootstrap keeps a per-page state (`window.__zerodeckBootstrap`) with `pending`,
`loading`, `failed` and `active` phases. A new injection reuses only an `active` mount; a pending or
failed attempt is replaced. Before the replacement bundle runs, the previous loader releases its
socket, listeners, heartbeat, plugin bundles and React root. A loader script that never executed, or
that threw before the panel committed, therefore cannot pin the page: the next injection retries
`index.js?cef_attempt=<attempt>` in the same page.

## Bundle loading

- ESM: `GET /plugins/<manifest.name>/dist/index.js?generation=<identity>-<reload>`, where
  `<identity>` is the installed artifact `revision` when present (or `<version>-<load_type>` for
  plugins installed before revisions). The module's default export is called as a factory; its
  return value is the `Plugin` object.
- Legacy IIFE: `GET /plugins/<manifest.name>/frontend_bundle`. The bundle is evaluated as an
  expression and the resulting function receives the legacy API object.
- Assets: `GET /plugins/<manifest.name>/dist/<file>` and the Rollup public path
  `GET /plugins/<manifest.name>/<file>` (resolved inside `dist/` then `assets/`). Both are public
  GET routes behind the plugin `SafePath` jail; `data/` stays public for Decky parity.
- The bundle and dist/asset routes return `403 Forbidden` when the plugin is not loadable (disabled
  in `loader.json` or blocked by safe mode); `data/` remains available through its own route.
- The generation segment changes on artifact identity (revision/version/load type) and explicit
  debug reload, so a replaced or reinstalled entry is never served from the dynamic-import cache.
  Relative chunks keep their content-hashed names (`chunk-[hash].js` in the Vite profile); the
  strict harness rejects a plugin that ships unhashed relative chunks because a stale chunk could
  survive an update.
- A plugin failure is isolated: the loader records it, keeps other plugins loaded, and exposes the
  error through `DeckyPluginLoader.loadErrors()`. The error is cleared when the plugin is no longer
  loadable (disabled or blocked by safe mode) or is removed from the inventory. Plugins share the
  Steam page JS realm (no sandbox isolation): native ESM `import()` evaluates top-level module code
  before resolving and cannot be cancelled by a disable event or generation change. The generation
  guard protects factory execution and activation, so a stale load never runs its factory or mounts;
  a stale post-factory definition is discarded and dismounted (with any `onDismount` error caught so
  attempt resources are still released). `importTimeoutMs` is an opt-in diagnostic option
  (not configured by the shipped frontend); when set it emits a structured warning for a pending
  `import()` without cancelling evaluation.
- Legacy bundles are evaluated with indirect `eval` to preserve the completion value of an IIFE,
  including a trailing semicolon and a source-map comment, matching the published Decky contract.

## `@decky/api` version 2

`connect(version, pluginName)` returns an object with:

- `call(route, ...args)` and `callable(route)` -> `loader/call_plugin_method` with
  `[pluginName, route, ...args]`.
- `addEventListener(event, listener)` / `removeEventListener`: filtered from
  `loader/plugin_event` by plugin and event name.
- `executeInTab`, `injectCssIntoTab`, `removeCssFromTab`: current-page execution/style helpers.
- `fetchNoCors` and `getExternalResourceURL`: authenticated `/fetch` proxy with `X-Decky-Header-*`
  translation.
- `useQuickAccessVisible`, `routerHook`, `toaster`.
- `openFilePicker(select, startPath, includeFiles?, includeFolders?, filter?, extensions?, showHiddenFiles?, allowAllFiles?, max?)`
  opens the clean-room picker: directories navigate through `utilities/filepicker`, JavaScript
  `RegExp`/predicate filters run locally on returned entries, and a file or folder resolves
  `{ path, realpath }`. Cancelling rejects with `AbortError`. Folder mode never resolves a file.
  Legacy bundles get the same picker through their positional `openFilePicker` / `openFilePickerV2`;
  a string display filter is not executed. The published `@decky/api` predicate is typed as
  receiving a DOM `File`; ZeroDeck passes the daemon listing entry (`name`, `path`, `realpath`,
  `isdir`, `size`, `modified`), so predicates that call `File` methods are not supported.

Legacy bundles receive the matching `callPluginMethod` -> `loader/call_legacy_plugin_method`,
`callServerMethod`, `fetchNoCors`, `routerHook`, `toaster` and tab-style helpers.

`routerHook` does not patch Steam's internal router. `addRoute`, `addPatch` and
`addGlobalComponent` reject with `UnsupportedFeatureError` naming the feature and plugin instead of
silently storing registrations that are never applied. Plugins that require route patches must be
reported by the strict harness.

## `@decky/ui` (`DFL`) coverage

The clean-room subset currently covers: `PanelSection`, `PanelSectionRow`, `ButtonItem`,
`ToggleField`, `SliderField`, `TextField`, `Dropdown`, `DropdownItem`, `DialogButton`,
`DialogButtonPrimary`, `DialogButtonSecondary`, `Field`, `Focusable`, `ProgressBar`, `Spinner`,
`SteamSpinner`, `ModalRoot`, `ConfirmModal`, `ErrorBoundary`, `showModal`, `staticClasses`,
`quickAccessMenuClasses`, `vrDashboardClasses`, `joinClassNames`, `sleep`,
`useQuickAccessVisible`, and diagnostic module/scope search helpers. The helpers are retained as
callable stubs: `findAllModules` returns `[]`, `isKnownDflExport` returns `false` for them, and known
Steam symbols return a callable diagnostic placeholder rather than a Steam module. Compatibility
diagnostics report a resource as available, partial or not implemented together with the resource
name; this clean-room build does not claim module or scope resolution support and does not attach a plugin version to that diagnostic.

Any unknown PascalCase export resolves to a component that renders an explicit
`@decky/ui export "<name>" is not implemented` diagnostic instead of throwing during module
evaluation. This is a **functional** guarantee (the plugin and menu stay alive), not a promise of
visual parity.

## Module system, `initModules` and scope resolution

The official `@decky/ui` module system (`initModules`, `findModuleByExport`, V8 `[[Scopes]]`
resolution through CDP) is LGPL-2.1 code and is **not redistributed** with ZeroDeck. The clean-room
`DFL` subset does not import Steam's internal modules, so it does not call `initModules` or
`instrumentation/resolve_scope`.

Consequences:

- Plugins that only use the component subset and `@decky/api` load without recompilation.
- Plugins that call `findModuleByExport`, `findScope` or depend on Steam internal components will
  receive the diagnostic path and must be listed in the strict harness report.
- If the official `@decky/ui` runtime is adopted later, it must be shipped unmodified as a separate
  dynamically loaded module with its LGPL-2.1 notice, corresponding source and relinking
  information. It must not be copied into the MIT source tree. The reserved backend route name for
  that integration is `instrumentation/resolve_scope`.

## Harness profiles

- **Functional:** load ESM, legacy and frontend-only fixtures; exercise `@decky/api` calls, events,
  asset URLs, unload and reload. Fixtures use the same external globals as `@decky/rollup` output.
- **Strict:** fail on missing `DFL` exports, duplicate loads, leaked event listeners, unhandled
  plugin errors, generation reuse, or a plugin that prevents its neighbors from loading.

The current Node tests implement both profiles with injectable module/text loaders. Official
`@decky/rollup` and `@decky/ui` artifacts remain development-only test inputs; they are never
included in a ZeroDeck release archive. Per-contract coverage and known gaps are tracked in
[`compatibility-matrix.md`](compatibility-matrix.md).

## Quick Access Menu host

The QAM host keeps one React panel and selects the surface at mount time. It first resolves a visible
Steam document; the shared `SharedJSContext` document is not used for the panel when a visible
Big Picture or QAM window exists.

When the Steam bridge finds a QAM renderer (`QuickAccessMenuBrowserView` or `QuickAccessMenu`), the
host installs a transactional property patch and appends exactly one `zerodeck-qam` tab. Steam calls
the patched renderer itself; the loader never calls a React component manually. If the renderer is
missing, frozen, ambiguous or structurally incompatible, or if it fails after mount, the host
mounts the same panel as a visible page overlay.

Readiness is reported as `{surface, phase, registered, mounted, visible, reason?}`:

- `prepared`: patch installed, tab not yet observed.
- `ready`: tab observed; `mounted` becomes true when its content commits.
- `degraded`: the visible overlay is serving the panel after a native failure.
- `failed`: no usable surface.

Plugin CSS, modals, the file picker and panel focus/listeners resolve the visible `QamContext`
instead of the `SharedJSContext` document. A native tab reports `mounted` only after its React tree
commits; Steam visibility alone never claims a mount. Steam visibility is authoritative for the
native variant: hiding the tab closes the panel and stops polling, and showing it reopens the panel.
Key handling is scoped to the focused ZeroDeck panel, so Steam inputs are untouched while it is
closed. A patched renderer that has not produced a tab stays `prepared` with a pending-integration
diagnosis rather than claiming a registered QAM. Closing the native panel renders a reopen landing
so the tab never becomes an empty surface.

`qam_ready` remains the legacy compatibility boolean and follows `mounted`. The supervisor does not
treat a closed QAM, an unopened menu, Steam startup or a planned loader restart as a failure.

The QAM panel has two tabs, **Plugins** and **ZeroDeck**, with the diagnostics section rendered
inside ZeroDeck. Plugins lists enabled and disabled plugins and opens a detail containing the
plugin's `content` inside an error boundary;
enable/disable, reload, local install, uninstall and ordering sit in the managed detail. ZeroDeck
shows the installed identity, selected channel, available release, typed operation progress and
authorization state. The panel exposes Stable/Beta, exact-version, managed/full-preview and
rollback controls; plan details are collapsed by default. When the daemon advertises `cli-only`,
the panel can prepare or cancel a plan and shows the exact `admin authorize --plan <id>` handoff;
the external command prints the plan and requires explicit confirmation before approval. After that
approval the panel applies the same id through the single `apply` route, including uninstall.
`unavailable` hides the privileged actions entirely. An active preview is presented as **Leave
preview**, distinct from an offline generation rollback.
Diagnostics reports daemon, Steam
environment, CEF runtime, surface, safe mode, Python-host readiness and plugin failures.

Native mode is read from `ZERODECK_QAM_NATIVE` or `<root>/state/qam-mode.json` and injected as
`window.__zerodeckQamMode` (`off`, `auto` or `on`). `off` keeps the visible overlay; `auto` attempts
the native surface and falls back; `on` is the QA mode and still validates every structural
precondition. Opening the panel sets `useQuickAccessVisible`; Escape and the close control return
focus to the opener. The overlay retains the floating `ZeroDeck` button and `Ctrl+Shift+Z`; the
native tab has no floating toggle.

**Known limitation:** native QAM rendering and the physical Steam client remain a verification
milestone. The overlay is the functional surface until the probe and hardware QA are recorded.
