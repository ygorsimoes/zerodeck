/**
 * React application shell for the QAM panel.
 *
 * Owns panel visibility, focus restoration, plugin action RPCs, periodic diagnostics/update polling
 * and the single `SystemController`. State comes from the plugin loader and validated protocol
 * replies; this module renders through `QamView` and never grants privileged actions itself.
 */

import { createElement, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { PluginLoader, PluginSnapshot } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import {
  parseCefStatusReply,
  parsePluginHealthEntries,
  parseUpdateStatusReply,
} from '../protocol/validation.ts';
import type { ConnectionMonitor, WSRouter } from '../wsrouter.ts';
import type { QamContext } from './context.ts';
import {
  bindPickerRequestOwner,
  cancelActivePickers,
  FILE_SELECTION,
  type FilePickerRequest,
  type FilePickerResult,
  runWithPickerOwner,
} from './file-picker.ts';
import { focusFirst, handleGamepadKey, restoreFocus } from './focus.ts';
import type { QamVisibilityStore } from './native/visibility-store.ts';
import type { QamSurface } from './native.ts';
import { installLocalPlugin, uninstallPlugin } from './plugins/install.ts';
import { SystemApi } from './system/api.ts';
import { SystemController } from './system/controller.ts';
import { projectSystemView } from './system/state.ts';
import type { ReleaseTarget } from './system/types.ts';
import {
  type QamHealthEntry,
  type QamInstalledInfo,
  type QamPluginEntry,
  type QamSteamEnvironment,
  type QamTab,
  type QamUpdateStatus,
  QamView,
} from './view.ts';

export { extractAuthorizationCommand } from './system/state.ts';

/** Inputs and injectable seams for mounting one QAM application tree. */
export interface QamAppProps {
  router: WSRouter;
  loader: PluginLoader;
  origin: string;
  getToken: () => string | undefined;
  /** Runs after React commits the panel host. */
  onReady?: () => void;
  /** Runs when the panel content unmounts without the host tearing down. */
  onUnmounted?: () => void;
  /** Surface the host mounted into: Steam's Quick Access Menu or the page overlay. */
  surface?: QamSurface;
  /** Opens a local ZIP through the QAM picker. */
  openPicker?: (request: FilePickerRequest) => Promise<FilePickerResult>;
  /** Confirms a destructive plugin action; tests inject it. */
  confirm?: (message: string) => boolean | Promise<boolean>;
  /** Directory the local package picker starts in. */
  home?: string;
  /** Visible Steam document that owns listeners, focus and plugin UI. */
  context?: QamContext;
  /** Reports whether the panel content is open; the host turns this into structured readiness. */
  onVisibilityChange?: (open: boolean) => void;
  /** Steam-owned native tab visibility. Absent for the overlay. */
  nativeVisibility?: QamVisibilityStore;
  /** Real daemon connection monitor (router open/close state). Absent defaults to connected. */
  connection?: ConnectionMonitor;
}

interface CefSnapshot {
  ok: boolean;
  state: string;
  environment: QamSteamEnvironment | null;
}

const CEF_FETCH_TIMEOUT_MS = 5000;

/**
 * Fetches `/cef/status` with an abortable deadline. Failures resolve to an unavailable snapshot
 * instead of throwing so one diagnostic poll cannot break the panel.
 */
export async function fetchCefState(
  origin: string,
  token: string | undefined,
  signal?: AbortSignal,
  timeoutMs = CEF_FETCH_TIMEOUT_MS,
): Promise<CefSnapshot> {
  const controller = new AbortController();
  const abort = () => controller.abort();
  if (signal) {
    if (signal.aborted) controller.abort();
    else signal.addEventListener('abort', abort, { once: true });
  }
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);
  (timer as unknown as { unref?: () => void }).unref?.();
  try {
    const headers: Record<string, string> = token ? { 'X-Decky-Auth': token } : {};
    const response = await fetch(`${origin}/cef/status`, {
      headers,
      signal: controller.signal,
    });
    if (!response.ok) {
      return { ok: false, state: `unavailable (HTTP ${response.status})`, environment: null };
    }
    const status = parseCefStatusReply(await response.json());
    return {
      ok: true,
      state: status.state,
      environment: status.environment ?? null,
    };
  } catch (err: unknown) {
    const reason = timedOut ? 'timeout' : err instanceof Error ? err.message : String(err);
    return { ok: false, state: `unavailable (${reason})`, environment: null };
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener('abort', abort);
  }
}

