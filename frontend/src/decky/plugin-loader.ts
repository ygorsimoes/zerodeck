import {
  cancelActivePickers,
  type FilePickerRequest,
  type FilePickerResult,
} from '../qam/file-picker.ts';
import {
  createLegacyPluginApi,
  disposeDeckyApi,
  type LegacyPluginApi,
  type LoaderApiOptions,
  type RouterLike,
} from './api.ts';

/** Plugin metadata returned by `loader/get_plugins`. */
export interface PluginSummary {
  name: string;
  version?: string | null;
  load_type: number;
  /** Persisted user preference from `loader.json`. */
  disabled: boolean;
  /** Effective permission from the daemon; false in safe mode even when `disabled` is false. */
  loadable: boolean;
  passive: boolean;
  state: string;
  failure_reason?: string | null;
  /** Artifact identity recorded at install time; distinguishes reinstalls of one version. */
  revision?: string | null;
}

/** Public plugin object returned by `definePlugin(() => ({ ... }))`. */
export interface PluginDefinition {
  name?: string;
  version?: string;
  content?: unknown;
  icon?: unknown;
  titleView?: unknown;
  alwaysRender?: boolean;
  onDismount?: () => void;
  [key: string]: unknown;
}

export interface LoadedPlugin {
  name: string;
  version?: string | null;
  load_type: number;
  revision?: string | null;
  definition: PluginDefinition;
}

export interface PluginLoadError {
  name: string;
  error: string;
}

/** Cached derived view of the loader maps; identity changes only when relevant content changes. */
export interface PluginSnapshot {
  plugins: LoadedPlugin[];
  summaries: PluginSummary[];
  errors: PluginLoadError[];
}

function sameSummary(left: PluginSummary, right: PluginSummary): boolean {
  return (
    left.name === right.name &&
    (left.version ?? null) === (right.version ?? null) &&
    left.load_type === right.load_type &&
    left.disabled === right.disabled &&
    left.loadable === right.loadable &&
    left.passive === right.passive &&
    left.state === right.state &&
    (left.failure_reason ?? null) === (right.failure_reason ?? null) &&
    (left.revision ?? null) === (right.revision ?? null)
  );
}

function sameErrors(left: readonly PluginLoadError[], right: readonly PluginLoadError[]): boolean {
  if (left.length !== right.length) return false;
  for (let index = 0; index < left.length; index += 1) {
    const a = left[index];
    const b = right[index];
    if (!a || !b || a.name !== b.name || a.error !== b.error) return false;
  }
  return true;
}

export interface PluginLoaderDeps {
  origin: string;
  getToken: () => string | undefined;
  router: RouterLike;
  /** Injectable for tests; defaults to the browser's dynamic ESM import. */
  importModule?: (url: string) => Promise<{ default?: unknown }>;
  /** Injectable for tests; defaults to authenticated `fetch().text()`. */
  fetchText?: (url: string, headers: Record<string, string>) => Promise<string>;
  /** Opens the picker for legacy bundles, which receive it through their compatibility API. */
  openPicker?: (request: FilePickerRequest) => Promise<FilePickerResult>;
  /** Called after a successful load/unload so the Quick Access Menu can re-render. */
  onChange?: () => void;
  onError?: (error: PluginLoadError) => void;
}

const ESMODULE_V1 = 1;

/** A plugin may execute only when the user enabled it and the daemon permits loading it now. */
function isLoadable(summary: PluginSummary): boolean {
  return summary.loadable && !summary.disabled;
}

/**
 * Loads Decky plugin bundles without recompiling them. ESM plugins import from
 * `/plugins/<name>/dist/index.js`; legacy plugins evaluate `/plugins/<name>/frontend_bundle` and
 * receive the compatibility API object.
 */
export class PluginLoader {
  private readonly deps: Required<Pick<PluginLoaderDeps, 'origin' | 'getToken' | 'router'>> &
    PluginLoaderDeps;
  private readonly loaded = new Map<string, LoadedPlugin>();
  private readonly summaries = new Map<string, PluginSummary>();
  private readonly errors = new Map<string, string>();
  private readonly listeners = new Set<() => void>();
  private readonly staleListeners = new Set<() => void>();
  private readonly loadTokens = new Map<string, number>();
  private readonly inflight = new Map<string, Promise<void>>();
  private nextLoadToken = 0;
  private generation = 0;
  private disposed = false;
  private snapshotDirty = true;
  private cachedSnapshot: PluginSnapshot | null = null;
  private lastNotifiedSnapshot: PluginSnapshot | null = null;

