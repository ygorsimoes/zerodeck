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
import {
  requiredSteamGlobalExports,
  safeReadProperty,
  validateSteamGlobals,
} from './steam/contract.ts';
import { PropertyTransaction, snapshotPropertyDescriptor } from './steam/ownership.ts';

/** Resolved Steam React module exports ready to be published as `SP_*` globals. */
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
  location?: { href?: string };
  webpackChunksteamui?: unknown[];
  SP_REACT?: Record<string, unknown>;
  SP_REACTDOM?: Record<string, unknown>;
  SP_JSX?: Record<string, unknown>;
};

const MAX_MODULE_SCAN = 5_000;

function asExports(value: unknown): ModuleExports | undefined {
  return value !== null && (typeof value === 'object' || typeof value === 'function')
    ? (value as ModuleExports)
    : undefined;
}

function hasRequiredExports(pkg: string, value: unknown): boolean {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return false;
  for (const name of requiredSteamGlobalExports(pkg)) {
    if (typeof safeReadProperty(value, name) !== 'function') return false;
  }
  return true;
}

function createJsxFallback(react: ModuleExports): ModuleExports {
  const createElement = safeReadProperty(react, 'createElement');
  if (typeof createElement !== 'function') return {};
  const createElementFn = createElement as (
    type: unknown,
    props: unknown,
    ...children: unknown[]
  ) => unknown;
  const jsx = (type: unknown, props: unknown, key?: unknown) => {
    const source =
      props !== null && typeof props === 'object' ? (props as Record<string, unknown>) : {};
    const { children, ...rest } = source;
    return createElementFn(type, key === undefined ? rest : { ...rest, key }, children);
  };
  return { jsx, jsxs: jsx, Fragment: safeReadProperty(react, 'Fragment') };
}

function copyPropertyDescriptors(source: object): ModuleExports {
  const output: ModuleExports = {};
  try {
    const descriptors = Object.getOwnPropertyDescriptors(source);
    for (const key of Reflect.ownKeys(descriptors)) {
      try {
        const descriptor = descriptors[key as keyof typeof descriptors];
        if (descriptor) Object.defineProperty(output, key, descriptor);
      } catch {
        // Keep copying the remaining exports when one descriptor cannot be redefined.
      }
    }
  } catch {
    // A hostile/lazy source cannot make the bridge throw.
  }
  return output;
}

/**
 * Returns a coherent JSX runtime: `jsx`/`jsxs` functions are already required, and a missing
 * `Fragment` is supplied from React's own Fragment without mutating Steam's object.
 */
function coherentJsxRuntime(jsx: ModuleExports, react: ModuleExports): ModuleExports | undefined {
  if (
    typeof safeReadProperty(jsx, 'jsx') !== 'function' ||
    typeof safeReadProperty(jsx, 'jsxs') !== 'function'
  ) {
    return undefined;
  }
  const jsxFragment = safeReadProperty(jsx, 'Fragment');
  const reactFragment = safeReadProperty(react, 'Fragment');
  if (jsxFragment === undefined && reactFragment !== undefined) {
    const copy = copyPropertyDescriptors(jsx);
    try {
      Object.defineProperty(copy, 'Fragment', {
        value: reactFragment,
        writable: true,
        enumerable: true,
        configurable: true,
      });
    } catch {
      return undefined;
    }
    return copy;
  }
  return jsx;
}

function mergeClientExports(dom: ModuleExports, client: ModuleExports): ModuleExports {
  if (dom === client) return dom;
  const merged = copyPropertyDescriptors(dom);
  try {
    for (const key of Reflect.ownKeys(client)) {
      if (key !== 'createRoot' && Object.hasOwn(merged, key)) continue;
      try {
        const descriptor = Object.getOwnPropertyDescriptor(client, key);
        if (descriptor) Object.defineProperty(merged, key, descriptor);
      } catch {
        // Skip an export whose getter/descriptor cannot be copied safely.
      }
    }
  } catch {
    // Keep the DOM exports already collected.
  }
  return merged;
}

interface RoleCandidates {
  react: ModuleExports[];
  portal: ModuleExports[];
  client: ModuleExports[];
  jsx: ModuleExports[];
}

function emptyRoles(): RoleCandidates {
  return { react: [], portal: [], client: [], jsx: [] };
}

