/**
 * Finds Steam's webpack module exports and installs the globals the frontend bundle externalizes.
 * This runs before `index.js`; importing React first would fail because the shim reads these globals
 * during module evaluation.
 */

import {
  type BootstrapStrategy,
  detectSteamEnvironment,
  selectBootstrapStrategy,
} from './steam/adapter.ts';

export interface SteamGlobals {
  react: Record<string, unknown>;
  reactDom: Record<string, unknown>;
  jsx: Record<string, unknown>;
}

type ModuleExports = Record<string, unknown>;

interface WebpackModule {
  exports?: unknown;
}

interface WebpackRequire {
  (id: string): unknown;
  m?: Record<string, unknown>;
  c?: Record<string, WebpackModule>;
}

type GlobalScope = typeof globalThis & {
  webpackChunksteamui?: unknown[];
  SP_REACT?: Record<string, unknown>;
  SP_REACTDOM?: Record<string, unknown>;
  SP_JSX?: Record<string, unknown>;
};

function asExports(value: unknown): ModuleExports | undefined {
  return value !== null && typeof value === 'object' ? (value as ModuleExports) : undefined;
}

function createJsxFallback(react: ModuleExports): ModuleExports {
  const createElement = react.createElement as
    | ((type: unknown, props: unknown, ...children: unknown[]) => unknown)
    | undefined;
  if (!createElement) return {};
  const jsx = (type: unknown, props: unknown, key?: unknown) => {
    const { children, ...rest } = (props ?? {}) as Record<string, unknown>;
    return createElement(type, key === undefined ? rest : { ...rest, key }, children);
  };
  return { jsx, jsxs: jsx, Fragment: react.Fragment };
}

/** Selects the React, ReactDOM and JSX runtimes from a module export set. */
export function selectSteamGlobals(modules: Iterable<unknown>): SteamGlobals | undefined {
  let react: ModuleExports | undefined;
  let dom: ModuleExports | undefined;
  let client: ModuleExports | undefined;
  let jsx: ModuleExports | undefined;
  for (const value of modules) {
    try {
      for (const candidate of [value, asExports(value)?.default]) {
        const item = asExports(candidate);
        if (!item) continue;
        if (
          typeof item.createElement === 'function' &&
          typeof item.useLayoutEffect === 'function' &&
          item.Component
        )
          react ??= item;
        if (typeof item.createPortal === 'function') dom ??= item;
        if (typeof item.createRoot === 'function') client ??= item;
        if (typeof item.jsx === 'function' && typeof item.jsxs === 'function') jsx ??= item;
      }
    } catch {
      // A lazy export can throw before its own chunk has initialized.
    }
  }
  if (!react || !dom || !client) return undefined;
  const reactDom =
    dom === client ? dom : Object.assign(Object.create(dom), { createRoot: client.createRoot });
  return { react, reactDom, jsx: jsx ?? createJsxFallback(react) };
}

// Steam React 19 exposes factories but hides the module cache. Only load unique
// runtime signatures. Application modules often mention one or two of these APIs.
function runtimeModules(require: WebpackRequire): unknown[] {
  if (require.c)
    return Object.values(require.c)
      .slice(0, 5000)
      .map((m) => m.exports);
  if (!require.m || typeof require !== 'function') return [];
  const signatures = [
    ['react.transitional.element', 'PureComponent', 'useLayoutEffect', 'createElement'],
    ['react.portal', 'flushSync', 'createPortal'],
    ['react.transitional.element', 'react.portal', 'createRoot', 'useLayoutEffect'],
  ];
  const candidates = signatures.map(() => new Set<string>());
  for (const [id, factory] of Object.entries(require.m).slice(0, 5000)) {
    if (typeof factory !== 'function') continue;
    const source = Function.prototype.toString.call(factory);
    signatures.forEach((terms, index) => {
      if (terms.every((term) => source.includes(term))) candidates[index]?.add(id);
    });
  }
  const modules: unknown[] = [];
  for (const ids of candidates) {
    if (ids.size !== 1) continue;
    for (const id of ids) {
      try {
        modules.push(require(id));
      } catch {
        /* incomplete chunk */
      }
    }
  }
  return modules;
}

const runtimes = new WeakMap<unknown[], WebpackRequire>();
function findWebpackRequire(scope: GlobalScope): WebpackRequire | undefined {
  const chunks = scope.webpackChunksteamui;
  if (!Array.isArray(chunks)) return undefined;
  const existing = runtimes.get(chunks);
  if (existing) return existing;
  let webpackRequire: WebpackRequire | undefined;
  try {
    chunks.push([
      [Symbol('zerodeck-bootstrap')],
      {},
      (require: WebpackRequire) => {
        webpackRequire = require;
        runtimes.set(chunks, require);
      },
    ]);
  } catch {
    return undefined;
  }
  return webpackRequire;
}

/** Result of installing Steam globals, including why a page could not be bootstrapped. */
export interface SteamGlobalsInstallResult {
  ok: boolean;
  strategy: BootstrapStrategy;
  reason?: string;
}

/**
 * Installs Steam globals and reports the detected strategy. The plain [`installSteamGlobals`]
 * wrapper keeps the original boolean contract for callers that only need success/failure.
 */