  constructor(deps: PluginLoaderDeps) {
    this.deps = deps;
    this.lastNotifiedSnapshot = this.snapshot();
  }

  /**
   * Derived snapshot of the three existing maps. The object and its arrays keep the same identity
   * until relevant plugin content, order or errors change, so a UI can subscribe without
   * recomputing joins on every render.
   */
  snapshot(): PluginSnapshot {
    if (!this.snapshotDirty && this.cachedSnapshot) return this.cachedSnapshot;
    const plugins = [...this.loaded.values()];
    const summaries = [...this.summaries.values()];
    const errors = [...this.errors.entries()].map(([name, error]) => ({ name, error }));
    const previous = this.cachedSnapshot;
    const equal =
      previous !== null &&
      previous.plugins.length === plugins.length &&
      previous.plugins.every((plugin, index) => plugin === plugins[index]) &&
      previous.summaries.length === summaries.length &&
      previous.summaries.every((summary, index) => {
        const next = summaries[index];
        return next !== undefined && sameSummary(summary, next);
      }) &&
      sameErrors(previous.errors, errors);
    const next = equal && previous ? previous : { plugins, summaries, errors };
    this.cachedSnapshot = next;
    this.snapshotDirty = false;
    return next;
  }

  /** All successfully loaded plugin definitions, in backend order. */
  plugins(): LoadedPlugin[] {
    return [...this.snapshot().plugins];
  }

  /** Per-plugin load failures, for the Quick Access Menu and diagnostics. */
  loadErrors(): PluginLoadError[] {
    return [...this.snapshot().errors];
  }

  /** Backend summaries from the last sync, including disabled and passive plugins. */
  pluginSummaries(): PluginSummary[] {
    return [...this.snapshot().summaries];
  }

  /** Subscribes a UI host to load/unload/reload changes. */
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Subscribes the inventory owner to a request for a read-only backend refresh. */
  onInventoryStale(listener: () => void): () => void {
    this.staleListeners.add(listener);
    return () => {
      this.staleListeners.delete(listener);
    };
  }

  /**
   * Asks the inventory owner to re-read `loader/get_plugins` after an action whose outcome the
   * panel cannot confirm. It never mutates plugin state itself.
   */
  markInventoryStale(): void {
    for (const listener of this.staleListeners) {
      listener();
    }
  }

  /**
   * Reconciles loaded bundles with the backend list: removes disabled, non-loadable or absent
   * plugins, skips unchanged ones, and loads new or replaced versions. A failure in one plugin never
   * prevents the others from loading.
   */
  async sync(summaries: PluginSummary[]): Promise<void> {
    await this.applyInventory(summaries);
  }

  /**
   * Applies a backend snapshot. The desired state (which plugins exist, and which may load) is
   * applied synchronously, and each plugin initialises independently, so a slow import cannot
   * delay a later disable/uninstall or safe-mode event. The returned promise settles when every
   * started load did; callers that only own the inventory do not need to await it.
   */
  applyInventory(summaries: PluginSummary[]): Promise<void> {
    if (this.disposed) return Promise.resolve();
    const currentSummaries = [...this.summaries.values()];
    const changed =
      currentSummaries.length !== summaries.length ||
      summaries.some((summary, index) => {
        const current = currentSummaries[index];
        return !current || !sameSummary(current, summary);
      });
    if (changed) {
      this.summaries.clear();
      for (const summary of summaries) {
        this.summaries.set(summary.name, summary);
      }
      this.snapshotDirty = true;
    }

    const enabled = new Set(
      summaries.filter((summary) => isLoadable(summary)).map((summary) => summary.name),
    );
    for (const summary of summaries) {
      if (!isLoadable(summary)) {
        // `unload` also invalidates an in-flight import so stale plugin code never evaluates;
        // entering safe mode therefore dismounts every plugin already loaded on this page.
        this.unload(summary.name);
      }
    }
    for (const name of [...this.loaded.keys()]) {
      if (!enabled.has(name)) {
        this.unload(name);
      }
    }

    const loads: Promise<void>[] = [];
    for (const summary of summaries) {
      if (!isLoadable(summary)) continue;
      const existing = this.loaded.get(summary.name);
      if (
        existing &&
        existing.version === (summary.version ?? null) &&
        existing.load_type === summary.load_type &&
        existing.revision === (summary.revision ?? null)
      ) {
        continue;
      }
      loads.push(this.loadShared(summary));
    }
    return Promise.allSettled(loads).then(() => {
      if (!this.disposed) this.notifyChange();
    });
  }