function addUnique(list: ModuleExports[], value: ModuleExports): void {
  if (!list.includes(value)) list.push(value);
}

/** Reads one module/source namespace without executing getters or factories. */
function collectSourceRoles(source: unknown): RoleCandidates {
  const roles = emptyRoles();
  const seen = new Set<ModuleExports>();
  const inspect = (candidate: unknown): void => {
    const item = asExports(candidate);
    if (!item || seen.has(item)) return;
    seen.add(item);
    if (hasRequiredExports('react', item)) roles.react.push(item);
    if (typeof safeReadProperty(item, 'createPortal') === 'function') roles.portal.push(item);
    if (typeof safeReadProperty(item, 'createRoot') === 'function') roles.client.push(item);
    if (
      typeof safeReadProperty(item, 'jsx') === 'function' &&
      typeof safeReadProperty(item, 'jsxs') === 'function'
    ) {
      roles.jsx.push(item);
    }
  };
  inspect(source);
  const defaultValue = safeReadProperty(source, 'default');
  if (defaultValue !== undefined && defaultValue !== source) inspect(defaultValue);
  return roles;
}

function sameSteamGlobals(left: SteamGlobals, right: SteamGlobals): boolean {
  return left.react === right.react && left.reactDom === right.reactDom && left.jsx === right.jsx;
}

function assembleGlobals(
  react: ModuleExports,
  portal: ModuleExports,
  client: ModuleExports,
  jsxCandidate: ModuleExports | undefined,
): SteamGlobals | undefined {
  const reactDom = mergeClientExports(portal, client);
  const jsxRuntime = jsxCandidate
    ? coherentJsxRuntime(jsxCandidate, react)
    : createJsxFallback(react);
  if (!jsxRuntime) return undefined;
  const candidate = { react, reactDom, jsx: jsxRuntime };
  return validateSteamGlobals(candidate).ok ? candidate : undefined;
}

/** A complete coherent set with explicit JSX supplied by one module/source (including `default`). */
function completeSourceSet(roles: RoleCandidates): SteamGlobals | undefined {
  if (
    roles.react.length !== 1 ||
    roles.portal.length !== 1 ||
    roles.client.length !== 1 ||
    roles.jsx.length !== 1
  ) {
    return undefined;
  }
  const react = roles.react[0];
  const portal = roles.portal[0];
  const client = roles.client[0];
  const jsx = roles.jsx[0];
  if (!react || !portal || !client || !jsx) return undefined;
  return assembleGlobals(react, portal, client, jsx);
}

/**
 * Selects a coherent React, ReactDOM and JSX runtime set from module exports.
 *
 * Coherence is structural only (public contract exports and JSX Fragment identity); React internals
 * are never inspected. A complete coherent module/source set wins. Otherwise the selection requires
 * one unambiguous complete combination across sources: unique React, a coherent DOM/client pair
 * (preferring one module/source that provides both), and at most one coherent JSX runtime. Multiple
 * complete coherent sets are rejected instead of guessing.
 */
