import { useEffect, useRef, useState } from 'react';
import type { PluginLoader } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import type { WSRouter } from '../wsrouter.ts';
import {
  type QamHealthEntry,
  type QamInstalledInfo,
  type QamPluginEntry,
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
}

async function fetchCefState(origin: string, token: string | undefined): Promise<string> {
  try {
    const headers: Record<string, string> = token ? { 'X-Decky-Auth': token } : {};
    const response = await fetch(`${origin}/cef/status`, { headers });
    if (!response.ok) return `unavailable (HTTP ${response.status})`;
    const status = (await response.json()) as { state?: string };
    return status.state ?? 'unknown';
  } catch (err: unknown) {
    return `unavailable (${err instanceof Error ? err.message : String(err)})`;
  }
}

function describeActionError(err: unknown): string {
  return err instanceof Error ? `${err.name}: ${err.message}` : String(err);
}

interface UpdateStatusReply {
  installed: QamInstalledInfo;
  update: QamUpdateStatus;
}

export function QamApp(props: QamAppProps): ReturnType<typeof QamView> {
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState<string | undefined>();
  const [tab, setTab] = useState<QamTab>('plugins');
  const [cefState, setCefState] = useState('unknown');
  const [health, setHealth] = useState<Record<string, QamHealthEntry>>({});
  const [update, setUpdate] = useState<QamUpdateStatus | null>(null);
  const [installed, setInstalled] = useState<QamInstalledInfo | null>(null);
  const [busy, setBusy] = useState<string | undefined>();
  const [actionError, setActionError] = useState<{ name: string; message: string } | null>(null);
  const [, setRevision] = useState(0);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(
    () => props.loader.subscribe(() => setRevision((revision) => revision + 1)),
    [props.loader],
  );

  useEffect(() => {
    props.onReady?.();
  }, [props.onReady]);

  useEffect(() => {
    const onToggle = () => setOpen((current) => !current);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false);
      }
    };
    window.addEventListener('zerodeck:qam-toggle', onToggle);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('zerodeck:qam-toggle', onToggle);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, []);

  useEffect(() => {
    if (open) {
      const active = document.activeElement;
      opener.current = active instanceof HTMLElement ? active : null;
      return;
    }
    // Closing returns focus to whatever had it before the panel opened.
    opener.current?.focus?.();
    opener.current = null;
  }, [open]);

  useEffect(() => {
    const target = open
      ? document.getElementById('zerodeck-qam-panel')
      : document.querySelector('[data-testid="zerodeck-qam-toggle"]');
    (target as HTMLElement | null)?.focus?.();
  }, [open]);

  useEffect(() => {
    // The loader in `index.ts` owns the inventory read; the panel renders whatever it publishes.
    setQuickAccessVisible(open);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    const poll = async () => {
      const [state, entries, status] = await Promise.all([
        fetchCefState(props.origin, props.getToken()),
        props.router.call<[], QamHealthEntry[]>('zerodeck/health').catch(() => []),
        props.router.call<[], UpdateStatusReply>('zerodeck/update_status').catch(() => null),
      ]);
      if (cancelled) return;
      setCefState(state);
      setHealth(Object.fromEntries(entries.map((entry) => [entry.name, entry])));
      setUpdate(status?.update ?? null);
      setInstalled(status?.installed ?? null);
    };
    void poll();
    const timer = setInterval(() => {
      void poll();
    }, 5000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [open, props.origin, props.getToken, props.router.call]);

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

  return QamView({
    open,
    plugins,
    selected,
    errors,
    cefState,
    tab,
    busy,
    actionError,
    health,
    update,
    installed,
    onToggleOpen: () => setOpen((current) => !current),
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
    onMove: (name, direction) => {
      void move(name, direction);
    },
  });
}