  /** Serialises concurrent observations of the same package identity into one initialisation. */
  private loadShared(summary: PluginSummary): Promise<void> {
    if (this.disposed) return Promise.resolve();
    const key = `${summary.name}\u0000${summary.version ?? ''}\u0000${summary.load_type}\u0000${summary.revision ?? ''}`;
    const existing = this.inflight.get(key);
    if (existing) return existing;
    const run = this.loadPlugin(summary).finally(() => {
      if (this.inflight.get(key) === run) {
        this.inflight.delete(key);
      }
    });
    this.inflight.set(key, run);
    return run;
  }

  /** Loads or replaces one plugin, isolating failures to that plugin. */
  async loadPlugin(summary: PluginSummary): Promise<void> {
    if (this.disposed) return;
    if (!isLoadable(summary)) {
      this.unload(summary.name);
      return;
    }
    this.unload(summary.name);
    if (this.errors.delete(summary.name)) {
      this.snapshotDirty = true;
    }
    this.nextLoadToken += 1;
    const token = this.nextLoadToken;
    this.loadTokens.set(summary.name, token);
    try {
      const definition =
        summary.load_type === ESMODULE_V1
          ? await this.loadEsm(summary, token)
          : await this.loadLegacy(summary, token);
      // The token moved while the module was imported or the legacy bundle was fetched: do not
      // evaluate stale plugin code, and never let it register listeners over a newer instance.
      if (!definition || this.disposed) {
        return;
      }
      if (typeof definition !== 'object') {
        throw new Error('plugin entry did not return an object');
      }
      // The desired state may have changed while an import or a legacy fetch was in flight.
      const desired = this.summaries.get(summary.name);
      if (
        this.loadTokens.get(summary.name) !== token ||
        !desired ||
        !isLoadable(desired) ||
        desired.version !== summary.version ||
        desired.load_type !== summary.load_type ||
        desired.revision !== summary.revision
      ) {
        definition.onDismount?.();
        return;
      }
      this.loaded.set(summary.name, {
        name: summary.name,
        version: summary.version ?? null,
        load_type: summary.load_type,
        revision: summary.revision ?? null,
        definition,
      });
      this.snapshotDirty = true;
      // Publish this plugin now: a slower sibling import must not delay a panel that can already
      // render it.
      this.notifyChange();
    } catch (err: unknown) {
      if (this.loadTokens.get(summary.name) === token) {
        const message = err instanceof Error ? `${err.name}: ${err.message}` : String(err);
        if (this.errors.get(summary.name) !== message) {
          this.errors.set(summary.name, message);
          this.snapshotDirty = true;
        }
        this.deps.onError?.({ name: summary.name, error: message });
        this.notifyChange();
      }
    }
  }

  /** Unloads one plugin and calls its `onDismount` hook exactly once. */
  unload(name: string): void {
    this.nextLoadToken += 1;
    this.loadTokens.set(name, this.nextLoadToken);
    // A load still in flight belongs to the token just invalidated. Drop its dedupe entry so a
    // later enable starts a fresh import instead of joining the discarded one.
    for (const key of this.inflight.keys()) {
      if (key.startsWith(`${name}\u0000`)) {
        this.inflight.delete(key);
      }
    }
    const existing = this.loaded.get(name);
    if (!existing) return;
    try {
      existing.definition.onDismount?.();
    } catch (err: unknown) {
      console.warn(`[ZeroDeck] onDismount failed for ${name}`, err);
    }
    disposeDeckyApi(name);
    // The picker is a modal overlay: one open dialog blocks everything else, so it can only belong
    // to the plugin being retired. Reject it instead of letting it resolve into stale code.
    cancelActivePickers();
    if (this.loaded.delete(name)) {
      this.snapshotDirty = true;
    }
    this.notifyChange();
  }

