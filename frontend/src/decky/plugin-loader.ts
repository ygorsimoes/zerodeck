/**
 * Loads, activates and tears down Decky plugin bundles in the Steam page.
 *
 * ESM plugins are imported from the daemon origin and legacy IIFE bundles receive the compatibility
 * API. Plugins share the page JS realm (no sandbox). A generation guard invalidates stale
 * factories and API bindings, but native ESM evaluation itself cannot be cancelled once started.
 */

import {
  cancelActivePickers,
  type FilePickerRequest,
  type FilePickerResult,
} from '../qam/file-picker.ts';
import {
  activateDeckyApi,
  createLegacyPluginApi,
  type DeckyApiActivation,
  type LegacyPluginApi,
  type LoaderApiOptions,
  type RouterLike,
} from './api.ts';
import { bindPluginModalOwner, closeDflModalHosts, runWithDflModalOwner } from './dfl.ts';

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

/** A plugin whose module or bundle produced a definition and is currently published. */
export interface LoadedPlugin {
  name: string;
  version?: string | null;
  load_type: number;
  revision?: string | null;
  definition: PluginDefinition;
}

/** Failure message recorded for one plugin during its last load attempt. */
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

/** Structured diagnostic emitted when an ESM `import()` stays pending past `importTimeoutMs`. */
export interface PluginImportTimeoutDiagnostic {
  name: string;
  attempt: number;
  url: string;
  timeoutMs: number;
}

/** Host dependencies and injectable test seams for {@link PluginLoader}. */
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
  /**
   * Optional diagnostic timeout (ms) for a pending ESM `import()`. Emits a structured warning
   * without cancelling module evaluation or altering load/disable semantics.
   */
  importTimeoutMs?: number;
  /** Optional sink for import-timeout diagnostics; defaults to `console.warn`. */
  onImportTimeout?: (diagnostic: PluginImportTimeoutDiagnostic) => void;
}

const ESMODULE_V1 = 1;

interface LoadAttempt {
  readonly token: number;
  readonly name: string;
  /** Picker ownership identity for this activation, independent from older attempts. */
  readonly owner: object;
  api?: DeckyApiActivation;
  importTimer?: ReturnType<typeof setTimeout>;
  released: boolean;
}

/** A plugin may execute only when the user enabled it and the daemon permits loading it now. */
function isLoadable(summary: PluginSummary): boolean {
  return summary.loadable && !summary.disabled;
}