export function selectSteamGlobals(modules: Iterable<unknown>): SteamGlobals | undefined {
  const sources: RoleCandidates[] = [];
  try {
    for (const value of modules) {
      try {
        sources.push(collectSourceRoles(value));
      } catch {
        // A lazy export can throw before its own chunk has initialized.
      }
    }
  } catch {
    return undefined;
  }

  // 1. Prefer a complete coherent set supplied by a single module/source.
  const completeSourceRoles: RoleCandidates[] = [];
  const completeSources: SteamGlobals[] = [];
  for (const roles of sources) {
    const selected = completeSourceSet(roles);
    if (!selected) continue;
    const duplicate = completeSourceRoles.some(
      (existing) =>
        existing.react[0] === roles.react[0] &&
        existing.portal[0] === roles.portal[0] &&
        existing.client[0] === roles.client[0] &&
        existing.jsx[0] === roles.jsx[0],
    );
    if (duplicate) continue;
    completeSourceRoles.push(roles);
    completeSources.push(selected);
  }
  if (completeSources.length > 1) return undefined;
  const completeSource = completeSources[0];
  if (completeSource) return completeSource;

  // 2. Prefer a coherent React+ReactDOM set supplied by one module/source.
  const completeReactDomSources: RoleCandidates[] = [];
  for (const roles of sources) {
    if (roles.react.length !== 1 || roles.portal.length !== 1 || roles.client.length !== 1) {
      continue;
    }
    const duplicate = completeReactDomSources.some(
      (existing) =>
        existing.react[0] === roles.react[0] &&
        existing.portal[0] === roles.portal[0] &&
        existing.client[0] === roles.client[0],
    );
    if (!duplicate) completeReactDomSources.push(roles);
  }
  if (completeReactDomSources.length > 1) return undefined;

  const jsxCandidates: ModuleExports[] = [];
  for (const roles of sources) {
    for (const item of roles.jsx) addUnique(jsxCandidates, item);
  }

  let react: ModuleExports | undefined;
  let portal: ModuleExports | undefined;
  let client: ModuleExports | undefined;
  const completeReactDom = completeReactDomSources[0];
  if (completeReactDom) {
    react = completeReactDom.react[0];
    portal = completeReactDom.portal[0];
    client = completeReactDom.client[0];
  } else {
    // 3. Otherwise require one unambiguous React, DOM and client combination across sources.
    const reactCandidates: ModuleExports[] = [];
    const portalCandidates: ModuleExports[] = [];
    const clientCandidates: ModuleExports[] = [];
    for (const roles of sources) {
      for (const item of roles.react) addUnique(reactCandidates, item);
      for (const item of roles.portal) addUnique(portalCandidates, item);
      for (const item of roles.client) addUnique(clientCandidates, item);
    }
    if (reactCandidates.length !== 1) return undefined;
    react = reactCandidates[0];

    // Prefer a single module/source that supplies both DOM and client exports coherently.
    const completeDomPairs: Array<{ portal: ModuleExports; client: ModuleExports }> = [];
    for (const roles of sources) {
      if (roles.portal.length !== 1 || roles.client.length !== 1) continue;
      const portalItem = roles.portal[0];
      const clientItem = roles.client[0];
      if (!portalItem || !clientItem) continue;
      if (
        !completeDomPairs.some((pair) => pair.portal === portalItem && pair.client === clientItem)
      ) {
        completeDomPairs.push({ portal: portalItem, client: clientItem });
      }
    }
    if (completeDomPairs.length > 1) return undefined;
    const completeDom = completeDomPairs[0];
    if (completeDom) {
      portal = completeDom.portal;
      client = completeDom.client;
    } else {
      if (portalCandidates.length !== 1 || clientCandidates.length !== 1) return undefined;
      portal = portalCandidates[0];
      client = clientCandidates[0];
    }
  }
  if (!react || !portal || !client) return undefined;

  // 4. Require either one coherent JSX candidate or synthesize the fallback from React.
  if (jsxCandidates.length === 0) {
    return assembleGlobals(react, portal, client, undefined);
  }
  const coherentSets: SteamGlobals[] = [];
  for (const jsxCandidate of jsxCandidates) {
    const selected = assembleGlobals(react, portal, client, jsxCandidate);
    if (selected && !coherentSets.some((existing) => sameSteamGlobals(existing, selected))) {
      coherentSets.push(selected);
    }
  }
  return coherentSets.length === 1 ? coherentSets[0] : undefined;
}

const RUNTIME_SIGNATURES = [
  ['react.transitional.element', 'PureComponent', 'useLayoutEffect', 'createElement'],
  ['react.portal', 'flushSync', 'createPortal'],
  ['react.transitional.element', 'react.portal', 'createRoot', 'useLayoutEffect'],
] as const;

// Steam React 19 can hide `require.c` behind a factory table. Only execute a factory when its
// source signature identifies exactly one runtime candidate for that signature; ambiguous or
// unrelated application modules are never executed.
function hiddenRuntimeModules(require: WebpackRequire): unknown[] {
  if (typeof require !== 'function') return [];
  let factories: unknown;
  try {
    factories = require.m;
  } catch {
    return [];
  }
  if (factories === null || typeof factories !== 'object') return [];
  let entries: Array<[string, unknown]>;
  try {
    entries = Object.entries(factories).slice(0, MAX_MODULE_SCAN);
  } catch {
    return [];
  }
  const candidates = RUNTIME_SIGNATURES.map(() => new Set<string>());
  for (const [id, factory] of entries) {
    if (typeof factory !== 'function') continue;
    let source: string;
    try {
      source = Function.prototype.toString.call(factory);
    } catch {
      continue;
    }
    RUNTIME_SIGNATURES.forEach((terms, index) => {
      if (terms.every((term) => source.includes(term))) candidates[index]?.add(id);
    });
  }
  const modules: unknown[] = [];
  const loaded = new Set<string>();
  for (const ids of candidates) {
    if (ids.size !== 1) continue;
    for (const id of ids) {
      if (loaded.has(id)) continue;
      loaded.add(id);
      try {
        modules.push(require(id));
      } catch {
        // An incomplete chunk may throw while its dependencies are still loading.
      }
    }
  }
  return modules;
}