  /** Reloads one plugin with a fresh generation URL, only if it is currently loadable. */
  async reload(name: string): Promise<void> {
    const summary = this.summaries.get(name);
    if (!summary) return;
    if (!isLoadable(summary)) {
      // Reload events carry no inventory of their own: rely on the last synced effective
      // permission so a stale event cannot re-import a plugin disabled or blocked by safe mode.
      this.unload(name);
      return;
    }
    this.generation += 1;
    await this.loadPlugin(summary);
    this.notifyChange();
  }

  /** Unloads everything, used when Steam navigates or the loader shuts down. */
  unloadAll(): void {
    for (const name of [...this.loaded.keys()]) {
      this.unload(name);
    }
  }

  /**
   * Permanently retires this loader: invalidates in-flight loads (so a late factory never runs),
   * unloads every plugin and drops listeners. Used when a CEF retry replaces the loader instance.
   */
  dispose(): void {
    this.disposed = true;
    for (const name of [
      ...this.summaries.keys(),
      ...this.loaded.keys(),
      ...this.loadTokens.keys(),
    ]) {
      this.nextLoadToken += 1;
      this.loadTokens.set(name, this.nextLoadToken);
    }
    this.inflight.clear();
    for (const name of [...this.loaded.keys()]) {
      this.unload(name);
    }
    this.errors.clear();
    this.summaries.clear();
    this.snapshotDirty = true;
    this.listeners.clear();
    this.staleListeners.clear();
  }

  private async loadEsm(
    summary: PluginSummary,
    token: number,
  ): Promise<PluginDefinition | undefined> {
    const moduleUrl = `${this.deps.origin}/plugins/${encodeURIComponent(summary.name)}/dist/index.js?generation=${encodeURIComponent(
      this.generationKey(summary),
    )}`;
    const importModule =
      this.deps.importModule ??
      ((url: string) => import(/* @vite-ignore */ url) as Promise<{ default?: unknown }>);
    const module = await importModule(moduleUrl);
    if (this.loadTokens.get(summary.name) !== token) {
      return undefined;
    }
    const factory = module.default;
    if (typeof factory !== 'function') {
      throw new Error('ES module default export is not a plugin factory');
    }
    return (await factory()) as PluginDefinition;
  }

  private async loadLegacy(
    summary: PluginSummary,
    token: number,
  ): Promise<PluginDefinition | undefined> {
    const url = `${this.deps.origin}/plugins/${encodeURIComponent(summary.name)}/frontend_bundle`;
    const fetchText =
      this.deps.fetchText ??
      (async (target: string, headers: Record<string, string>) => {
        const response = await fetch(target, { headers });
        if (!response.ok) throw new Error(`frontend_bundle returned HTTP ${response.status}`);
        return response.text();
      });
    const token_header = this.deps.getToken() ?? '';
    const source = await fetchText(url, { 'X-Decky-Auth': token_header });
    if (this.loadTokens.get(summary.name) !== token) {
      return undefined;
    }
    // Legacy bundles are expressions evaluated by Decky's contract. Indirect eval preserves the
    // completion value of an IIFE ending in a semicolon or a sourceMappingURL comment.
    // biome-ignore lint/security/noGlobalEval: legacy Decky plugin bundles are evaluated by contract.
    const evaluate = globalThis.eval;
    const factory = evaluate(
      `${source}\n//# sourceURL=decky://zerodeck/legacy_plugin/${encodeURIComponent(summary.name)}/index.js`,
    ) as (api: LegacyPluginApi) => PluginDefinition;
    if (typeof factory !== 'function') {
      throw new Error('legacy bundle did not evaluate to a plugin factory');
    }
    const options: LoaderApiOptions = {
      origin: this.deps.origin,
      getToken: this.deps.getToken,
      openPicker: this.deps.openPicker,
    };
    return factory(createLegacyPluginApi(this.deps.router, summary.name, options));
  }

  private generationKey(summary: PluginSummary): string {
    // A revision identifies the installed artifact, so reinstalling the same version still busts
    // the dynamic-import cache. Plugins installed before revisions keep the version-based key.
    const identity = summary.revision ?? `${summary.version ?? '0'}-${summary.load_type}`;
    return `${identity}-${this.generation}`;
  }

  private notifyChange(): void {
    const current = this.snapshot();
    if (current === this.lastNotifiedSnapshot) return;
    this.lastNotifiedSnapshot = current;
    this.deps.onChange?.();
    for (const listener of this.listeners) {
      listener();
    }
  }
}
