/**
 * React application shell for the QAM panel.
 *
 * Owns panel visibility, focus restoration, action dispatch, the single `SystemController`, the
 * diagnostics `Inspector` store and the per-plugin `ActionTracker`. Domain state comes from those
 * stores and the plugin loader; this module renders through `QamView` and never grants privileged
 * actions itself.
 */

import {
  createElement,
  Fragment,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';
import { closeDflModalHosts } from '../decky/dfl.ts';
import type { PluginLoader, PluginSnapshot } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import { parseCefStatusReply } from '../protocol/validation.ts';
import { type Store, useStore } from '../state/store.ts';
import type { ConnectionMonitor, WSRouter } from '../wsrouter.ts';
import {
  ActionTracker,
  type ActionTrackerState,
  selectPluginBusy,
  selectPluginError,
} from './actions.ts';
import { createBackStack } from './back-stack.ts';
import { ConfirmDialog } from './confirm-dialog.tsx';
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
import { type CefSnapshot, type InspectorState, Inspector } from './inspector.ts';
import type { QamVisibilityStore } from './native/visibility-store.ts';
import type { QamSurface } from './native.ts';
import { installLocalPlugin, uninstallPlugin } from './plugins/install.ts';
import { SystemApi } from './system/api.ts';
import { SystemController } from './system/controller.ts';
import { projectSystemView } from './system/state.ts';
import type { ReleaseTarget, SystemControllerState } from './system/types.ts';
import { type QamPluginEntry, type QamTab, QamView } from './view.ts';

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

const CEF_FETCH_TIMEOUT_MS = 5000;

type PortalRenderer = (node: ReactNode, container: Element) => ReactNode;

/**
 * Resolves Steam's portal helper without requiring the optional `createPortal` export. Production
 * reads `SP_REACTDOM`; tests without that global keep using React's own renderer.
 */
function resolveCreatePortal(): PortalRenderer | undefined {
  const reactDom = (
    globalThis as {
      SP_REACTDOM?: { createPortal?: (node: unknown, container: Element) => unknown };
    }
  ).SP_REACTDOM;
  if (reactDom) {
    return typeof reactDom.createPortal === 'function'
      ? (node, container) => reactDom.createPortal?.(node, container) as ReactNode
      : undefined;
  }
  return typeof createPortal === 'function' ? (createPortal as PortalRenderer) : undefined;
}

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

function readPluginSnapshot(loader: PluginLoader): PluginSnapshot {
  if (typeof loader.snapshot === 'function') return loader.snapshot();
  return {
    plugins: loader.plugins(),
    summaries: loader.pluginSummaries(),
    errors: loader.loadErrors(),
  };
}

const selectSelf = {
  pluginSnapshot: (state: PluginSnapshot): PluginSnapshot => state,
  controllerState: (state: SystemControllerState): SystemControllerState => state,
  inspectorState: (state: InspectorState): InspectorState => state,
  actionState: (state: ActionTrackerState): ActionTrackerState => state,
};

/** Read-only adapter presenting a pull-based authority as a store for `useStore`. */
function readOnlyStore<T>(read: () => T, subscribe: (notify: () => void) => () => void): Store<T> {
  return {
    get: read,
    set: () => {},
    subscribe: (listener) => subscribe(() => listener(read())),
  };
}

interface PendingConfirm {
  name: string;
  message: string;
}

interface PendingConfirmEntry extends PendingConfirm {
  backHandled: boolean;
  resolve: (approved: boolean) => void;
}

const INSTALL_PLUGIN = 'install';

/**
 * Root QAM component: subscribes to loader, inspector, action tracker and system controller state,
 * drives the system controller on reconnect, and polls diagnostics only while the system tab is
 * open.
 */
export function QamApp(props: QamAppProps): ReturnType<typeof QamView> {
  const variant = props.surface === 'native' ? 'native' : 'overlay';
  const context = props.context;
  const viewWindow = context?.window ?? globalThis.window;
  const viewDocument = context?.document ?? globalThis.document;
  const [open, setOpen] = useState(variant === 'native');
  const [selected, setSelected] = useState<string | undefined>();
  const [tab, setTab] = useState<QamTab>('plugins');
  const [pendingConfirm, setPendingConfirm] = useState<PendingConfirm | null>(null);
  const mounted = useRef(true);
  const [systemController] = useState(
    () =>
      new SystemController({
        api: new SystemApi(props.router),
        initialConnected: props.connection?.isConnected() ?? true,
      }),
  );
  const [inspector] = useState(
    () =>
      new Inspector({
        origin: props.origin,
        getToken: props.getToken,
        router: props.router,
        fetchCefState,
        refreshSystem: () => systemController.refresh(),
        canPoll: () => systemController.getState().connected,
      }),
  );
  const [tracker] = useState(() => new ActionTracker({ isMounted: () => mounted.current }));
  const [backStack] = useState(() => createBackStack());
  const loaderStore = useMemo(
    () =>
      readOnlyStore(
        () => readPluginSnapshot(props.loader),
        (notify) => props.loader.subscribe(notify),
      ),
    [props.loader],
  );
  const controllerStore = useMemo(
    () =>
      readOnlyStore(
        () => systemController.getState(),
        (notify) => systemController.subscribe(() => notify()),
      ),
    [systemController],
  );
  const pluginSnapshot = useStore(loaderStore, selectSelf.pluginSnapshot);
  const systemState = useStore(controllerStore, selectSelf.controllerState);
  const inspectorState = useStore(inspector.store, selectSelf.inspectorState);
  const trackerState = useStore(tracker.store, selectSelf.actionState);
  const opener = useRef<HTMLElement | null>(null);
  const pickerOwner = useRef({}).current;
  const wasOpen = useRef(false);
  const pendingConfirmRef = useRef<PendingConfirmEntry | null>(null);
  const confirmingUninstall = useRef<string | null>(null);
  const hadPendingConfirm = useRef(false);

  useEffect(() => {
    props.onReady?.();
  }, [props.onReady]);

  const onUnmounted = useRef(props.onUnmounted);
  onUnmounted.current = props.onUnmounted;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      const pending = pendingConfirmRef.current;
      pendingConfirmRef.current = null;
      pending?.resolve(false);
      inspector.stop();
      tracker.reset();
      systemController.dispose();
      cancelActivePickers(pickerOwner);
      closeDflModalHosts();
      setQuickAccessVisible(false);
      onUnmounted.current?.();
    };
  }, [inspector, pickerOwner, systemController, tracker]);

  const captureOpener = useCallback(() => {
    const active = viewDocument.activeElement;
    opener.current = active instanceof HTMLElement ? active : null;
  }, [viewDocument]);

  const openPanel = useCallback(() => {
    captureOpener();
    setOpen(true);
  }, [captureOpener]);

  const finishConfirm = useCallback(
    (approved: boolean) => {
      const entry = pendingConfirmRef.current;
      if (!entry) return;
      pendingConfirmRef.current = null;
      if (!entry.backHandled) backStack.pop();
      setPendingConfirm(null);
      entry.resolve(approved);
    },
    [backStack],
  );

  const closePanel = useCallback(() => {
    if (pendingConfirmRef.current) finishConfirm(false);
    inspector.stop();
    // Do not show the previous session's result while the first poll is in flight.
    inspector.store.set((previous) =>
      previous.update === null && previous.installed === null
        ? previous
        : { ...previous, update: null, installed: null },
    );
    setOpen(false);
  }, [finishConfirm, inspector]);

  useEffect(() => {
    const visibility = props.nativeVisibility;
    if (!visibility) return;
    const apply = (visible: boolean) => {
      if (visible) {
        setOpen(true);
        return;
      }
      // Hiding Steam's native tab takes the same path as closing the panel: resolve a pending
      // confirmation as cancelled, pop its back-stack entry, and stop polling.
      closePanel();
    };
    const current = visibility.get();
    if (current !== null) apply(current);
    return visibility.subscribe(apply);
  }, [props.nativeVisibility, closePanel]);

  const togglePanel = useCallback(() => {
    if (open) {
      closePanel();
    } else {
      openPanel();
    }
  }, [open, openPanel, closePanel]);

  const handleBack = useCallback(() => {
    if (!open) return;
    if (!backStack.back()) closePanel();
  }, [open, backStack, closePanel]);

  useEffect(() => {
    const onToggle = () => togglePanel();
    const onBack = () => {
      handleBack();
    };
    const panelHasFocus = () => {
      if (!context) return true;
      const panel = viewDocument.getElementById('zerodeck-qam-panel');
      const active = viewDocument.activeElement;
      return Boolean(panel && active && panel.contains(active));
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (context && handleGamepadKey(event, context, open)) return;
      // A modal confirmation owns Escape/Back even when focus is outside the panel (for example
      // in a portal or before focus is restored), without closing the panel.
      if (event.key === 'Escape' && open && pendingConfirmRef.current !== null) {
        event.preventDefault();
        if (event.repeat === true) return;
        handleBack();
        return;
      }
      // Never consume Steam's Back key while focus is outside our panel (for example inside a
      // plugin modal or a sibling document region).
      if (event.key === 'Escape' && open && panelHasFocus()) {
        if (event.repeat === true) return;
        handleBack();
      }
    };
    viewWindow.addEventListener('zerodeck:qam-toggle', onToggle);
    viewWindow.addEventListener('zerodeck:qam-back', onBack);
    viewWindow.addEventListener('keydown', onKeyDown);
    return () => {
      viewWindow.removeEventListener('zerodeck:qam-toggle', onToggle);
      viewWindow.removeEventListener('zerodeck:qam-back', onBack);
      viewWindow.removeEventListener('keydown', onKeyDown);
    };
  }, [open, togglePanel, handleBack, context, viewWindow, viewDocument]);

  useEffect(() => {
    if (open) {
      wasOpen.current = true;
      const panel = viewDocument.getElementById('zerodeck-qam-panel');
      if (panel) focusFirst(panel);
      return;
    }
    if (!wasOpen.current) return;
    wasOpen.current = false;
    // Restore whatever had focus before opening. When the native layer is hidden, its landing
    // button is not visible either, so leave Steam's focus alone.
    const previous = opener.current;
    opener.current = null;
    if (variant === 'native' && props.nativeVisibility?.get() === false) return;
    if (context) {
      restoreFocus(previous, context);
      return;
    }
    if (previous?.isConnected) {
      previous.focus();
      return;
    }
    viewDocument.querySelector<HTMLElement>('[data-testid="zerodeck-qam-toggle"]')?.focus();
  }, [open, context, viewDocument, variant, props.nativeVisibility]);

  useEffect(() => {
    if (pendingConfirm) {
      hadPendingConfirm.current = true;
      return;
    }
    if (!hadPendingConfirm.current) return;
    hadPendingConfirm.current = false;
    if (!open) return;
    const panel = viewDocument.getElementById('zerodeck-qam-panel');
    if (!panel) return;
    const active = viewDocument.activeElement;
    // Dialog restores a usable opener itself; only supply a fallback when focus was lost to the
    // document body or a detached control.
    if (active && active !== viewDocument.body && active.isConnected) return;
    focusFirst(panel);
  }, [pendingConfirm, open, viewDocument]);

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
    if (!open || tab !== 'system') {
      inspector.stop();
      return;
    }
    inspector.start();
    return () => {
      inspector.stop();
    };
  }, [open, tab, inspector]);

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

  const togglePlugin = (plugin: QamPluginEntry) => {
    void tracker.run({
      key: `toggle:${plugin.name}`,
      pluginName: plugin.name,
      kind: 'toggle',
      task: async () => {
        try {
          await props.router.call(
            plugin.disabled ? 'loader/enable_plugin' : 'loader/disable_plugin',
            plugin.name,
          );
        } catch (err: unknown) {
          console.error(`[ZeroDeck] failed to toggle ${plugin.name}`, err);
          throw err;
        } finally {
          // The outcome may be indeterminate after a disconnect; the loader re-reads once.
          if (mounted.current) props.loader.markInventoryStale();
        }
      },
    });
  };

  const reload = (name: string) => {
    void tracker.run({
      key: `reload:${name}`,
      pluginName: name,
      kind: 'reload',
      task: async () => {
        try {
          await props.router.call('loader/reload_plugin', name);
        } catch (err: unknown) {
          const passive =
            props.loader.pluginSummaries().find((plugin) => plugin.name === name)?.passive ===
              true ||
            (err instanceof Error && err.name.includes('PassivePluginError'));
          if (!passive) {
            // Do not hide an RPC failure behind a local reload: the backend worker may still be
            // the broken part, and re-reading the snapshot shows the real state.
            console.error(`[ZeroDeck] reload failed for ${name}`, err);
            throw err;
          }
          if (!mounted.current) return;
          // Frontend-only plugins have no backend worker to reload; refresh the bundle locally.
          await props.loader.reload(name);
        } finally {
          if (mounted.current) props.loader.markInventoryStale();
        }
      },
    });
  };

  /** Persists a new `pluginOrder` with the plugin swapped one position. */
  const move = (name: string, direction: -1 | 1) => {
    void tracker.run({
      key: `move:${name}`,
      pluginName: name,
      kind: 'move',
      task: async () => {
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
        try {
          await props.router.call('loader/set_plugin_order', reordered);
        } catch (err: unknown) {
          console.error(`[ZeroDeck] failed to move ${name}`, err);
          throw err;
        } finally {
          if (mounted.current) props.loader.markInventoryStale();
        }
      },
    });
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

  const installLocal = () => {
    const openPicker = props.openPicker;
    if (!openPicker) return;
    // The tracker key makes duplicate clicks (including while the picker is open) single-flight.
    void tracker.run({
      key: 'install:local',
      pluginName: INSTALL_PLUGIN,
      kind: 'install',
      task: async () => {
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
          if (!mounted.current) return;
          await installLocalPlugin({ path: picked.realpath, router: props.router });
        } catch (err: unknown) {
          console.error('[ZeroDeck] failed to install a local plugin', err);
          throw err;
        } finally {
          if (mounted.current) props.loader.markInventoryStale();
        }
      },
    });
  };

  const requestConfirm = (name: string, message: string): Promise<boolean> => {
    if (pendingConfirmRef.current) return Promise.resolve(false);
    return new Promise<boolean>((resolve) => {
      const entry: PendingConfirmEntry = { name, message, backHandled: false, resolve };
      pendingConfirmRef.current = entry;
      backStack.push(() => {
        entry.backHandled = true;
        finishConfirm(false);
      });
      setPendingConfirm({ name, message });
    });
  };

  const uninstall = (name: string) => {
    if (
      confirmingUninstall.current !== null ||
      pendingConfirmRef.current !== null ||
      tracker.isBusy(name)
    ) {
      return;
    }
    confirmingUninstall.current = name;
    void (async () => {
      try {
        const message = `Remove plugin ${name}?`;
        let approved = false;
        if (props.confirm) {
          try {
            approved = await props.confirm(message);
          } catch {
            approved = false;
          }
        } else {
          approved = await requestConfirm(name, message);
        }
        if (!approved || !mounted.current) return;
        await tracker.run({
          key: `uninstall:${name}`,
          pluginName: name,
          kind: 'uninstall',
          task: async () => {
            try {
              await uninstallPlugin(name, { router: props.router, confirmed: true });
            } catch (err: unknown) {
              console.error(`[ZeroDeck] failed to uninstall ${name}`, err);
              throw err;
            } finally {
              if (mounted.current) props.loader.markInventoryStale();
            }
          },
        });
      } finally {
        if (confirmingUninstall.current === name) confirmingUninstall.current = null;
      }
    })();
  };

  const systemView = projectSystemView(systemState);
  const selectedBusy = selected ? selectPluginBusy(trackerState, selected) : false;
  const pluginError = selected ? selectPluginError(trackerState, selected) : null;
  const actionError =
    tab === 'system'
      ? systemState.error
      : selected && pluginError
        ? { name: selected, message: pluginError }
        : null;
  const confirmDialogElement =
    open && pendingConfirm
      ? createElement(ConfirmDialog, {
          open: true,
          title: pendingConfirm.message,
          message: `This removes ${pendingConfirm.name} from ZeroDeck.`,
          onConfirm: () => finishConfirm(true),
          onCancel: () => finishConfirm(false),
        })
      : null;
  const confirmPortalTarget = confirmDialogElement
    ? viewDocument.getElementById('zerodeck-qam-panel')
    : null;
  const portal = confirmDialogElement ? resolveCreatePortal() : undefined;
  const confirmDialog =
    confirmDialogElement && portal && confirmPortalTarget
      ? portal(confirmDialogElement, confirmPortalTarget)
      : confirmDialogElement;
  const view = createElement(QamView, {
    open,
    variant,
    plugins,
    selected,
    errors,
    cefState: inspectorState.cefState,
    steamEnvironment: inspectorState.environment,
    steamStrategy: (globalThis as { __zerodeckSteamStrategy?: string }).__zerodeckSteamStrategy,
    surface: props.surface,
    tab,
    busy: selectedBusy && selected ? selected : undefined,
    actionError,
    health: inspectorState.health,
    update: inspectorState.update,
    installed: inspectorState.installed,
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
      setTab(next);
    },
    onSelect: (name) => {
      setSelected(name);
    },
    onBack: () => {
      setSelected(undefined);
    },
    onTogglePlugin: (plugin) => {
      togglePlugin(plugin);
    },
    onReload: (name) => {
      reload(name);
    },
    onInstallLocal: () => {
      installLocal();
    },
    onUninstall: (name) => {
      uninstall(name);
    },
    onMove: (name, direction) => {
      move(name, direction);
    },
  });
  return confirmDialog ? createElement(Fragment, null, view, confirmDialog) : view;
}