export function installSteamGlobalsDetailed(
  scope: GlobalScope = globalThis as GlobalScope,
): SteamGlobalsInstallResult {
  const environment = detectSteamEnvironment(scope);
  const strategy = selectBootstrapStrategy(environment);
  if (strategy === 'globals') {
    if (scope.SP_REACT && scope.SP_REACTDOM) {
      scope.SP_JSX ??= createJsxFallback(scope.SP_REACT);
      return { ok: true, strategy };
    }
  }
  if (strategy === 'webpack') {
    const require = findWebpackRequire(scope);
    if (!require) return { ok: false, strategy, reason: 'webpack_require_unavailable' };
    const modules = runtimeModules(require);
    const selected = selectSteamGlobals(modules);
    if (selected) {
      scope.SP_REACT = selected.react;
      scope.SP_REACTDOM = selected.reactDom;
      scope.SP_JSX = selected.jsx;
      return { ok: true, strategy };
    }
    return {
      ok: false,
      strategy,
      reason: modules.length
        ? 'runtime_incompatible'
        : require.c
          ? 'runtime_not_ready'
          : 'webpack_cache_unavailable',
    };
  }
  if (strategy === 'esm') {
    return {
      ok: false,
      strategy,
      reason:
        'Steam is using native ES modules; this build must resolve them through the module bridge',
    };
  }
  return {
    ok: false,
    strategy,
    reason: 'Steam exposed neither React globals nor a known module system',
  };
}

/** Injects the module bridge (Steam's native ES module client) dependencies. */
export interface EsmBridgeDeps {
  /** Loads one Steam module URL; injectable so tests never touch the network. */
  importModule?: (url: string) => Promise<Record<string, unknown>>;
  /** Document used to find Steam's module scripts. */
  document?: Pick<Document, 'querySelectorAll'>;
  /** Maximum number of module scripts imported in one probe. */
  limit?: number;
  /** Overall budget for resolving Steam's module scripts; a stalled import is abandoned. */
  budgetMs?: number;
}

const DEFAULT_ESM_BUDGET_MS = 5_000;

/** Rejects when `promise` does not settle inside `milliseconds`, without cancelling the import. */
function withTimeout<T>(promise: Promise<T>, milliseconds: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('Steam module import timed out')), milliseconds);
  });
  return Promise.race([promise, timeout]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}

/** Imports Steam's module scripts and adopts the first set that exposes React, ReactDOM and JSX. */
export async function installSteamGlobalsFromEsm(
  scope: GlobalScope = globalThis as GlobalScope,
  deps: EsmBridgeDeps = {},
): Promise<SteamGlobalsInstallResult> {
  const document = deps.document ?? scope.document;
  const limit = deps.limit ?? 8;
  if (!document?.querySelectorAll) {
    return {
      ok: false,
      strategy: 'esm',
      reason: 'the page exposes no document to resolve Steam module scripts from',
    };
  }

  const sources = new Set<string>();
  for (const element of Array.from(document.querySelectorAll('script[type="module"][src]'))) {
    const src = element.getAttribute('src')?.trim();
    if (!src) continue;
    sources.add(src);
    if (sources.size >= limit) break;
  }
  if (sources.size === 0) {
    return {
      ok: false,
      strategy: 'esm',
      reason: 'Steam exposed an ES module library but no module script could be resolved',
    };
  }

  const importModule =
    deps.importModule ??
    ((url: string) => import(/* @vite-ignore */ url) as Promise<Record<string, unknown>>);

  const modules: unknown[] = [];
  let budget = deps.budgetMs ?? DEFAULT_ESM_BUDGET_MS;
  for (const src of sources) {
    if (budget <= 0) break;
    let url: string;
    try {
      url = new URL(src, scope.location?.href).href;
    } catch {
      continue;
    }
    const started = Date.now();
    try {
      const namespace = await withTimeout(importModule(url), budget);
      modules.push(namespace);
      if (namespace && typeof namespace === 'object' && 'default' in namespace) {
        modules.push(namespace.default);
      }
    } catch {
      // A Steam asset may be a worker, a chunk without exports or a stalled request; the remaining
      // budget still lets the next script run.
    } finally {
      budget -= Date.now() - started;
    }
  }

  const selected = selectSteamGlobals(modules);
  if (!selected) {
    return {
      ok: false,
      strategy: 'esm',
      reason: `resolved ${sources.size} Steam module scripts without a React runtime`,
    };
  }
  scope.SP_REACT = selected.react;
  scope.SP_REACTDOM = selected.reactDom;
  scope.SP_JSX = selected.jsx;
  return { ok: true, strategy: 'esm' };
}

/**
 * Resolves Steam globals immediately when ready and retries a late Webpack runtime,
 * while a native ES module client imports Steam's own module scripts and adopts their runtime. The
 * bridge never loads React from a third party and never mutates Steam's module registry.
 */
export async function installSteamGlobalsWithEsm(
  scope: GlobalScope = globalThis as GlobalScope,
  deps: EsmBridgeDeps = {},
): Promise<SteamGlobalsInstallResult> {
  const environment = detectSteamEnvironment(scope);
  const strategy = selectBootstrapStrategy(environment);
  if (strategy === 'globals' || strategy === 'webpack') {
    const chunks = scope.webpackChunksteamui;
    let direct = installSteamGlobalsDetailed(scope);
    for (const delay of [150, 450, 1000]) {
      if (direct.ok || direct.strategy !== 'webpack') break;
      await new Promise((resolve) => setTimeout(resolve, delay));
      if (chunks !== scope.webpackChunksteamui)
        return { ok: false, strategy, reason: 'context_changed' };
      direct = installSteamGlobalsDetailed(scope);
    }
    if (direct.ok || !environment.hasEsmLibrary) return direct;
    return installSteamGlobalsFromEsm(scope, deps);
  }
  if (strategy === 'esm') return installSteamGlobalsFromEsm(scope, deps);
  return installSteamGlobalsDetailed(scope);
}

/** Installs Steam globals from the page's module cache. Returns false when React is unavailable. */
export function installSteamGlobals(scope: GlobalScope = globalThis as GlobalScope): boolean {
  return installSteamGlobalsDetailed(scope).ok;
}
