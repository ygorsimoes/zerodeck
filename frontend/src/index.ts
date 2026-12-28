/**
 * Main frontend entry loaded by the bootstrap after Steam globals have been validated.
 *
 * Adopts the bootstrap's ownership transaction, starts the WebSocket router, installs the decky
 * plugin loader/API/DFL globals, mounts the QAM host and wires teardown so a CEF retry releases
 * sockets, listeners, timers and the React root before a replacement bundle runs.
 */

import {
  adoptCefAttempt,
  isSuperseded as attemptIsSuperseded,
  type CefInjectionInfo,
  readInjection,
} from './cef-attempt.ts';
import { createLoaderApi, installDeckyApi } from './decky/api.ts';
import { DFL } from './decky/dfl.ts';
import { PluginLoader } from './decky/plugin-loader.ts';
import { renderFallback } from './fallback-banner.ts';
import { InventorySync, resyncFromMeta, revisionFromMeta } from './inventory-sync.ts';
import { daemonOrigin, webSocketBase } from './origin.ts';
import { discoverVisibleContext } from './qam/context.ts';
import { cancelActivePickers, openFilePicker, type PickerListing } from './qam/file-picker.ts';
import { QamHost } from './qam/host.ts';
import { discoverNativeQamRenderer } from './qam/native/discovery.ts';
import { defaultQamStatus, type QamStatus } from './qam/status.ts';
import {
  claimOwner,
  createMountId,
  createOwnership,
  type OwnerMark,
  PropertyTransaction,
  releaseOwner,
  snapshotPropertyDescriptor,
  takeOwnershipHandoff,
  updateOwnerAttempt,
} from './steam/ownership.ts';
import { createEsmRegistry, createWebpackRegistry } from './steam/registry.ts';
import { detectRuntime } from './steam/runtime.ts';
import { type AuthInfo, parseAuthResponse, WSRouter } from './wsrouter.ts';

declare global {
  interface Window {
    zerodeckAuthToken?: string;
    DeckyBackend?: WSRouter;
    DeckyPluginLoader?: PluginLoader;
    deckyAuthToken?: string;
    DFL?: Record<string, unknown>;
    __zerodeckCef?: CefInjectionInfo;
    __zerodeckBootstrap?: {
      status: 'pending' | 'loading' | 'failed' | 'active';
      attempt?: string;
      instance?: string;
      context?: string;
      mount?: string;
      mode?: string;
    };
    __zerodeckTeardown?: () => void;
    __zerodeckFrontendBase?: string;
    __zerodeckQamMode?: string;
    __zerodeckSteamBuild?: string;
  }
}

const DECKY_API_KEY = '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit';

/**
 * Stable Steam runtime identity used to bound repeated native structural failures.
 *
 * `navigator.userAgent` is only a last-resort fallback: it changes when Chromium/CEF updates, not
 * when Steam updates only its UI bundle. `QamGuard` lives in `QamHost`, so a page reload or
 * `bootstrap-retry` resets the failure history even when the build identity stays the same.
 */
function readSteamBuild(scope: Window): string | undefined {
  if (typeof scope.__zerodeckSteamBuild === 'string' && scope.__zerodeckSteamBuild.length > 0) {
    return scope.__zerodeckSteamBuild;
  }
  const client = (
    scope as Window & {
      SteamClient?: { BuildID?: unknown; BuildId?: unknown; buildId?: unknown };
    }
  ).SteamClient;
  for (const value of [client?.BuildID, client?.BuildId, client?.buildId]) {
    if (typeof value === 'string' && value.length > 0) return value;
    if (typeof value === 'number' && Number.isFinite(value)) return String(value);
  }
  const userAgent = (globalThis as { navigator?: { userAgent?: unknown } }).navigator?.userAgent;
  return typeof userAgent === 'string' && userAgent.length > 0 ? userAgent : undefined;
}

// The daemon serves this bundle, so its URL names the daemon's host and port.
const origin = daemonOrigin(import.meta.url);

// The CEF attempt this bundle was served for. `bootstrap.js` puts the tuple in this module's own
// URL, so an attempt that executes late cannot adopt the mutable globals of a newer attempt. An
// active mount updates this tuple only via explicit `zerodeck:cef-attempt` re-injections.
const injected = readInjection(import.meta.url, window.__zerodeckCef);
const mount = injected.mount ?? createMountId();
let owner: CefInjectionInfo = {
  instance: injected.instance,
  context: injected.context,
  attempt: injected.attempt,
};
const claimedMark: OwnerMark = { ...owner, mount };

function isSuperseded(): boolean {
  return attemptIsSuperseded(owner, window.__zerodeckCef?.attempt);
}