// Reads already-initialized `exports` descriptors from the bounded cache when Steam exposes it.
function runtimeModules(require: WebpackRequire): { modules: unknown[]; hasCache: boolean } {
  let cache: unknown;
  try {
    cache = require.c;
  } catch {
    return { modules: hiddenRuntimeModules(require), hasCache: false };
  }
  if (cache === null || typeof cache !== 'object') {
    return { modules: hiddenRuntimeModules(require), hasCache: false };
  }
  let keys: string[];
  try {
    keys = Object.keys(cache).slice(0, MAX_MODULE_SCAN);
  } catch {
    return { modules: [], hasCache: true };
  }
  const modules: unknown[] = [];
  for (const key of keys) {
    const moduleDescriptor = snapshotPropertyDescriptor(cache, key);
    if (!moduleDescriptor || !('value' in moduleDescriptor)) continue;
    const module = asExports(moduleDescriptor.value);
    if (!module) continue;
    const exportsDescriptor = snapshotPropertyDescriptor(module, 'exports');
    if (!exportsDescriptor) continue;
    if ('value' in exportsDescriptor) {
      if (exportsDescriptor.value !== undefined) modules.push(exportsDescriptor.value);
    } else if (typeof exportsDescriptor.get === 'function') {
      try {
        const exportsValue = exportsDescriptor.get.call(module);
        if (exportsValue !== undefined) modules.push(exportsValue);
      } catch {
        // A lazy module whose getter still depends on an uninitialized chunk.
      }
    }
  }
  return { modules, hasCache: true };
}

const runtimes = new WeakMap<unknown[], WebpackRequire>();
function findWebpackRequire(scope: GlobalScope): WebpackRequire | undefined {
  const chunks = safeReadProperty(scope, 'webpackChunksteamui');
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
  /** Restores globals published by this call if the attempt is abandoned before index loads. */
  rollback?: () => void;
}

/** Receives the globals published by the bridge so a loader can own their whole lifecycle. */
export interface SteamGlobalsPublisher {
  publish(key: string, value: unknown): boolean;
  restoreKey(key: string): boolean;
}

function sameGlobalValue(scope: object, key: string, value: unknown): boolean {
  const descriptor = snapshotPropertyDescriptor(scope, key);
  return Boolean(descriptor && 'value' in descriptor && descriptor.value === value);
}

function installSelectedGlobals(
  scope: GlobalScope,
  strategy: BootstrapStrategy,
  selected: SteamGlobals,
  canWrite?: () => boolean,
  publisher?: SteamGlobalsPublisher,
): SteamGlobalsInstallResult {
  if (canWrite && !canWrite()) {
    return { ok: false, strategy, reason: 'context_changed' };
  }
  const validation = validateSteamGlobals(selected);
  if (!validation.ok) {
    return { ok: false, strategy, reason: validation.reason ?? 'react_contract_incompatible' };
  }
  const values: Array<[string, Record<string, unknown>]> = [
    ['SP_REACT', selected.react],
    ['SP_REACTDOM', selected.reactDom],
    ['SP_JSX', selected.jsx],
  ];
  if (!publisher) {
    const transaction = new PropertyTransaction(scope, { canWrite });
    for (const [key, value] of values) {
      if (sameGlobalValue(scope, key, value)) continue;
      if (!transaction.publish(key, value)) {
        transaction.restore();
        return {
          ok: false,
          strategy,
          reason: canWrite && !canWrite() ? 'context_changed' : 'react_globals_not_writable',
        };
      }
    }
    return { ok: true, strategy, rollback: () => transaction.restore() };
  }

  const published: string[] = [];
  for (const [key, value] of values) {
    // Borrowed Steam globals are never republished, so restoring the loader leaves them untouched.
    if (sameGlobalValue(scope, key, value)) continue;
    if (canWrite && !canWrite()) {
      for (const publishedKey of published.reverse()) publisher.restoreKey(publishedKey);
      return { ok: false, strategy, reason: 'context_changed' };
    }
    if (!publisher.publish(key, value)) {
      for (const publishedKey of published.reverse()) publisher.restoreKey(publishedKey);
      return {
        ok: false,
        strategy,
        reason: canWrite && !canWrite() ? 'context_changed' : 'react_globals_not_writable',
      };
    }
    published.push(key);
  }
  let restored = false;
  return {
    ok: true,
    strategy,
    rollback: () => {
      if (restored) return;
      restored = true;
      for (const publishedKey of published.reverse()) {
        try {
          publisher.restoreKey(publishedKey);
        } catch {
          // A restricted global must not make rollback throw.
        }
      }
    },
  };
}

