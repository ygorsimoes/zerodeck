import {
  adoptCefAttempt,
  isSuperseded as attemptIsSuperseded,
  type CefInjectionInfo,
  readInjection,
} from './cef-attempt.ts';
import { createLoaderApi, installDeckyApi } from './decky/api.ts';
import { DFL } from './decky/dfl.ts';
import { PluginLoader, type PluginSummary } from './decky/plugin-loader.ts';
import { renderFallback } from './fallback-banner.ts';
import { daemonOrigin, webSocketBase } from './origin.ts';
import { discoverVisibleContext } from './qam/context.ts';
import { cancelActivePickers, openFilePicker, type PickerListing } from './qam/file-picker.ts';
import { QamHost } from './qam/host.ts';
import { discoverNativeQamRenderer } from './qam/native/discovery.ts';
import { defaultQamStatus, type QamStatus } from './qam/status.ts';
import { claimOwner, releaseOwner } from './steam/ownership.ts';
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
    };
    __zerodeckTeardown?: () => void;
    __zerodeckFrontendBase?: string;
    __zerodeckQamMode?: string;
  }
}

// The daemon serves this bundle, so its URL names the daemon's host and port.
const origin = daemonOrigin(import.meta.url);

// The CEF attempt this bundle was served for. `bootstrap.js` puts the tuple in this module's own
// URL, so an attempt that executes late cannot adopt the mutable globals of a newer attempt. An
// active mount updates this tuple only via explicit `zerodeck:cef-attempt` re-injections.
let owner: CefInjectionInfo = readInjection(import.meta.url, window.__zerodeckCef);

function isSuperseded(): boolean {
  return attemptIsSuperseded(owner, window.__zerodeckCef?.attempt);
}

function start(): void {
  document.getElementById('zerodeck-fallback')?.remove();
  const claim = claimOwner(window, owner);
  if (claim === 'foreign') {
    const message =
      'ZeroDeck detected another Decky loader on this page and will not overwrite it. Remove one of the loaders and restart Steam.';
    console.error(`[ZeroDeck] ${message}`);
    renderFallback(discoverVisibleContext(), message);
    return;
  }
  // Teardown removes only the marker this attempt installed, never a newer instance's marker.
  const claimedMark = { ...owner };
  let stopped = false;
  let qamStatus: QamStatus = defaultQamStatus;

  async function fetchAuthToken(): Promise<AuthInfo> {
    const res = await fetch(`${origin}/auth/token`);
    if (!res.ok) {
      throw new Error(`auth token request failed with HTTP ${res.status}`);
    }
    const token = await res.text();
    if (stopped) {
      // The attempt that owns this fetch was replaced; never publish its token over a newer one.
      throw new Error('this frontend instance was replaced');
    }
    window.zerodeckAuthToken = token;
    window.deckyAuthToken = token;
    return parseAuthResponse(token, res.headers.get('x-zerodeck-capabilities'));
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

  // `start()` retries with backoff until zerodeckd is reachable, so the UI recovers even when Steam
  // loads before the daemon is listening.
  const router = new WSRouter({
    baseUrl: webSocketBase(origin),
    refreshAuthToken: fetchAuthToken,
    onOpen: () => {
      void confirmCef(router);
      // A reconnect may follow daemon restarts, installs or a debug reload: reconcile once per open.
      requestInventoryRefresh();
    },
  });
  const onCefAttempt = (event: Event) => {
    if (stopped) return;
    const detail = (event as CustomEvent<Partial<CefInjectionInfo> | undefined>).detail;
    const adopted = adoptCefAttempt(owner, detail ?? window.__zerodeckCef);
    if (adopted) {
      owner = adopted;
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
  window.DeckyBackend = router;

  // `@decky/ui` is externalized to the `DFL` global by the official plugin toolchain.
  window.DFL = DFL;

  const pickerDeps = {
    list: (query: Record<string, unknown>) =>
      router.call<[Record<string, unknown>], PickerListing>('utilities/filepicker', query),
  };
  const openPicker = (request: Parameters<typeof openFilePicker>[0]) =>
    openFilePicker(request, pickerDeps);

  // Install the `@decky/api` connection hook before any plugin module is imported.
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

  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => window.zerodeckAuthToken,
    openPicker,
    onError: ({ name, error }) => {
      console.error(`[ZeroDeck] failed to load ${name}: ${error}`);
    },
  });
  window.DeckyPluginLoader = loader;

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
  qam.mount();

  // A CEF retry replaces the loader on the same page: release this instance before the replacement
  // bundle runs so sockets, listeners, timers and the React root never pile up.
  const stopForRetry = () => {
    window.__zerodeckTeardown?.();
  };
  window.addEventListener('zerodeck:bootstrap-retry', stopForRetry);

  const heartbeat = setInterval(() => {
    void heartbeatCef(router);
  }, 10_000);

  window.__zerodeckTeardown = () => {
    if (stopped) return;
    stopped = true;
    window.removeEventListener('zerodeck:bootstrap-retry', stopForRetry);
    window.removeEventListener('zerodeck:cef-attempt', onCefAttempt);
    clearInterval(heartbeat);
    router.stop();
    qam.unmount();
    cancelActivePickers();
    loader.dispose();
    releaseOwner(window, claimedMark);
    delete window.__zerodeckTeardown;
  };

  // Events and refreshes share one serialised chain so an older snapshot can never overwrite a
  // newer event. The chain awaits the read only: applying a snapshot and initialising plugins
  // happen without blocking the next event.
  let inventoryChain: Promise<void> = Promise.resolve();
  let refreshQueued = false;
  let refreshPending = false;

  function applyInventory(read: () => Promise<PluginSummary[]>): Promise<void> {
    inventoryChain = inventoryChain
      .then(async () => {
        const plugins = await read();
        if (stopped) return;
        void loader.applyInventory(plugins);
      })
      .catch((err: unknown) => {
        console.warn('[ZeroDeck] failed to refresh plugins', err);
      });
    return inventoryChain;
  }

  function requestInventoryRefresh(): void {
    if (refreshQueued) {
      // A reconnect or action while a read is in flight needs its own snapshot: the pending read
      // may have started before the change and its socket may already be gone.
      refreshPending = true;
      return;
    }
    refreshQueued = true;
    void applyInventory(() => router.call<[], PluginSummary[]>('loader/get_plugins')).finally(
      () => {
        refreshQueued = false;
        if (refreshPending && !stopped) {
          refreshPending = false;
          requestInventoryRefresh();
        }
      },
    );
  }

  router.addEventListener('loader/plugins_changed', (plugins) => {
    applyInventory(async () => plugins as PluginSummary[]);
  });
  router.addEventListener('zerodeck/plugin_reloaded', (payload) => {
    const { plugin } = payload as { plugin?: string };
    if (plugin) void loader.reload(plugin);
  });
  router.addEventListener('zerodeck/frontend_reloaded', (payload) => {
    const { plugin } = payload as { plugin?: string };
    if (plugin) void loader.reload(plugin);
  });

  loader.onInventoryStale(requestInventoryRefresh);

  router.start();
  requestInventoryRefresh();
}

if (isSuperseded()) {
  // The newer attempt already injected its own bundle; mounting here would create a second root
  // and could confirm the wrong attempt.
  console.warn(`[ZeroDeck] ignoring superseded CEF attempt ${owner.attempt}`);
} else {
  start();
}