/**
 * Loads Decky plugin bundles without recompiling them. ESM plugins import from
 * `/plugins/<name>/dist/index.js`; legacy plugins evaluate `/plugins/<name>/frontend_bundle` and
 * receive the compatibility API object.
 *
 * Plugins share the Steam page JS realm (no sandbox isolation). Native ESM `import()` evaluates
 * top-level module code before resolving and cannot be cancelled by a generation change; the
 * generation guard protects factory execution and plugin activation so stale plugins never mount.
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
  private readonly attempts = new Map<number, LoadAttempt>();
  private readonly generations = new Map<string, number>();
  private nextLoadToken = 0;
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
    const summaries = [...this.summaries.values()];
    const plugins = summaries.flatMap((summary) => {
      const loaded = this.loaded.get(summary.name);
      return loaded ? [loaded] : [];
    });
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
    const previousSummaries = [...this.summaries.values()];
    const changed =
      previousSummaries.length !== summaries.length ||
      summaries.some((summary, index) => {
        const current = previousSummaries[index];
        return !current || !sameSummary(current, summary);
      });
    const previousNames = new Set<string>([
      ...previousSummaries.map((summary) => summary.name),
      ...this.loaded.keys(),
      ...this.errors.keys(),
      ...[...this.attempts.values()].map((attempt) => attempt.name),
    ]);
    const desired = new Set(summaries.map((summary) => summary.name));
    if (changed) {
      this.summaries.clear();
      for (const summary of summaries) {
        this.summaries.set(summary.name, summary);
      }
      this.snapshotDirty = true;
    }

    for (const summary of summaries) {
      if (!isLoadable(summary)) {
        // `unload` also invalidates an in-flight attempt so a stale factory never runs or
        // activates. Native ESM `import()` evaluates top-level module code before resolving and
        // cannot be cancelled in the shared Steam page. Entering safe mode or disabling a plugin
        // dismounts it and clears its stale load error.
        this.unload(summary.name);
        if (this.errors.delete(summary.name)) {
          this.snapshotDirty = true;
        }
      }
    }
    for (const name of previousNames) {
      if (!desired.has(name)) {
        this.unload(name);
        if (this.errors.delete(name)) {
          this.snapshotDirty = true;
        }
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
    const attempt: LoadAttempt = {
      token,
      name: summary.name,
      owner: {},
      released: false,
    };
    this.attempts.set(token, attempt);
    let published = false;
    try {
      const definition =
        summary.load_type === ESMODULE_V1
          ? await this.loadEsm(summary, token, attempt)
          : await this.loadLegacy(summary, token, attempt);
      // The attempt moved while the module was imported or the legacy bundle was fetched: top-level
      // ESM evaluation cannot be cancelled, so do not run or publish a stale factory, and never
      // let it keep listeners over a newer instance.
      if (!definition || this.disposed) {
        return;
      }
      if (typeof definition !== 'object') {
        throw new Error('plugin entry did not return an object');
      }
      // The desired state may have changed while an import, fetch or factory was in flight.
      if (!this.isAttemptCurrent(summary, token, attempt)) {
        try {
          definition.onDismount?.();
        } catch (err: unknown) {
          console.warn(`[ZeroDeck] onDismount failed for ${summary.name}`, err);
        }
        return;
      }
      const ownedDefinition =
        definition.content === undefined
          ? definition
          : {
              ...definition,
              content: bindPluginModalOwner(attempt.owner, definition.content),
            };
      this.loaded.set(summary.name, {
        name: summary.name,
        version: summary.version ?? null,
        load_type: summary.load_type,
        revision: summary.revision ?? null,
        definition: ownedDefinition,
      });
      published = true;
      this.snapshotDirty = true;
      // Publish this plugin now: a slower sibling import must not delay a panel that can already
      // render it.
      this.notifyChange();
    } catch (err: unknown) {
      if (!this.disposed && this.loadTokens.get(summary.name) === token) {
        const message = err instanceof Error ? `${err.name}: ${err.message}` : String(err);
        if (this.errors.get(summary.name) !== message) {
          this.errors.set(summary.name, message);
          this.snapshotDirty = true;
        }
        this.deps.onError?.({ name: summary.name, error: message });
        this.notifyChange();
      }
    } finally {
      if (!published) {
        this.releaseAttempt(attempt);
        this.attempts.delete(token);
      }
    }
  }

  /** Unloads one plugin and calls its `onDismount` hook exactly once. */
  unload(name: string): void {
    this.nextLoadToken += 1;
    this.loadTokens.set(name, this.nextLoadToken);
    // A load still in flight belongs to the token just invalidated. Drop its dedupe entry so a
    // later enable starts a fresh import instead of joining the discarded one.
    for (const key of [...this.inflight.keys()]) {
      if (key.startsWith(`${name}\u0000`)) {
        this.inflight.delete(key);
      }
    }
    const existing = this.loaded.get(name);
    if (existing) {
      try {
        existing.definition.onDismount?.();
      } catch (err: unknown) {
        console.warn(`[ZeroDeck] onDismount failed for ${name}`, err);
      }
      if (this.loaded.delete(name)) {
        this.snapshotDirty = true;
      }
    }
    // Release API bindings and pickers owned by this plugin's attempt even when no definition was
    // published yet (failed or still-pending loads must not leak listeners or modal dialogs).
    for (const attempt of [...this.attempts.values()]) {
      if (attempt.name === name) {
        this.releaseAttempt(attempt);
        this.attempts.delete(attempt.token);
      }
    }
    if (existing) {
      this.notifyChange();
    }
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
    this.generations.set(name, (this.generations.get(name) ?? 0) + 1);
    await this.loadPlugin(summary);
    this.notifyChange();
  }

  /** Unloads everything, used when Steam navigates or the loader shuts down. */
  unloadAll(): void {
    const names = new Set<string>([
      ...this.loaded.keys(),
      ...[...this.attempts.values()].map((attempt) => attempt.name),
    ]);
    for (const name of names) {
      this.unload(name);
    }
  }

  /**
   * Permanently retires this loader: invalidates in-flight loads (so a late factory never runs),
   * unloads every plugin and drops listeners. Used when a CEF retry replaces the loader instance.
   */
  dispose(): void {
    this.disposed = true;
    const names = new Set<string>([
      ...this.summaries.keys(),
      ...this.loaded.keys(),
      ...this.loadTokens.keys(),
      ...[...this.attempts.values()].map((attempt) => attempt.name),
    ]);
    for (const name of names) {
      this.unload(name);
    }
    for (const attempt of [...this.attempts.values()]) {
      this.releaseAttempt(attempt);
      this.attempts.delete(attempt.token);
    }
    this.inflight.clear();
    this.errors.clear();
    this.summaries.clear();
    this.snapshotDirty = true;
    this.listeners.clear();
    this.staleListeners.clear();
  }

  private isAttemptCurrent(summary: PluginSummary, token: number, attempt: LoadAttempt): boolean {
    if (this.disposed || attempt.released) return false;
    if (this.loadTokens.get(summary.name) !== token) return false;
    const desired = this.summaries.get(summary.name);
    return Boolean(
      desired &&
      isLoadable(desired) &&
      desired.version === summary.version &&
      desired.load_type === summary.load_type &&
      desired.revision === summary.revision,
    );
  }

  private clearImportTimer(attempt: LoadAttempt): void {
    if (attempt.importTimer !== undefined) {
      clearTimeout(attempt.importTimer);
      attempt.importTimer = undefined;
    }
  }

  private releaseAttempt(attempt: LoadAttempt): void {
    if (attempt.released) return;
    attempt.released = true;
    this.clearImportTimer(attempt);
    attempt.api?.dispose();
    cancelActivePickers(attempt.owner);
    closeDflModalHosts(attempt.owner);
  }

  private async loadEsm(
    summary: PluginSummary,
    token: number,
    attempt: LoadAttempt,
  ): Promise<PluginDefinition | undefined> {
    attempt.api = activateDeckyApi(summary.name, attempt.owner);
    const moduleUrl = `${this.deps.origin}/plugins/${encodeURIComponent(summary.name)}/dist/index.js?generation=${encodeURIComponent(
      this.generationKey(summary),
    )}`;
    const importModule =
      this.deps.importModule ??
      ((url: string) => import(/* @vite-ignore */ url) as Promise<{ default?: unknown }>);
    const timeoutMs = this.deps.importTimeoutMs;
    if (typeof timeoutMs === 'number' && Number.isFinite(timeoutMs) && timeoutMs > 0) {
      attempt.importTimer = setTimeout(() => {
        attempt.importTimer = undefined;
        if (!this.isAttemptCurrent(summary, token, attempt)) return;
        const diagnostic: PluginImportTimeoutDiagnostic = {
          name: summary.name,
          attempt: token,
          url: moduleUrl,
          timeoutMs,
        };
        if (this.deps.onImportTimeout) {
          this.deps.onImportTimeout(diagnostic);
        } else {
          console.warn('[ZeroDeck] plugin ESM import is still pending', diagnostic);
        }
      }, timeoutMs);
    }
    // Native `import()` runs top-level module evaluation before this promise resolves; the
    // generation guard below prevents stale factory invocation and activation, not evaluation.
    let module: { default?: unknown };
    try {
      module = await importModule(moduleUrl);
    } finally {
      this.clearImportTimer(attempt);
    }
    if (!this.isAttemptCurrent(summary, token, attempt)) {
      return undefined;
    }
    const factory = module.default;
    if (typeof factory !== 'function') {
      throw new Error('ES module default export is not a plugin factory');
    }
    attempt.api.ensureBound();
    if (!this.isAttemptCurrent(summary, token, attempt)) {
      return undefined;
    }
    return (await runWithDflModalOwner(attempt.owner, () => factory())) as PluginDefinition;
  }

  private async loadLegacy(
    summary: PluginSummary,
    token: number,
    attempt: LoadAttempt,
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
    if (!this.isAttemptCurrent(summary, token, attempt)) {
      return undefined;
    }
    // Legacy bundles are expressions evaluated by Decky's contract. Indirect eval preserves the
    // completion value of an IIFE ending in a semicolon or a sourceMappingURL comment.
    // oxlint-disable-next-line no-eval -- legacy Decky plugin bundles are evaluated by contract.
    const evaluate = globalThis.eval;
    const factory = runWithDflModalOwner(attempt.owner, () =>
      evaluate(
        `${source}\n//# sourceURL=decky://zerodeck/legacy_plugin/${encodeURIComponent(summary.name)}/index.js`,
      ),
    ) as (api: LegacyPluginApi) => PluginDefinition;
    if (typeof factory !== 'function') {
      throw new Error('legacy bundle did not evaluate to a plugin factory');
    }
    if (!this.isAttemptCurrent(summary, token, attempt)) {
      return undefined;
    }
    const options: LoaderApiOptions = {
      origin: this.deps.origin,
      getToken: this.deps.getToken,
      openPicker: this.deps.openPicker,
      pickerOwner: attempt.owner,
    };
    return runWithDflModalOwner(attempt.owner, () =>
      factory(createLegacyPluginApi(this.deps.router, summary.name, options)),
    );
  }

  private generationKey(summary: PluginSummary): string {
    // A revision identifies the installed artifact, so reinstalling the same version still busts
    // the dynamic-import cache. Plugins installed before revisions keep the version-based key.
    const identity = summary.revision ?? `${summary.version ?? '0'}-${summary.load_type}`;
    const generation = this.generations.get(summary.name) ?? 0;
    return `${identity}-${generation}`;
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