/**
 * Returns the already installed Steam globals only when all three form one complete coherent set.
 * Partial or historical globals are never mixed into a selected module set.
 */
function completeExistingGlobals(scope: GlobalScope): SteamGlobals | undefined {
  const react = asExports(safeReadProperty(scope, 'SP_REACT'));
  const reactDom = asExports(safeReadProperty(scope, 'SP_REACTDOM'));
  const jsx = asExports(safeReadProperty(scope, 'SP_JSX'));
  if (!react || !reactDom || !jsx) return undefined;
  if (!hasRequiredExports('react', react) || !hasRequiredExports('react-dom', reactDom)) {
    return undefined;
  }
  const candidate = { react, reactDom, jsx };
  return validateSteamGlobals(candidate).ok ? candidate : undefined;
}

/**
 * Integrates preinstalled Steam globals or a selected runtime, preserving valid preexisting
 * globals and validating the React/JSX contract before any write.
 */
function selectGlobalsForScope(scope: GlobalScope): SteamGlobals | undefined {
  const complete = completeExistingGlobals(scope);
  if (complete) return complete;
  const react = asExports(safeReadProperty(scope, 'SP_REACT'));
  const reactDom = asExports(safeReadProperty(scope, 'SP_REACTDOM'));
  if (!react || !reactDom) return undefined;
  if (!hasRequiredExports('react', react) || !hasRequiredExports('react-dom', reactDom)) {
    return undefined;
  }
  const existingJsx = asExports(safeReadProperty(scope, 'SP_JSX'));
  let jsx: ModuleExports | undefined;
  if (existingJsx) {
    jsx = coherentJsxRuntime(existingJsx, react);
    if (!jsx) return undefined;
  } else {
    jsx = createJsxFallback(react);
  }
  return { react, reactDom, jsx };
}

function selectFromSelected(scope: GlobalScope, selected: SteamGlobals): SteamGlobals {
  // Preserve complete valid preexisting globals as one set; never mix partial historical globals
  // with DOM/client from an unrelated selected module set.
  return completeExistingGlobals(scope) ?? selected;
}

/**
 * Installs Steam globals and reports the detected strategy. The plain [`installSteamGlobals`]
 * wrapper keeps the original boolean contract for callers that only need success/failure.
 */