function start(): void {
  document.getElementById('zerodeck-fallback')?.remove();
  const claim = claimOwner(window, claimedMark);
  if (claim === 'foreign') {
    const handoff = takeOwnershipHandoff(window, claimedMark);
    if (handoff) {
      try {
        handoff.restore();
      } catch (err: unknown) {
        console.warn('[ZeroDeck] failed to roll back the bootstrap handoff', err);
      }
    }
    try {
      releaseOwner(window, claimedMark);
    } catch {
      // Best effort: never touch a foreign loader's artifacts.
    }
    const message =
      'ZeroDeck detected another Decky loader on this page and will not overwrite it. Remove one of the loaders and restart Steam.';
    console.error(`[ZeroDeck] ${message}`);
    renderFallback(discoverVisibleContext(), message);
    return;
  }

  // Adopt the bootstrap's single ownership transaction when present so its synthesized globals and
  // strategy live exactly as long as this mounted instance; otherwise this is a direct load.
  const ownership =
    takeOwnershipHandoff(window, claimedMark) ?? createOwnership(window, claimedMark);
  let stopped = false;
  const cleanups: Array<() => void> = [];
  let qamStatus: QamStatus = defaultQamStatus;

  const runCleanups = (): void => {
    const pending = cleanups.splice(0).reverse();
    for (const cleanup of pending) {
      try {
        cleanup();
      } catch (err: unknown) {
        console.warn('[ZeroDeck] frontend cleanup failed', err);
      }
    }
  };

  // Teardown is installed before observable work. Every resource registers its own cleanup, and a
  // failing step never prevents the remaining publications or the owner marker from being released.
  const teardown = (): void => {
    if (stopped) return;
    stopped = true;
    try {
      runCleanups();
    } finally {
      try {
        ownership.restore();
      } catch (err: unknown) {
        console.warn('[ZeroDeck] failed to restore owned globals', err);
      }
      try {
        releaseOwner(window, claimedMark);
      } catch (err: unknown) {
        console.warn('[ZeroDeck] failed to release the owner marker', err);
      }
    }
  };

  if (!ownership.publish('__zerodeckTeardown', teardown)) {
    try {
      ownership.restore();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to restore owned globals', err);
    }
    try {
      releaseOwner(window, claimedMark);
    } catch {
      // Best effort: there is nothing else to release when teardown cannot be installed.
    }
    console.error('[ZeroDeck] failed to install the frontend teardown handler');
    return;
  }

  try {
    async function fetchAuthToken(signal?: AbortSignal): Promise<AuthInfo> {
      const res = await fetch(`${origin}/auth/token`, { signal });
      if (!res.ok) {
        throw new Error(`auth token request failed with HTTP ${res.status}`);
      }
      const token = await res.text();
      if (stopped || !ownership.active || signal?.aborted) {
        // The attempt that owns this fetch was replaced; never publish its token over a newer one.
        throw new Error('this frontend instance was replaced');
      }
      const parsed = parseAuthResponse(token, res.headers.get('x-zerodeck-capabilities'));
      if (
        !ownership.publish('zerodeckAuthToken', token) ||
        !ownership.publish('deckyAuthToken', token)
      ) {
        throw new Error('this frontend instance was replaced');
      }
      return parsed;
    }

    /**
     * Confirms the CEF attempt that injected this bundle. The daemon binds the confirmation to its
     * instance, the CEF target and the attempt id, so a stale page cannot acknowledge a new
     * injection. `qam_ready` is true only after the panel host committed its React tree.
     */
    async function confirmCef(router: WSRouter): Promise<void> {
      if (!owner.attempt || stopped) return;
      try {
        await router.call('zerodeck/cef/confirm', {
          ...owner,
          qam_ready: qamStatus.mounted,
          qam: qamStatus,
        });
      } catch (err: unknown) {
        console.warn('[ZeroDeck] CEF confirmation failed', err);
      }
    }

    let heartbeatInFlight = false;
    async function heartbeatCef(router: WSRouter): Promise<void> {
      if (!owner.attempt || stopped || heartbeatInFlight) return;
      heartbeatInFlight = true;
      try {
        await router.call('zerodeck/cef/heartbeat', {
          ...owner,
          qam_ready: qamStatus.mounted,
          qam: qamStatus,
        });
      } catch (err: unknown) {
        console.warn('[ZeroDeck] CEF heartbeat failed', err);
      } finally {
        heartbeatInFlight = false;
      }
    }

    // Assigned after the loader exists; `onOpen` only runs after `router.start()`.
    let inventorySync: InventorySync | undefined;
    let refreshEpoch = 0;
    let refreshQueued = false;
    let refreshPending = false;

    // `start()` retries with backoff until zerodeckd is reachable, so the UI recovers even when Steam
    // loads before the daemon is listening.
    const router = new WSRouter({
      baseUrl: webSocketBase(origin),
      refreshAuthToken: fetchAuthToken,
      onOpen: () => {
        // A reconnect may follow a daemon restart, whose inventory revision starts over at 0.
        // Bump the refresh epoch immediately so an in-flight read on the dropped socket cannot
        // suppress the new connection's initial refresh.
        refreshEpoch += 1;
        refreshQueued = false;
        refreshPending = false;
        inventorySync?.reset();
        void confirmCef(router);
        // Reconnect may follow daemon restarts, installs or a debug reload: reconcile once per open.
        requestInventoryRefresh();
      },
    });
    cleanups.push(() => router.stop());

    const onCefAttempt = (event: Event) => {
      if (stopped || !ownership.active) return;
      const detail = (event as CustomEvent<Partial<CefInjectionInfo> | undefined>).detail;
      const adopted = adoptCefAttempt(owner, detail ?? window.__zerodeckCef);
      if (adopted) {
        // Adopting a newer attempt changes confirmation identity only; the mount stays owned.
        owner = adopted;
        updateOwnerAttempt(window, claimedMark, owner.attempt);
        const state = window.__zerodeckBootstrap;
        if (state && qamStatus.mounted) {
          state.status = 'active';
          state.attempt = owner.attempt;
          state.instance = owner.instance;
          state.context = owner.context;
        }
      }
      void confirmCef(router);
    };
    window.addEventListener('zerodeck:cef-attempt', onCefAttempt);
    cleanups.push(() => window.removeEventListener('zerodeck:cef-attempt', onCefAttempt));

    if (!ownership.publish('DeckyBackend', router)) {
      throw new Error('failed to publish DeckyBackend');
    }

    // `@decky/ui` is externalized to the `DFL` global by the official plugin toolchain.
    if (!ownership.publish('DFL', DFL)) {
      throw new Error('failed to publish DFL');
    }

    const pickerDeps = {
      list: (query: Record<string, unknown>) =>
        router.call<[Record<string, unknown>], PickerListing>('utilities/filepicker', query),
    };
    const openPicker = (request: Parameters<typeof openFilePicker>[0]) =>
      openFilePicker(request, pickerDeps);
    cleanups.push(() => cancelActivePickers());

    // Install the `@decky/api` connection hook before any plugin module is imported.
    const apiScope = globalThis as object;
    const originalApiBridgeOnWindow = snapshotPropertyDescriptor(window, DECKY_API_KEY);
    const originalApiBridgeOnGlobal = snapshotPropertyDescriptor(apiScope, DECKY_API_KEY);
    installDeckyApi((version, pluginName) =>
      createLoaderApi(
        router,
        pluginName,
        {
          origin,
          getToken: () => window.zerodeckAuthToken,
          openPicker,
        },
        version,
      ),
    );
    const descriptorValue = (scope: object, key: string): unknown => {
      const descriptor = snapshotPropertyDescriptor(scope, key);
      return descriptor && 'value' in descriptor ? descriptor.value : undefined;
    };
    const globalBridge = descriptorValue(apiScope, DECKY_API_KEY);
    const apiBridge = descriptorValue(window, DECKY_API_KEY) ?? globalBridge;
    if (apiScope === window) {
      if (!ownership.adopt(DECKY_API_KEY, apiBridge, originalApiBridgeOnWindow)) {
        throw new Error('failed to publish the @decky/api connection bridge');
      }
    } else {
      // In non-browser test hosts `globalThis` and `window` can differ; track both scopes so the
      // bridge is visible to page code and still restored cleanly on teardown.
      const globalBridgeOwnership = new PropertyTransaction(apiScope);
      if (!globalBridgeOwnership.adopt(DECKY_API_KEY, globalBridge, originalApiBridgeOnGlobal)) {
        throw new Error('failed to track the @decky/api connection bridge');
      }
      cleanups.push(() => globalBridgeOwnership.restore());
      if (!ownership.publish(DECKY_API_KEY, apiBridge)) {
        throw new Error('failed to publish the @decky/api connection bridge');
      }
    }

    const loader = new PluginLoader({
      origin,
      router,
      getToken: () => window.zerodeckAuthToken,
      openPicker,
      onError: ({ name, error }) => {
        console.error(`[ZeroDeck] failed to load ${name}: ${error}`);
      },
    });
    cleanups.push(() => loader.dispose());
    if (!ownership.publish('DeckyPluginLoader', loader)) {
      throw new Error('failed to publish DeckyPluginLoader');
    }

    const runtime = detectRuntime();
    const registry =
      runtime.kind === 'webpack'
        ? createWebpackRegistry(globalThis as never)
        : runtime.kind === 'esm' || runtime.kind === 'vite'
          ? createEsmRegistry(globalThis as never)
          : undefined;
    const nativeRenderer = registry ? discoverNativeQamRenderer(registry) : undefined;

    const qam = new QamHost({
      router,
      loader,
      origin,
      getToken: () => window.zerodeckAuthToken,
      openPicker,
      home: '/home/deck',
      nativeRenderer,
      steamBuild: readSteamBuild(window),
      nativeMode: window.__zerodeckQamMode !== 'off',
      onStatusChange: (status) => {
        qamStatus = status;
        void confirmCef(router);
      },
      onReady: () => {
        // Mark only the attempt this instance owns: a late module must not confirm a newer one.
        const state = window.__zerodeckBootstrap;
        if (state && (!owner.attempt || state.attempt === owner.attempt)) {
          state.status = 'active';
          state.attempt = owner.attempt;
          state.instance = owner.instance;
          state.context = owner.context;
        }
        void confirmCef(router);
      },
    });
    cleanups.push(() => qam.unmount());
    qam.mount();

    // A CEF retry replaces the loader on the same page: release this instance before the replacement
    // bundle runs so sockets, listeners, timers and the React root never pile up.
    const stopForRetry = () => teardown();
    window.addEventListener('zerodeck:bootstrap-retry', stopForRetry);
    cleanups.push(() => window.removeEventListener('zerodeck:bootstrap-retry', stopForRetry));

    const heartbeat = setInterval(() => {
      void heartbeatCef(router);
    }, 10_000);
    cleanups.push(() => clearInterval(heartbeat));

    // Events and refreshes share one serialised chain per connection epoch so an older snapshot
    // can never overwrite a newer event, while an unresolved read from a dropped connection cannot
    // block the next epoch. The chain awaits the read only: applying a snapshot and initialising
    // plugins happen without blocking the next event.
    const inventory = new InventorySync({
      apply: (plugins) => {
        void loader.applyInventory(plugins);
      },
      onError: (err) => {
        console.warn('[ZeroDeck] failed to refresh plugins', err);
      },
    });
    inventorySync = inventory;
    cleanups.push(() => inventory.stop());

    function requestInventoryRefresh(): void {
      if (refreshQueued) {
        // A reconnect or action while a read is in flight needs its own snapshot: the pending read
        // may have started before the change and its socket may already be gone.
        refreshPending = true;
        return;
      }
      const epoch = refreshEpoch;
      refreshQueued = true;
      void inventory
        .apply(() =>
          router.call<[Record<string, unknown>], unknown>('loader/get_plugins', {
            include_revision: true,
          }),
        )
        .finally(() => {
          if (epoch !== refreshEpoch) return;
          refreshQueued = false;
          if (refreshPending && !stopped) {
            refreshPending = false;
            requestInventoryRefresh();
          }
        });
    }

    router.addEventListener('loader/plugins_changed', (...args: unknown[]) => {
      const revision = revisionFromMeta(args[1]);
      const force = resyncFromMeta(args[1]);
      void inventory.apply(async () => args[0], { revision, force });
    });
    router.addEventListener('zerodeck/resync', (...args: unknown[]) => {
      const payload = args[0];
      if (typeof payload !== 'object' || payload === null || Array.isArray(payload)) return;
      const record = payload as { revision?: unknown; plugins?: unknown };
      const revision = revisionFromMeta(record);
      if (revision === undefined || !('plugins' in record)) return;
      void inventory.apply(async () => record.plugins, { revision, force: true });
    });
    const reloadTarget = (payload: unknown): string | undefined => {
      if (typeof payload !== 'object' || payload === null || Array.isArray(payload))
        return undefined;
      const plugin = (payload as { plugin?: unknown }).plugin;
      return typeof plugin === 'string' && plugin.length > 0 ? plugin : undefined;
    };
    router.addEventListener('zerodeck/plugin_reloaded', (payload) => {
      const plugin = reloadTarget(payload);
      if (plugin) void loader.reload(plugin);
    });
    router.addEventListener('zerodeck/frontend_reloaded', (payload) => {
      const plugin = reloadTarget(payload);
      if (plugin) void loader.reload(plugin);
    });

    loader.onInventoryStale(requestInventoryRefresh);

    router.start();
    requestInventoryRefresh();
  } catch (err: unknown) {
    console.error('[ZeroDeck] frontend startup failed', err);
    teardown();
  }
}

if (isSuperseded()) {
  // The newer attempt already injected its own bundle; mounting here would create a second root
  // and could confirm the wrong attempt.
  console.warn(`[ZeroDeck] ignoring superseded CEF attempt ${owner.attempt}`);
} else {
  start();
}
