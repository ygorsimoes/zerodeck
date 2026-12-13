import { createElement, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { PluginLoader } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import type { WSRouter } from '../wsrouter.ts';
import type { QamContext } from './context.ts';
import { FILE_SELECTION, type FilePickerRequest, type FilePickerResult } from './file-picker.ts';
import { focusFirst, handleGamepadKey, restoreFocus } from './focus.ts';
import type { QamVisibilityStore } from './native/visibility-store.ts';
import type { QamSurface } from './native.ts';
import { installLocalPlugin, uninstallPlugin } from './plugins/install.ts';
import { SystemApi } from './system/api.ts';
import type {
  AdminAction,
  AdminOperation,
  AdminPlan,
  ReleaseTarget,
  SystemStatus,
} from './system/types.ts';
import {
  type QamHealthEntry,
  type QamInstalledInfo,
  type QamPluginEntry,
  type QamSteamEnvironment,
  type QamTab,
  type QamUpdateStatus,
  QamView,
} from './view.ts';

export interface QamAppProps {
  router: WSRouter;
  loader: PluginLoader;
  origin: string;
  getToken: () => string | undefined;
  /** Runs after React commits the panel host. */
  onReady?: () => void;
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
}

interface CefSnapshot {
  state: string;
  environment: QamSteamEnvironment | null;
}

async function fetchCefState(origin: string, token: string | undefined): Promise<CefSnapshot> {
  try {
    const headers: Record<string, string> = token ? { 'X-Decky-Auth': token } : {};
    const response = await fetch(`${origin}/cef/status`, { headers });
    if (!response.ok) {
      return { state: `unavailable (HTTP ${response.status})`, environment: null };
    }
    const status = (await response.json()) as {
      state?: string;
      environment?: QamSteamEnvironment | null;
    };
    return { state: status.state ?? 'unknown', environment: status.environment ?? null };
  } catch (err: unknown) {
    return {
      state: `unavailable (${err instanceof Error ? err.message : String(err)})`,
      environment: null,
    };
  }
}

function describeActionError(err: unknown): string {
  return err instanceof Error ? `${err.name}: ${err.message}` : String(err);
}

function authorizationRequired(err: unknown): boolean {
  return err instanceof Error && err.name.includes('AdminAuthorizationRequired');
}

interface UpdateStatusReply {
  installed: QamInstalledInfo;
  update: QamUpdateStatus;
}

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
  const [systemStatus, setSystemStatus] = useState<SystemStatus | null>(null);
  const [systemOperation, setSystemOperation] = useState<AdminOperation | null>(null);
  const [systemPlan, setSystemPlan] = useState<AdminPlan | null>(null);
  const [systemPlanId, setSystemPlanId] = useState<string | undefined>();
  const [systemAuthorization, setSystemAuthorization] = useState<string | null>(null);
  const [systemBusy, setSystemBusy] = useState(false);
  const [actionError, setActionError] = useState<{ name: string; message: string } | null>(null);
  const [, setRevision] = useState(0);
  const systemApi = useMemo(() => new SystemApi(props.router), [props.router]);
  const opener = useRef<HTMLElement | null>(null);
  const wasOpen = useRef(false);

  useEffect(
    () => props.loader.subscribe(() => setRevision((revision) => revision + 1)),
    [props.loader],
  );

  useEffect(() => {
    props.onReady?.();
  }, [props.onReady]);

  useEffect(() => {
    const visibility = props.nativeVisibility;
    if (!visibility) return;
    const apply = (visible: boolean) => setOpen(visible);
    apply(visibility.get());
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
    const onKeyDown = (event: KeyboardEvent) => {
      if (context && handleGamepadKey(event, context, open)) return;
      if (event.key === 'Escape' && open) closePanel();
    };
    viewWindow.addEventListener('zerodeck:qam-toggle', onToggle);
    viewWindow.addEventListener('zerodeck:qam-back', onBack);
    viewWindow.addEventListener('keydown', onKeyDown);
    return () => {
      viewWindow.removeEventListener('zerodeck:qam-toggle', onToggle);
      viewWindow.removeEventListener('zerodeck:qam-back', onBack);
      viewWindow.removeEventListener('keydown', onKeyDown);
    };
  }, [open, togglePanel, closePanel, context, viewWindow]);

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
    if (!open) return;
    let cancelled = false;
    let inFlight = false;
    const poll = async () => {
      // A slow call (the RPC deadline is 60 s) must not stack a new poll every five seconds.
      if (inFlight) return;
      inFlight = true;
      try {
        const [cef, entries, status, system] = await Promise.all([
          fetchCefState(props.origin, props.getToken()),
          props.router.call<[], QamHealthEntry[]>('zerodeck/health').catch(() => []),
          props.router.call<[], UpdateStatusReply>('zerodeck/update_status').catch(() => null),
          systemApi.status().catch(() => null),
        ]);
        if (cancelled) return;
        setCefState(cef.state);
        setSteamEnvironment(cef.environment);
        setHealth(Object.fromEntries(entries.map((entry) => [entry.name, entry])));
        setUpdate(status?.update ?? null);
        setInstalled(status?.installed ?? null);
        setSystemStatus(
          system
            ? {
                ...system,
                installed:
                  system.installed ??
                  (status?.installed
                    ? {
                        version: status.installed.version,
                        build_id: status.installed.build_id,
                        channel: status.update.channel,
                      }
                    : null),
                selected_channel: system.selected_channel ?? status?.update.channel ?? null,
                available: system.available ?? status?.update.available ?? null,
              }
            : null,
        );
        setSystemOperation(system?.operation ?? null);
        if (system?.pending_plan) {
          setSystemPlan(system.pending_plan);
          setSystemPlanId(system.pending_plan.id);
        } else if (system?.operation) {
          setSystemPlan(null);
          setSystemPlanId(undefined);
          setSystemAuthorization(null);
        }
      } finally {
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
    };
  }, [open, props.origin, props.getToken, props.router.call, systemApi.status]);

  const summaries = props.loader.pluginSummaries();
  // A plugin can disappear after an uninstall or a reconnect: fall back to the list instead of
  // rendering a stale detail.
  useEffect(() => {
    if (selected && !summaries.some((summary) => summary.name === selected)) {
      setSelected(undefined);
    }
  }, [selected, summaries]);
  const loaded = props.loader.plugins();
  const errors = props.loader.loadErrors();
  const plugins: QamPluginEntry[] = summaries.map((summary) => {
    const definition = loaded.find((plugin) => plugin.name === summary.name)?.definition;
    return {
      name: summary.name,
      version: summary.version ?? definition?.version ?? null,
      state: summary.state,
      disabled: summary.disabled,
      passive: summary.passive,
      content: definition?.content as QamPluginEntry['content'],
      error: errors.find((error) => error.name === summary.name)?.error,
      failureReason: summary.failure_reason ?? null,
    };
  });

  const togglePlugin = async (plugin: QamPluginEntry) => {
    setBusy(plugin.name);
    setActionError(null);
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
    [reordered[index], reordered[target]] = [reordered[target], reordered[index]];
    setBusy(name);
    setActionError(null);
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

  const refreshSystem = async () => {
    try {
      const status = await systemApi.status();
      setSystemStatus(status);
      setSystemOperation(status.operation ?? null);
    } catch (err: unknown) {
      console.warn('[ZeroDeck] system status refresh failed', err);
    }
  };

  const systemCheck = async () => {
    setSystemBusy(true);
    setActionError(null);
    try {
      await systemApi.check();
      await refreshSystem();
    } catch (err: unknown) {
      setActionError({ name: 'system', message: describeActionError(err) });
    } finally {
      setSystemBusy(false);
    }
  };

  const authorizePlan = async (planId: string): Promise<boolean> => {
    try {
      await systemApi.authorize(planId);
      setSystemAuthorization(null);
      return true;
    } catch (err: unknown) {
      if (!authorizationRequired(err)) throw err;
      // The page can never approve its own privileged action. Show the exact external command
      // and leave the plan ready for a retry after the operator runs it.
      const message = describeActionError(err);
      setSystemAuthorization(message);
      setActionError({ name: 'system', message });
      return false;
    }
  };

  const prepareSystemPlan = async (action: AdminAction) => {
    setSystemBusy(true);
    setActionError(null);
    setSystemAuthorization(null);
    try {
      const plan = await systemApi.plan(action);
      setSystemPlan(plan);
      setSystemPlanId(plan.id);
      setSystemOperation(null);
      if (!(await authorizePlan(plan.id))) return;
      const operation = await systemApi.apply(plan.id);
      setSystemOperation(operation);
      setSystemPlan(null);
      setSystemPlanId(undefined);
      setSystemAuthorization(null);
    } catch (err: unknown) {
      setActionError({ name: 'system', message: describeActionError(err) });
    } finally {
      setSystemBusy(false);
    }
  };

  const systemPlanUpgrade = async () => {
    await prepareSystemPlan({ kind: 'upgrade' });
  };

  const systemSwitch = async (target: ReleaseTarget) => {
    await prepareSystemPlan({ kind: 'switch', target });
  };

  const systemRollback = async () => {
    await prepareSystemPlan({ kind: 'rollback' });
  };

  const systemApply = async () => {
    if (!systemPlanId) return;
    setSystemBusy(true);
    setActionError(null);
    try {
      if (!(await authorizePlan(systemPlanId))) return;
      const operation = await systemApi.apply(systemPlanId);
      setSystemOperation(operation);
      setSystemPlan(null);
      setSystemPlanId(undefined);
      setSystemAuthorization(null);
    } catch (err: unknown) {
      setActionError({ name: 'system', message: describeActionError(err) });
    } finally {
      setSystemBusy(false);
    }
  };

  const systemCancel = async () => {
    if (!systemPlanId) return;
    setSystemBusy(true);
    setActionError(null);
    try {
      const result = await systemApi.cancel(systemPlanId);
      if (result.cancelled) {
        setSystemPlan(null);
        setSystemPlanId(undefined);
        setSystemAuthorization(null);
        setSystemOperation(null);
      }
    } catch (err: unknown) {
      setActionError({ name: 'system', message: describeActionError(err) });
    } finally {
      setSystemBusy(false);
    }
  };

  const systemUninstall = async () => {
    await prepareSystemPlan({ kind: 'uninstall' });
  };

  const installLocal = async () => {
    if (!props.openPicker) return;
    setBusy('__install__');
    setActionError(null);
    try {
      const picked = await props.openPicker({
        select: FILE_SELECTION,
        startPath: props.home ?? '/home/deck',
        includeFiles: true,
        includeFolders: false,
        extensions: ['.zip'],
      });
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
    const message = `Remover o plugin ${name}?`;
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
    actionError,
    health,
    update,
    installed,
    systemStatus,
    systemOperation,
    systemPlan,
    systemPlanId,
    systemAuthorization,
    systemBusy,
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
    onOpenTab: setTab,
    onSelect: (name) => {
      setActionError(null);
      setSelected(name);
    },
    onBack: () => {
      setActionError(null);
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