export function installSteamGlobalsDetailed(
  scope: GlobalScope = globalThis as GlobalScope,
  canWrite?: () => boolean,
  publisher?: SteamGlobalsPublisher,
): SteamGlobalsInstallResult {
  let strategy: BootstrapStrategy;
  try {
    strategy = selectBootstrapStrategy(detectSteamEnvironment(scope));
  } catch {
    return {
      ok: false,
      strategy: 'unknown',
      reason: 'the Steam environment could not be inspected',
    };
  }
  if (strategy === 'globals') {
    const selected = selectGlobalsForScope(scope);
    if (selected) {
      return installSelectedGlobals(scope, strategy, selected, canWrite, publisher);
    }
    return {
      ok: false,
      strategy,
      reason: 'React globals do not satisfy the ZeroDeck React contract',
    };
  }
  if (strategy === 'webpack') {
    const require = findWebpackRequire(scope);
    if (!require) return { ok: false, strategy, reason: 'webpack_require_unavailable' };
    const { modules, hasCache } = runtimeModules(require);
    const selected = selectSteamGlobals(modules);
    if (selected) {
      return installSelectedGlobals(
        scope,
        strategy,
        selectFromSelected(scope, selected),
        canWrite,
        publisher,
      );
    }
    return {
      ok: false,
      strategy,
      reason: modules.length
        ? 'runtime_incompatible'
        : hasCache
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
  /** Cancels discovery and prevents any late publication. */
  signal?: AbortSignal;
  /** Additional stale-attempt guard checked before every await continuation and publish. */
  isCurrent?: () => boolean;
  /** Ownership transaction that receives published globals instead of a private transaction. */
  publisher?: SteamGlobalsPublisher;
}

const DEFAULT_ESM_BUDGET_MS = 5_000;
const MAX_ESM_LIMIT = 5_000;

class EsmDiscoveryError extends Error {
  readonly kind: 'timeout' | 'cancelled';
  constructor(kind: 'timeout' | 'cancelled', message: string) {
    super(message);
    this.name = kind === 'timeout' ? 'TimeoutError' : 'AbortError';
    this.kind = kind;
  }
}

function isStopped(deps: EsmBridgeDeps): boolean {
  if (deps.signal?.aborted) return true;
  if (deps.isCurrent && !deps.isCurrent()) return true;
  return false;
}

/** Rejects when `promise` times out or the attempt is cancelled, distinguishing both cases. */
function withTimeout<T>(
  promise: Promise<T>,
  milliseconds: number,
  signal?: AbortSignal,
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cleanup = (): void => {
      if (timer !== undefined) clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
    };
    const onAbort = (): void => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new EsmDiscoveryError('cancelled', 'Steam module import cancelled'));
    };
    if (signal?.aborted) {
      onAbort();
      return;
    }
    timer = setTimeout(
      () => {
        if (settled) return;
        settled = true;
        cleanup();
        reject(new EsmDiscoveryError('timeout', 'Steam module import timed out'));
      },
      Math.max(0, milliseconds),
    );
    signal?.addEventListener('abort', onAbort, { once: true });
    Promise.resolve(promise).then(
      (value) => {
        if (settled) return;
        settled = true;
        cleanup();
        resolve(value);
      },
      (error: unknown) => {
        if (settled) return;
        settled = true;
        cleanup();
        reject(error);
      },
    );
  });
}

function delay(milliseconds: number, signal?: AbortSignal): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cleanup = (): void => {
      if (timer !== undefined) clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
    };
    const onAbort = (): void => {
      cleanup();
      reject(new EsmDiscoveryError('cancelled', 'Steam module discovery cancelled'));
    };
    if (signal?.aborted) {
      reject(new EsmDiscoveryError('cancelled', 'Steam module discovery cancelled'));
      return;
    }
    timer = setTimeout(() => {
      cleanup();
      resolve();
    }, milliseconds);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

function httpUrl(value: unknown): URL | undefined {
  if (typeof value !== 'string' || value.length === 0) return undefined;
  try {
    const url = new URL(value);
    return url.protocol === 'http:' || url.protocol === 'https:' ? url : undefined;
  } catch {
    return undefined;
  }
}

function trustedPageContext(
  scope: GlobalScope,
  document: Pick<Document, 'querySelectorAll'>,
): { baseHref?: string; origins: Set<string> } {
  const origins = new Set<string>();
  let pageHref: string | undefined;
  // Trusted origins come only from actual page locations. `document.baseURI` can be redirected by
  // a <base href> element and therefore must never contribute a trusted origin.
  const candidates: unknown[] = [];
  const scopeLocation = safeReadProperty(scope, 'location');
  candidates.push(safeReadProperty(scopeLocation, 'href'));
  const documentLocation = safeReadProperty(document, 'location');
  candidates.push(safeReadProperty(documentLocation, 'href'));
  candidates.push(safeReadProperty(document, 'URL'));
  const defaultView = safeReadProperty(document, 'defaultView');
  const viewLocation = safeReadProperty(defaultView, 'location');
  candidates.push(safeReadProperty(viewLocation, 'href'));
  for (const candidate of candidates) {
    const url = httpUrl(candidate);
    if (!url) continue;
    pageHref ??= url.href;
    origins.add(url.origin);
  }
  // Resolve relative script URLs against `document.baseURI` when it is a valid absolute URL, using
  // the actual page location only as fallback. Final URLs are still checked against `origins`.
  let baseHref = pageHref;
  const documentBase = safeReadProperty(document, 'baseURI');
  if (typeof documentBase === 'string' && documentBase.trim().length > 0) {
    try {
      baseHref = new URL(documentBase).href;
    } catch {
      // An invalid document baseURI cannot expand trust; keep the actual page location fallback.
    }
  }
  return { ...(baseHref !== undefined ? { baseHref } : {}), origins };
}

