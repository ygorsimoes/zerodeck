import { createLoaderApi, installDeckyApi } from './decky/api.ts';
import { DFL } from './decky/dfl.ts';
import { PluginLoader, type PluginSummary } from './decky/plugin-loader.ts';
import { daemonOrigin, webSocketBase } from './origin.ts';
import { cancelActivePickers, openFilePicker } from './qam/file-picker.ts';
import { QamHost } from './qam/host.ts';
import { type AuthInfo, parseAuthResponse, WSRouter } from './wsrouter.ts';

interface CefInjectionInfo {
  instance: string;
  context: string;
  attempt: string;
}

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
  }
}

// The daemon serves this bundle, so its URL names the daemon's host and port.
const origin = daemonOrigin(import.meta.url);

async function fetchAuthToken(): Promise<AuthInfo> {
  const res = await fetch(`${origin}/auth/token`);
  if (!res.ok) {
    throw new Error(`auth token request failed with HTTP ${res.status}`);
  }
  const token = await res.text();
  window.zerodeckAuthToken = token;
  window.deckyAuthToken = token;
  return parseAuthResponse(token, res.headers.get('x-zerodeck-capabilities'));
}

/**
 * Confirms the CEF attempt that injected this bundle. The daemon binds the confirmation to its
 * instance, the CEF target and the attempt id, so a stale page cannot acknowledge a new injection.
 * `qam_ready` is true only after the panel host committed its React tree.
 */
let qamReady = false;
async function confirmCef(router: WSRouter): Promise<void> {
  const cef = window.__zerodeckCef;
  if (!cef) return;
  try {
    await router.call('zerodeck/cef/confirm', { ...cef, qam_ready: qamReady });
  } catch (err: unknown) {
    console.warn('[ZeroDeck] CEF confirmation failed', err);
  }
}

async function heartbeatCef(router: WSRouter): Promise<void> {
  const cef = window.__zerodeckCef;
  if (!cef) return;
  try {
    await router.call('zerodeck/cef/heartbeat', { ...cef, qam_ready: qamReady });
  } catch (err: unknown) {
    console.warn('[ZeroDeck] CEF heartbeat failed', err);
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
window.addEventListener('zerodeck:cef-attempt', () => {
  void confirmCef(router);
});
window.DeckyBackend = router;

// `@decky/ui` is externalized to the `DFL` global by the official plugin toolchain.
window.DFL = DFL;

// Install the `@decky/api` connection hook before any plugin module is imported.
installDeckyApi((version, pluginName) =>
  createLoaderApi(
    router,
    pluginName,
    {
      origin,
      getToken: () => window.zerodeckAuthToken,
      openPicker: (request) =>
        openFilePicker(request, {
          list: (query) => router.call('utilities/filepicker', query),
        }),
    },
    version,
  ),
);

const loader = new PluginLoader({
  origin,
  router,
  getToken: () => window.zerodeckAuthToken,
  onError: ({ name, error }) => {
    console.error(`[ZeroDeck] failed to load ${name}: ${error}`);
  },
});
window.DeckyPluginLoader = loader;

const qam = new QamHost({
  router,
  loader,
  origin,
  getToken: () => window.zerodeckAuthToken,
  onReady: () => {
    qamReady = true;
    if (window.__zerodeckBootstrap) {
      window.__zerodeckBootstrap.status = 'active';
      window.__zerodeckBootstrap.attempt = window.__zerodeckCef?.attempt;
      window.__zerodeckBootstrap.instance = window.__zerodeckCef?.instance;
      window.__zerodeckBootstrap.context = window.__zerodeckCef?.context;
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
  window.removeEventListener('zerodeck:bootstrap-retry', stopForRetry);
  clearInterval(heartbeat);
  router.stop();
  qam.unmount();
  cancelActivePickers();
  loader.dispose();
  delete window.__zerodeckTeardown;
};

router.addEventListener('loader/plugins_changed', (plugins) => {
  // Events and refreshes share one serialised chain so an older snapshot can never overwrite a
  // newer event.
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

// The loader owns the single inventory read. A refresh requested while one is queued is coalesced.
let inventoryChain: Promise<void> = Promise.resolve();
let refreshQueued = false;

function applyInventory(read: () => Promise<PluginSummary[]>): Promise<void> {
  inventoryChain = inventoryChain
    .then(async () => {
      const plugins = await read();
      await loader.sync(plugins);
    })
    .catch((err: unknown) => {
      console.warn('[ZeroDeck] failed to refresh plugins', err);
    });
  return inventoryChain;
}

function requestInventoryRefresh(): void {
  if (refreshQueued) return;
  refreshQueued = true;
  void applyInventory(() => router.call<[], PluginSummary[]>('loader/get_plugins')).finally(() => {
    refreshQueued = false;
  });
}

loader.onInventoryStale(requestInventoryRefresh);

router.start();
requestInventoryRefresh();