function describeActionError(err: unknown): string {
  return err instanceof Error ? `${err.name}: ${err.message}` : String(err);
}

function readPluginSnapshot(loader: PluginLoader): PluginSnapshot {
  if (typeof loader.snapshot === 'function') return loader.snapshot();
  return {
    plugins: loader.plugins(),
    summaries: loader.pluginSummaries(),
    errors: loader.loadErrors(),
  };
}

/**
 * Root QAM component: subscribes to loader, visibility and connection state, drives the system
 * controller on reconnect, and polls diagnostics only while the system tab is open.
 */
export function QamApp(props: QamAppProps): ReturnType<typeof QamView> {
  const variant = props.surface === 'native' ? 'native' : 'overlay';
  const context = props.context;
  const viewWindow = context?.window ?? globalThis.window;
  const viewDocument = context?.document ?? globalThis.document;
  const [open, setOpen] = useState(variant === 'native');
  const [selected, setSelected] = useState<string | undefined>();
  const [tab, setTab] = useState<QamTab>('plugins');
  const [cefState, setCefState] = useState('unknown');
  const [steamEnvironment, setSteamEnvironment] = useState<QamSteamEnvironment | null>(null);
  const [health, setHealth] = useState<Record<string, QamHealthEntry>>({});
  const [update, setUpdate] = useState<QamUpdateStatus | null>(null);
  const [installed, setInstalled] = useState<QamInstalledInfo | null>(null);
  const [busy, setBusy] = useState<string | undefined>();
  const [actionError, setActionError] = useState<{ name: string; message: string } | null>(null);
  const [pluginSnapshot, setPluginSnapshot] = useState<PluginSnapshot>(() =>
    readPluginSnapshot(props.loader),
  );
  const systemController = useMemo(
    () =>
      new SystemController({
        api: new SystemApi(props.router),
        initialConnected: props.connection?.isConnected() ?? true,
      }),
    [props.router, props.connection],
  );
  const [systemState, setSystemState] = useState(() => systemController.getState());
  const opener = useRef<HTMLElement | null>(null);
  const pickerOwner = useRef({}).current;
  const wasOpen = useRef(false);

  useEffect(() => {
    const unsubscribe = systemController.subscribe(setSystemState);
    setSystemState(systemController.getState());
    return () => {
      unsubscribe();
      systemController.dispose();
    };
  }, [systemController]);

  useEffect(() => {
    setPluginSnapshot(readPluginSnapshot(props.loader));
    return props.loader.subscribe(() => {
      setPluginSnapshot(readPluginSnapshot(props.loader));
    });
  }, [props.loader]);

  useEffect(() => {
    props.onReady?.();
  }, [props.onReady]);

  const onUnmounted = useRef(props.onUnmounted);
  onUnmounted.current = props.onUnmounted;
  useEffect(
    () => () => {
      cancelActivePickers(pickerOwner);
      setQuickAccessVisible(false);
      onUnmounted.current?.();
    },
    [pickerOwner],
  );

  useEffect(() => {
    const visibility = props.nativeVisibility;
    if (!visibility) return;
    const apply = (visible: boolean) => setOpen(visible);
    const current = visibility.get();
    if (current !== null) apply(current);
    return visibility.subscribe(apply);
  }, [props.nativeVisibility]);

  const captureOpener = useCallback(() => {
    const active = viewDocument.activeElement;
    opener.current = active instanceof HTMLElement ? active : null;
  }, [viewDocument]);

  const openPanel = useCallback(() => {
    captureOpener();
    setOpen(true);
  }, [captureOpener]);

  const closePanel = useCallback(() => {
    setOpen(false);
    // Do not show the previous session's result while the first poll is in flight.
    setUpdate(null);
    setInstalled(null);
  }, []);

  const togglePanel = useCallback(() => {
    if (open) {
      closePanel();
    } else {
      openPanel();
    }
  }, [open, openPanel, closePanel]);

  useEffect(() => {
    const onToggle = () => togglePanel();
    const onBack = () => {
      if (open) closePanel();
    };
    const panelHasFocus = () => {
      if (!context) return true;
      const panel = viewDocument.getElementById('zerodeck-qam-panel');
      const active = viewDocument.activeElement;
      return Boolean(panel && active && panel.contains(active));
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (context && handleGamepadKey(event, context, open)) return;
      // Never consume Steam's Back key while focus is outside our panel (for example inside a
      // plugin modal or a sibling document region).
      if (event.key === 'Escape' && open && panelHasFocus()) closePanel();
    };
    viewWindow.addEventListener('zerodeck:qam-toggle', onToggle);
    viewWindow.addEventListener('zerodeck:qam-back', onBack);
    viewWindow.addEventListener('keydown', onKeyDown);
    return () => {
      viewWindow.removeEventListener('zerodeck:qam-toggle', onToggle);
      viewWindow.removeEventListener('zerodeck:qam-back', onBack);
      viewWindow.removeEventListener('keydown', onKeyDown);
    };
  }, [open, togglePanel, closePanel, context, viewWindow, viewDocument]);

  useEffect(() => {
    if (open) {
      wasOpen.current = true;
      const panel = viewDocument.getElementById('zerodeck-qam-panel');
      if (panel) focusFirst(panel);
      return;
    }
    if (!wasOpen.current) return;
    wasOpen.current = false;
    // Restore whatever had focus before opening. When that was the panel's own toggle, React has
    // already unmounted it, so fall back to the freshly mounted toggle.
    const previous = opener.current;
    opener.current = null;
    if (context) {
      restoreFocus(previous, context);
      return;
    }
    if (previous?.isConnected) {
      previous.focus();
      return;
    }
    viewDocument.querySelector<HTMLElement>('[data-testid="zerodeck-qam-toggle"]')?.focus();
  }, [open, context, viewDocument]);

  useEffect(() => {
    // The loader in `index.ts` owns the inventory read; the panel renders whatever it publishes.
    setQuickAccessVisible(open);
    props.onVisibilityChange?.(open);
  }, [open, props.onVisibilityChange]);

  useEffect(() => {
    const connection = props.connection;
    if (!connection) return;
    const apply = (connected: boolean) => {
      if (connected) {
        void systemController.setConnected(true);
      } else {
        systemController.disconnect('connection lost');
      }
    };
    // Align with the monitor's current state on mount or when the monitor instance changes.
    apply(connection.isConnected());
    return connection.subscribeConnection(apply);
  }, [props.connection, systemController]);

  useEffect(() => {
    if (!open || tab !== 'system') return;
    let cancelled = false;
    let inFlight = false;
    let activeAbort: AbortController | null = null;
    const poll = async () => {
      // A slow call (the RPC deadline is 60 s) must not stack a new poll every five seconds.
      if (inFlight || cancelled || !systemController.getState().connected) return;
      inFlight = true;
      const abort = new AbortController();
      activeAbort = abort;
      try {
        const cefPromise = fetchCefState(props.origin, props.getToken(), abort.signal);
        const healthPromise = props.router
          .call<[], unknown>('zerodeck/health')
          .then(parsePluginHealthEntries)
          .then(
            (value) => ({ ok: true as const, value }),
            () => ({ ok: false as const }),
          );
        const updatePromise = props.router
          .call<[], unknown>('zerodeck/update_status')
          .then(parseUpdateStatusReply)
          .then(
            (value) => ({ ok: true as const, value }),
            () => ({ ok: false as const }),
          );
        const systemPromise = systemController.refresh();
        const [cef, healthResult, updateResult] = await Promise.all([
          cefPromise,
          healthPromise,
          updatePromise,
          systemPromise,
        ]);
        if (cancelled) return;
        setCefState(cef.state);
        if (cef.ok && cef.environment) setSteamEnvironment(cef.environment);
        if (healthResult.ok) {
          setHealth(Object.fromEntries(healthResult.value.map((entry) => [entry.name, entry])));
        }
        if (updateResult.ok) {
          setUpdate(updateResult.value.update ?? null);
          setInstalled(updateResult.value.installed ?? null);
        }
      } finally {
        if (activeAbort === abort) activeAbort = null;
        inFlight = false;
      }
    };
    void poll();
    const timer = setInterval(() => {
      void poll();
    }, 5000);
    return () => {
      cancelled = true;
      clearInterval(timer);
      activeAbort?.abort();
    };
  }, [open, tab, props.origin, props.getToken, props.router, systemController]);

  const summaries = pluginSnapshot.summaries;
  // A plugin can disappear after an uninstall or a reconnect: fall back to the list instead of
  // rendering a stale detail.
  useEffect(() => {
    if (selected && !summaries.some((summary) => summary.name === selected)) {
      setSelected(undefined);
    }
  }, [selected, summaries]);
  const loaded = pluginSnapshot.plugins;
  const errors = pluginSnapshot.errors;
  const plugins: QamPluginEntry[] = useMemo(() => {
    const loadedByName = new Map(loaded.map((plugin) => [plugin.name, plugin]));
    const errorByName = new Map(errors.map((error) => [error.name, error]));
    return summaries.map((summary) => {
      const definition = loadedByName.get(summary.name)?.definition;
      return {
        name: summary.name,
        version: summary.version ?? definition?.version ?? null,
        state: summary.state,
        disabled: summary.disabled,
        passive: summary.passive,
        content: definition?.content as QamPluginEntry['content'],
        error: errorByName.get(summary.name)?.error,
        failureReason: summary.failure_reason ?? null,
      };
    });
  }, [summaries, loaded, errors]);

  const togglePlugin = async (plugin: QamPluginEntry) => {
    setBusy(plugin.name);
    setActionError(null);
    systemController.clearError();
    try {
      await props.router.call(
        plugin.disabled ? 'loader/enable_plugin' : 'loader/disable_plugin',
        plugin.name,
      );
    } catch (err: unknown) {
      console.error(`[ZeroDeck] failed to toggle ${plugin.name}`, err);
      setActionError({ name: plugin.name, message: describeActionError(err) });
    } finally {
      setBusy(undefined);
      // The outcome may be indeterminate after a disconnect; the loader re-reads once.
      props.loader.markInventoryStale();
    }
  };

  const reload = async (name: string) => {
    setBusy(name);
    setActionError(null);
    systemController.clearError();
    try {
      await props.router.call('loader/reload_plugin', name);
    } catch (err: unknown) {
      const passive =
        props.loader.pluginSummaries().find((plugin) => plugin.name === name)?.passive === true ||
        (err instanceof Error && err.name.includes('PassivePluginError'));
      if (!passive) {
        // Do not hide an RPC failure behind a local reload: the backend worker may still be the
        // broken part, and re-reading the snapshot shows the real state.
        console.error(`[ZeroDeck] reload failed for ${name}`, err);
        setActionError({ name, message: describeActionError(err) });
        props.loader.markInventoryStale();
        return;
      }
      // Frontend-only plugins have no backend worker to reload; refresh the bundle locally.
      await props.loader.reload(name);
    } finally {
      setBusy(undefined);
    }
  };

  /** Persists a new `pluginOrder` with the plugin swapped one position. */
  const move = async (name: string, direction: -1 | 1) => {
    const names = props.loader.pluginSummaries().map((plugin) => plugin.name);
    const index = names.indexOf(name);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= names.length) return;
    const reordered = [...names];
    const moved = reordered[index];
    const replaced = reordered[target];
    if (moved === undefined || replaced === undefined) return;
    reordered[index] = replaced;
    reordered[target] = moved;
    setBusy(name);
    setActionError(null);
    systemController.clearError();
    try {
      await props.router.call('loader/set_plugin_order', reordered);
    } catch (err: unknown) {
      console.error(`[ZeroDeck] failed to move ${name}`, err);
      setActionError({ name, message: describeActionError(err) });
    } finally {
      setBusy(undefined);
      props.loader.markInventoryStale();
    }
  };

  const systemCheck = async () => {
    await systemController.check();
  };

  const systemPlanUpgrade = async () => {
    await systemController.plan({ kind: 'upgrade' });
  };

  const systemSwitch = async (target: ReleaseTarget) => {
    await systemController.plan({ kind: 'switch', target });
  };

  const systemRollback = async () => {
    await systemController.plan({ kind: 'rollback' });
  };

  const systemApply = async () => {
    await systemController.apply();
  };

  const systemCancel = async () => {
    await systemController.cancel();
  };

  const systemUninstall = async () => {
    await systemController.plan({ kind: 'uninstall' });
  };

  const installLocal = async () => {
    const openPicker = props.openPicker;
    if (!openPicker) return;
    setBusy('__install__');
    setActionError(null);
    systemController.clearError();
    try {
      const request: FilePickerRequest = {
        select: FILE_SELECTION,
        startPath: props.home ?? '/home/deck',
        includeFiles: true,
        includeFolders: false,
        extensions: ['.zip'],
      };
      bindPickerRequestOwner(request, pickerOwner);
      const picked = await runWithPickerOwner(pickerOwner, () => openPicker(request));
      await installLocalPlugin({ path: picked.realpath, router: props.router });
    } catch (err: unknown) {
      console.error('[ZeroDeck] failed to install a local plugin', err);
      setActionError({ name: 'install', message: describeActionError(err) });
    } finally {
      setBusy(undefined);
      props.loader.markInventoryStale();
    }
  };

  const uninstall = async (name: string) => {
    const message = `Remove plugin ${name}?`;
    const confirm = props.confirm ?? ((text: string) => globalThis.confirm(text));
    let approved = false;
    try {
      approved = await confirm(message);
    } catch {
      approved = false;
    }
    if (!approved) return;
    setBusy(name);
    setActionError(null);
    systemController.clearError();
    try {
      await uninstallPlugin(name, { router: props.router, confirmed: true });
    } catch (err: unknown) {
      console.error(`[ZeroDeck] failed to uninstall ${name}`, err);
      setActionError({ name, message: describeActionError(err) });
    } finally {
      setBusy(undefined);
      props.loader.markInventoryStale();
    }
  };

  const systemView = projectSystemView(systemState);
  const effectiveError = systemState.error ?? actionError;

  return createElement(QamView, {
    open,
    variant,
    plugins,
    selected,
    errors,
    cefState,
    steamEnvironment,
    steamStrategy: (globalThis as { __zerodeckSteamStrategy?: string }).__zerodeckSteamStrategy,
    surface: props.surface,
    tab,
    busy,
    actionError: effectiveError,
    health,
    update,
    installed,
    systemStatus: systemView.status,
    systemOperation: systemView.operation,
    systemPlan: systemView.plan,
    systemPlanId: systemView.planId,
    systemAuthorization: systemView.authorizationCommand,
    systemBusy: systemView.busy,
    onSystemCheck: () => {
      void systemCheck();
    },
    onSystemPlanUpgrade: () => {
      void systemPlanUpgrade();
    },
    onSystemApply: () => {
      void systemApply();
    },
    onSystemSwitch: (target) => {
      void systemSwitch(target);
    },
    onSystemRollback: () => {
      void systemRollback();
    },
    onSystemCancel: () => {
      void systemCancel();
    },
    onSystemUninstall: () => {
      void systemUninstall();
    },
    onToggleOpen: togglePanel,
    onOpenTab: (next) => {
      setActionError(null);
      systemController.clearError();
      setTab(next);
    },
    onSelect: (name) => {
      setActionError(null);
      systemController.clearError();
      setSelected(name);
    },
    onBack: () => {
      setActionError(null);
      systemController.clearError();
      setSelected(undefined);
    },
    onTogglePlugin: (plugin) => {
      void togglePlugin(plugin);
    },
    onReload: (name) => {
      void reload(name);
    },
    onInstallLocal: () => {
      void installLocal();
    },
    onUninstall: (name) => {
      void uninstall(name);
    },
    onMove: (name, direction) => {
      void move(name, direction);
    },
  });
}