function readScriptSource(element: unknown): string | undefined {
  try {
    const getAttribute = safeReadProperty(element, 'getAttribute');
    if (typeof getAttribute !== 'function') return undefined;
    const value = (getAttribute as (name: string) => unknown).call(element, 'src');
    if (typeof value !== 'string') return undefined;
    const trimmed = value.trim();
    return trimmed.length > 0 ? trimmed : undefined;
  } catch {
    return undefined;
  }
}

interface TrustedModuleSources {
  sources: string[];
  rejected: number;
  hadScripts: boolean;
}

/**
 * Resolves and deduplicates Steam module scripts under the document/context trust policy before
 * any dynamic import. Only HTTP(S) URLs on a trusted page origin are eligible.
 */
function trustedModuleSources(
  scope: GlobalScope,
  document: Pick<Document, 'querySelectorAll'>,
  limit: number,
): TrustedModuleSources | { error: string } {
  const { baseHref, origins } = trustedPageContext(scope, document);
  if (!baseHref || origins.size === 0) {
    return { error: 'the page exposes no trusted origin for Steam module scripts' };
  }
  let elements: unknown[];
  try {
    const querySelectorAll = safeReadProperty(document, 'querySelectorAll');
    if (typeof querySelectorAll !== 'function') {
      return { error: 'the page exposes no document to resolve Steam module scripts from' };
    }
    elements = Array.from(
      (querySelectorAll as (selector: string) => ArrayLike<unknown>).call(
        document,
        'script[type="module"][src]',
      ),
    );
  } catch {
    return { error: 'the page module scripts could not be inspected' };
  }
  if (elements.length === 0) {
    return { sources: [], rejected: 0, hadScripts: false };
  }
  const seen = new Set<string>();
  const sources: string[] = [];
  let rejected = 0;
  for (const element of elements) {
    if (sources.length >= limit) break;
    const src = readScriptSource(element);
    if (!src) continue;
    let url: URL;
    try {
      url = new URL(src, baseHref);
    } catch {
      rejected += 1;
      continue;
    }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') {
      rejected += 1;
      continue;
    }
    if (!origins.has(url.origin)) {
      rejected += 1;
      continue;
    }
    const normalized = url.href;
    if (seen.has(normalized)) continue;
    seen.add(normalized);
    sources.push(normalized);
  }
  return { sources, rejected, hadScripts: true };
}

/** Imports Steam's module scripts and adopts the first set that exposes React, ReactDOM and JSX. */
export async function installSteamGlobalsFromEsm(
  scope: GlobalScope = globalThis as GlobalScope,
  deps: EsmBridgeDeps = {},
): Promise<SteamGlobalsInstallResult> {
  const document = deps.document ?? (safeReadProperty(scope, 'document') as Document | undefined);
  const rawLimit = deps.limit ?? 8;
  const limit = Number.isFinite(rawLimit)
    ? Math.max(0, Math.min(Math.floor(rawLimit), MAX_ESM_LIMIT))
    : 8;
  if (!document || typeof safeReadProperty(document, 'querySelectorAll') !== 'function') {
    return {
      ok: false,
      strategy: 'esm',
      reason: 'the page exposes no document to resolve Steam module scripts from',
    };
  }
  if (isStopped(deps)) {
    return {
      ok: false,
      strategy: 'esm',
      reason: 'Steam module discovery was cancelled',
    };
  }

  const resolved = trustedModuleSources(scope, document, limit);
  if ('error' in resolved) {
    return { ok: false, strategy: 'esm', reason: resolved.error };
  }
  if (resolved.sources.length === 0) {
    return {
      ok: false,
      strategy: 'esm',
      reason: resolved.hadScripts
        ? 'Steam module scripts were rejected by the page origin/scheme trust policy'
        : 'Steam exposed an ES module library but no module script could be resolved',
    };
  }

  const importModule =
    deps.importModule ??
    ((url: string) => import(/* @vite-ignore */ url) as Promise<Record<string, unknown>>);

  const modules: unknown[] = [];
  let budget = deps.budgetMs ?? DEFAULT_ESM_BUDGET_MS;
  let timedOut = false;
  let cancelled = false;
  for (const url of resolved.sources) {
    if (isStopped(deps)) {
      cancelled = true;
      break;
    }
    if (budget <= 0) {
      timedOut = true;
      break;
    }
    const started = Date.now();
    try {
      const namespace = await withTimeout(importModule(url), budget, deps.signal);
      if (isStopped(deps)) {
        cancelled = true;
        break;
      }
      modules.push(namespace);
      const defaultValue = safeReadProperty(namespace, 'default');
      if (defaultValue !== undefined) modules.push(defaultValue);
    } catch (err: unknown) {
      const discovery = err instanceof EsmDiscoveryError ? err : undefined;
      if (discovery?.kind === 'cancelled') {
        cancelled = true;
        break;
      }
      if (discovery?.kind === 'timeout') timedOut = true;
      // A Steam asset may be a worker, a chunk without exports or a stalled request; the remaining
      // budget still lets the next script run.
    } finally {
      budget -= Date.now() - started;
    }
  }
  if (cancelled || isStopped(deps)) {
    return { ok: false, strategy: 'esm', reason: 'Steam module discovery was cancelled' };
  }

  const selected = selectSteamGlobals(modules);
  if (!selected) {
    return {
      ok: false,
      strategy: 'esm',
      reason: timedOut
        ? `Steam module import timed out after resolving ${resolved.sources.length} module scripts without a React runtime`
        : `resolved ${resolved.sources.length} Steam module scripts without a React runtime`,
    };
  }
  return installSelectedGlobals(
    scope,
    'esm',
    selectFromSelected(scope, selected),
    deps.isCurrent ? () => !isStopped(deps) : undefined,
    deps.publisher,
  );
}

/**
 * Resolves Steam globals immediately when ready and retries a late Webpack runtime,
 * while a native ES module client imports Steam's own module scripts and adopts their runtime. The
 * bridge never loads React from a third party and never executes Webpack factories during
 * discovery.
 */
export async function installSteamGlobalsWithEsm(
  scope: GlobalScope = globalThis as GlobalScope,
  deps: EsmBridgeDeps = {},
): Promise<SteamGlobalsInstallResult> {
  const canWrite = deps.isCurrent ? () => !isStopped(deps) : undefined;
  let environment: ReturnType<typeof detectSteamEnvironment>;
  let strategy: BootstrapStrategy;
  try {
    environment = detectSteamEnvironment(scope);
    strategy = selectBootstrapStrategy(environment);
  } catch {
    return {
      ok: false,
      strategy: 'unknown',
      reason: 'the Steam environment could not be inspected',
    };
  }
  if (strategy === 'globals' || strategy === 'webpack') {
    if (isStopped(deps)) {
      return { ok: false, strategy, reason: 'context_changed' };
    }
    const chunks = safeReadProperty(scope, 'webpackChunksteamui');
    let direct = installSteamGlobalsDetailed(scope, canWrite, deps.publisher);
    for (const wait of [150, 450, 1000]) {
      if (direct.ok || direct.strategy !== 'webpack') break;
      try {
        await delay(wait, deps.signal);
      } catch {
        return { ok: false, strategy, reason: 'context_changed' };
      }
      if (isStopped(deps)) return { ok: false, strategy, reason: 'context_changed' };
      if (chunks !== safeReadProperty(scope, 'webpackChunksteamui'))
        return { ok: false, strategy, reason: 'context_changed' };
      direct = installSteamGlobalsDetailed(scope, canWrite, deps.publisher);
    }
    if (direct.ok || !environment.hasEsmLibrary) return direct;
    return installSteamGlobalsFromEsm(scope, deps);
  }
  if (strategy === 'esm') return installSteamGlobalsFromEsm(scope, deps);
  return installSteamGlobalsDetailed(scope, canWrite, deps.publisher);
}

/** Installs Steam globals from the page's module cache. Returns false when React is unavailable. */
export function installSteamGlobals(scope: GlobalScope = globalThis as GlobalScope): boolean {
  return installSteamGlobalsDetailed(scope).ok;
}
