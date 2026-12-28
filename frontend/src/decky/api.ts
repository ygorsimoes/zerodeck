/**
 * Clean-room `@decky/api` connectivity layer for plugin bundles.
 *
 * Builds the stable per-plugin facade passed to `connect(version, pluginName)` and to legacy IIFE
 * bundles. Mutating calls, listeners and pickers are scoped to one plugin activation so unloading
 * releases them; APIs this runtime does not implement fail explicitly.
 */

import type { ComponentType, ReactNode } from 'react';
import {
  bindPickerRequestOwner,
  FILE_SELECTION,
  type FilePickerRequest,
  type FilePickerResult,
  FOLDER_SELECTION,
  runWithPickerOwner,
} from '../qam/file-picker.ts';
import { surfaceDocument } from '../qam/surface-context.ts';
import { useQuickAccessVisible } from './visibility.ts';

/** Minimal router surface the loader API needs; tests inject a fake. */
export interface RouterLike {
  call<Args extends unknown[] = [], Return = unknown>(
    route: string,
    ...args: Args
  ): Promise<Return>;
  addEventListener(event: string, listener: (...args: unknown[]) => unknown): unknown;
  removeEventListener(event: string, listener: (...args: unknown[]) => unknown): void;
}

/** Host dependencies injected into the loader API for one plugin activation. */
export interface LoaderApiOptions {
  /** Daemon origin used for the fetch proxy and external resource URLs. */
  origin: string;
  /** Returns the current ephemeral auth token, if the daemon handed one out. */
  getToken: () => string | undefined;
  /** Opens the clean-room picker; injected by the page entry and by tests. */
  openPicker?: (request: FilePickerRequest) => Promise<FilePickerResult>;
  /** Plugin activation that owns picker dialogs opened through this API. */
  pickerOwner?: object;
}

/** Toast payload accepted by `toaster.toast`; extra plugin keys are preserved. */
export interface ToastData {
  title?: ReactNode;
  body?: ReactNode;
  subtext?: ReactNode;
  icon?: ReactNode;
  logo?: ReactNode;
  duration?: number;
  [key: string]: unknown;
}

/** Handle for one active toast; dismissing it removes only that toast. */
export interface ToastNotification {
  data: ToastData;
  dismiss: () => void;
}

/**
 * Decky's router hook surface. This clean-room runtime does not patch Steam's router: `add*`
 * methods throw `UnsupportedFeatureError`, `remove*` methods are no-ops, and `waitForUnlock`
 * resolves immediately.
 */
export interface RouterHook {
  addRoute(path: string, component: ComponentType<never>): void;
  addPatch<T>(path: string, patch: T): T;
  addGlobalComponent(name: string, component: ComponentType<never>): void;
  removeRoute(path: string): void;
  removePatch<T>(path: string, patch: T): void;
  removeGlobalComponent(name: string): void;
  waitForUnlock(): Promise<void>;
}

/** Public `@decky/api` surface exposed to a plugin module. */
export interface DeckyApi {
  _version: number;
  call<Args extends unknown[] = [], Return = void>(route: string, ...args: Args): Promise<Return>;
  callable<Args extends unknown[] = [], Return = void>(
    route: string,
  ): (...args: Args) => Promise<Return>;
  addEventListener(event: string, listener: (...args: unknown[]) => unknown): unknown;
  removeEventListener(event: string, listener: (...args: unknown[]) => unknown): void;
  routerHook: RouterHook;
  toaster: { toast(toast: ToastData): ToastNotification };
  openFilePicker(
    select: number,
    startPath: string,
    includeFiles?: boolean,
    includeFolders?: boolean,
    filter?: RegExp | ((file: unknown) => boolean),
    extensions?: string[],
    showHiddenFiles?: boolean,
    allowAllFiles?: boolean,
    max?: number,
  ): Promise<FilePickerResult>;
  executeInTab(
    tab: string,
    runAsync: boolean,
    code: string,
  ): Promise<{ success: boolean; result: unknown }>;
  injectCssIntoTab(tab: string, style: string): string;
  removeCssFromTab(tab: string, cssId: string): void;
  fetchNoCors(
    input: string,
    init?: RequestInit & { excludedHeaders?: string[] },
  ): Promise<Response>;
  getExternalResourceURL(url: string): string;
  useQuickAccessVisible: typeof useQuickAccessVisible;
}

/** Raised for a loader API that exists in Decky but is not implemented by the clean-room runtime. */
export class UnsupportedFeatureError extends Error {
  readonly feature: string;

  constructor(feature: string) {
    super(`[ZeroDeck] ${feature} is not available in this loader build`);
    this.name = 'UnsupportedFeatureError';
    this.feature = feature;
  }
}

/** Raised when a plugin calls into an API surface after its activation was unloaded or disposed. */
export class PluginUnavailableError extends Error {
  readonly pluginName: string;

  constructor(pluginName: string) {
    super(`[ZeroDeck] plugin "${pluginName}" is not loaded`);
    this.name = 'PluginUnavailableError';
    this.pluginName = pluginName;
  }
}

interface ToastStore {
  toasts: ToastNotification[];
  listeners: Set<(toasts: ToastNotification[]) => void>;
}

const toastStores = new Map<string, ToastStore>();
const cssIds = new Map<string, number>();

function toastStore(pluginName: string): ToastStore {
  let store = toastStores.get(pluginName);
  if (!store) {
    store = { toasts: [], listeners: new Set() };
    toastStores.set(pluginName, store);
  }
  return store;
}

/** Snapshot used by the Quick Access Menu toast host. */
export function getToasts(pluginName: string): ToastNotification[] {
  return [...toastStore(pluginName).toasts];
}

/** Subscribes the Quick Access Menu toast host to one plugin's toasts. */
export function subscribeToasts(
  pluginName: string,
  listener: (toasts: ToastNotification[]) => void,
): () => void {
  const store = toastStore(pluginName);
  store.listeners.add(listener);
  return () => {
    store.listeners.delete(listener);
  };
}

function notifyToasts(pluginName: string): void {
  const store = toastStore(pluginName);
  const snapshot = [...store.toasts];
  for (const listener of store.listeners) {
    listener(snapshot);
  }
}

function createToaster(pluginName: string): DeckyApi['toaster'] {
  return {
    toast(data) {
      const store = toastStore(pluginName);
      const notification: ToastNotification = {
        data,
        dismiss: () => {
          store.toasts = store.toasts.filter((toast) => toast !== notification);
          notifyToasts(pluginName);
        },
      };
      store.toasts.push(notification);
      notifyToasts(pluginName);
      return notification;
    },
  };
}

function createRouterHook(pluginName: string): RouterHook {
  const unavailable = (method: string): never => {
    throw new UnsupportedFeatureError(`routerHook.${method} for plugin ${pluginName}`);
  };
  return {
    addRoute(path, component) {
      void path;
      void component;
      unavailable('addRoute');
    },
    addPatch(path, patch) {
      void path;
      void patch;
      return unavailable('addPatch');
    },
    addGlobalComponent(name, component) {
      void name;
      void component;
      unavailable('addGlobalComponent');
    },
    removeRoute(path) {
      void path;
    },
    removePatch(path, patch) {
      void path;
      void patch;
    },
    removeGlobalComponent(name) {
      void name;
    },
    async waitForUnlock() {
      // The clean-room loader does not patch Steam's router, so nothing can be locked there.
    },
  };
}

function evaluateInTab(runAsync: boolean, code: string): Promise<unknown> {
  void runAsync;
  try {
    // The plugin already runs in Steam's page; this is the same trust boundary as Decky's API.
    const fn = new Function(code) as () => unknown;
    return Promise.resolve(fn());
  } catch (err: unknown) {
    return Promise.reject(err);
  }
}

function injectCss(pluginName: string, style: string): string {
  const next = cssIds.get(pluginName) ?? 0;
  cssIds.set(pluginName, next + 1);
  const id = `zerodeck-css-${pluginName}-${next}`;
  const document = surfaceDocument();
  const element = document.createElement('style');
  element.id = id;
  element.textContent = style;
  document.head.appendChild(element);
  return id;
}

function removeCss(id: string): void {
  surfaceDocument().getElementById(id)?.remove();
}

function externalResourceUrl(url: string, options: LoaderApiOptions): string {
  const token = options.getToken() ?? '';
  return `${options.origin}/fetch?auth=${encodeURIComponent(token)}&fetch_url=${encodeURIComponent(url)}`;
}

function fetchNoCors(
  input: string,
  init: (RequestInit & { excludedHeaders?: string[] }) | undefined,
  options: LoaderApiOptions,
): Promise<Response> {
  const { headers: rawHeaders = {}, excludedHeaders, ...rest } = init ?? {};
  const headers = new Headers(rawHeaders);
  for (const [name, value] of Object.entries(rawHeaders as Record<string, string>)) {
    headers.delete(name);
    headers.set(`X-Decky-Header-${name}`, value);
  }
  if (excludedHeaders && excludedHeaders.length > 0) {
    headers.set('X-Decky-Fetch-Excluded-Headers', excludedHeaders.join(', '));
  }
  return fetch(externalResourceUrl(input, options), {
    ...rest,
    credentials: 'include',
    headers,
  });
}

/** Maps the public positional `openFilePicker` arguments to one request. */
function pickerRequest(
  select: number,
  startPath: string,
  includeFiles?: boolean,
  includeFolders?: boolean,
  filter?: RegExp | ((file: unknown) => boolean),
  extensions?: string[],
  showHiddenFiles?: boolean,
  allowAllFiles?: boolean,
  max?: number,
): FilePickerRequest {
  return {
    select: select === FOLDER_SELECTION ? FOLDER_SELECTION : FILE_SELECTION,
    startPath: startPath ?? '',
    includeFiles,
    includeFolders,
    filter: filter as FilePickerRequest['filter'],
    extensions,
    showHiddenFiles,
    allowAllFiles,
    max,
  };
}

function openFilePickerWith(
  options: LoaderApiOptions,
  request: FilePickerRequest,
): Promise<FilePickerResult> {
  const openPicker = options.openPicker;
  if (!openPicker) {
    return Promise.reject(new UnsupportedFeatureError('openFilePicker'));
  }
  bindPickerRequestOwner(request, options.pickerOwner);
  if (options.pickerOwner) {
    return runWithPickerOwner(options.pickerOwner, () => openPicker(request));
  }
  return openPicker(request);
}

/**
 * Builds the API object returned to `@decky/api`'s `connect(version, pluginName)` call. The
 * returned `dispose` removes this plugin's WebSocket listener on unload.
 */
export function createLoaderApi(
  router: RouterLike,
  pluginName: string,
  options: LoaderApiOptions,
  requestedVersion = 2,
): { api: DeckyApi; dispose: () => void } {
  const listeners = new Map<string, Set<(...args: unknown[]) => unknown>>();
  const onPluginEvent = (payload: unknown) => {
    if (!payload || typeof payload !== 'object') return;
    const { plugin, event, args } = payload as {
      plugin?: string;
      event?: string;
      args?: unknown[];
    };
    if (plugin !== pluginName || !event) return;
    for (const listener of listeners.get(event) ?? []) {
      try {
        void Promise.resolve(listener(...(args ?? []))).catch((err: unknown) => {
          console.error(`[ZeroDeck] error in plugin event ${event}`, err);
        });
      } catch (err: unknown) {
        console.error(`[ZeroDeck] error in plugin event ${event}`, err);
      }
    }
  };
  router.addEventListener('loader/plugin_event', onPluginEvent);

  const api: DeckyApi = {
    _version: Math.min(requestedVersion, 2),
    call<Args extends unknown[] = [], Return = void>(
      route: string,
      ...args: Args
    ): Promise<Return> {
      return router.call<[string, string, ...Args], Return>(
        'loader/call_plugin_method',
        pluginName,
        route,
        ...args,
      );
    },
    callable:
      <Args extends unknown[] = [], Return = void>(route: string) =>
      (...args: Args): Promise<Return> =>
        router.call<[string, string, ...Args], Return>(
          'loader/call_plugin_method',
          pluginName,
          route,
          ...args,
        ),
    addEventListener(event, listener) {
      const set = listeners.get(event) ?? new Set();
      set.add(listener);
      listeners.set(event, set);
      return listener;
    },
    removeEventListener(event, listener) {
      listeners.get(event)?.delete(listener);
    },
    routerHook: createRouterHook(pluginName),
    toaster: createToaster(pluginName),
    openFilePicker: (
      select,
      startPath,
      includeFiles,
      includeFolders,
      filter,
      extensions,
      showHiddenFiles,
      allowAllFiles,
      max,
    ) =>
      openFilePickerWith(
        options,
        pickerRequest(
          select,
          startPath,
          includeFiles,
          includeFolders,
          filter as ((file: unknown) => boolean) | RegExp | undefined,
          extensions,
          showHiddenFiles,
          allowAllFiles,
          max,
        ),
      ),
    async executeInTab(tab, runAsync, code) {
      void tab;
      try {
        return { success: true, result: await evaluateInTab(runAsync, code) };
      } catch (err: unknown) {
        return { success: false, result: err instanceof Error ? err.message : String(err) };
      }
    },
    injectCssIntoTab(tab, style) {
      void tab;
      return injectCss(pluginName, style);
    },
    removeCssFromTab(tab, cssId) {
      void tab;
      removeCss(cssId);
    },
    fetchNoCors(input, init) {
      return fetchNoCors(input, init, options);
    },
    getExternalResourceURL(url) {
      return externalResourceUrl(url, options);
    },
    useQuickAccessVisible,
  };

  return {
    api,
    dispose: () => {
      router.removeEventListener('loader/plugin_event', onPluginEvent);
      listeners.clear();
    },
  };
}

/** API object passed to legacy IIFE plugin bundles. */
export interface LegacyPluginApi {
  routerHook: RouterHook;
  toaster: DeckyApi['toaster'];
  callPluginMethod(method: string, args?: Record<string, unknown>): Promise<unknown>;
  callServerMethod(method: string, args?: Record<string, unknown>): Promise<unknown>;
  openFilePicker(
    startPath?: string,
    includeFiles?: boolean,
    filter?: string | RegExp,
    extensions?: string[],
    showHidden?: boolean,
  ): Promise<FilePickerResult>;
  openFilePickerV2(
    startPath?: string,
    includeFiles?: boolean,
    filter?: string | RegExp,
    extensions?: string[],
    showHidden?: boolean,
  ): Promise<FilePickerResult>;
  fetchNoCors(input: string, init?: RequestInit): Promise<Response>;
  executeInTab(
    tab: string,
    runAsync: boolean,
    code: string,
  ): Promise<{ success: boolean; result: unknown }>;
  injectCssIntoTab(tab: string, style: string): string;
  removeCssFromTab(tab: string, cssId: string): void;
}

/**
 * Builds the compatibility API handed to legacy IIFE plugin bundles: plugin- and server-scoped
 * calls, pickers, tab helpers and CSS injection. Private or empty utility routes are rejected.
 */
export function createLegacyPluginApi(
  router: RouterLike,
  pluginName: string,
  options: LoaderApiOptions,
): LegacyPluginApi {
  return {
    routerHook: createRouterHook(pluginName),
    toaster: createToaster(pluginName),
    callPluginMethod(method, args = {}) {
      return router.call('loader/call_legacy_plugin_method', pluginName, method, args);
    },
    callServerMethod(method, args = {}) {
      const bare = method.startsWith('utilities/') ? method.slice('utilities/'.length) : method;
      if (!bare || bare.startsWith('_')) {
        return Promise.reject(
          new Error(`PermissionError: cannot call private or empty utility \`${method}\``),
        );
      }
      return router.call(`utilities/${bare}`, args);
    },
    openFilePicker(startPath, includeFiles, filter, extensions, showHidden) {
      return openFilePickerWith(
        options,
        pickerRequest(
          includeFiles === false ? FOLDER_SELECTION : FILE_SELECTION,
          startPath ?? '',
          includeFiles,
          true,
          filter instanceof RegExp ? filter : undefined,
          extensions,
          showHidden,
        ),
      );
    },
    openFilePickerV2(startPath, includeFiles, filter, extensions, showHidden) {
      return openFilePickerWith(
        options,
        pickerRequest(
          includeFiles === false ? FOLDER_SELECTION : FILE_SELECTION,
          startPath ?? '',
          includeFiles,
          true,
          filter instanceof RegExp ? filter : undefined,
          extensions,
          showHidden,
        ),
      );
    },
    fetchNoCors(input, init) {
      return fetchNoCors(input, init, options);
    },
    async executeInTab(tab, runAsync, code) {
      void tab;
      try {
        return { success: true, result: await evaluateInTab(runAsync, code) };
      } catch (err: unknown) {
        return { success: false, result: err instanceof Error ? err.message : String(err) };
      }
    },
    injectCssIntoTab(tab, style) {
      void tab;
      return injectCss(pluginName, style);
    },
    removeCssFromTab(tab, cssId) {
      void tab;
      removeCss(cssId);
    },
  };
}

interface DeckyApiConnection {
  connect(version: number, pluginName: string): DeckyApi;
}

declare global {
  interface Window {
    __DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit?: DeckyApiConnection;
  }
}

interface StableApiBinding {
  readonly connection: { api: DeckyApi; dispose: () => void };
}

interface StableApiActivation {
  readonly id: number;
  readonly pluginName: string;
  readonly pickerOwner?: object;
  binding: StableApiBinding | null;
  disposed: boolean;
}

interface StableApiState {
  pluginName: string;
  requestedVersion: number;
  /** Set once a module calls `connect`; cached reactivations then rebind the same facade. */
  usesDeckyApi: boolean;
  /** Loader activations own router bindings; a late connect after disposal must not create one. */
  managedByLoader: boolean;
  activation: StableApiActivation | null;
  api: DeckyApi;
}

/** Handle to one plugin activation's connection to the stable API facade. */
export interface DeckyApiActivation {
  /** Creates the underlying connection when a cached module did not evaluate `connect` again. */
  ensureBound(): void;
  /** Releases only this activation's router listener and picker ownership. */
  dispose(): void;
}

/** Bridges module evaluation to the stable per-plugin facade without leaking old listeners. */
type DeckyApiFactory = (
  version: number,
  pluginName: string,
) => { api: DeckyApi; dispose: () => void };

type LoaderGlobal = typeof globalThis & {
  __DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit?: DeckyApiConnection;
};

const pluginApiStates = new Map<string, StableApiState>();
let activeApiFactory: DeckyApiFactory | undefined;
let nextActivationId = 0;

function disposeActivationBinding(activation: StableApiActivation): void {
  const binding = activation.binding;
  if (!binding) return;
  activation.binding = null;
  binding.connection.dispose();
}

function unavailable(pluginName: string): Promise<never> {
  return Promise.reject(new PluginUnavailableError(pluginName));
}

/**
 * Stable facade returned to a plugin module. The module may capture it during evaluation once;
 * each activation points it at a fresh listener map and the current router via `activation`.
 */
function createStableApiFacade(state: StableApiState): DeckyApi {
  const methods = new Map<PropertyKey, (...args: never[]) => unknown>();
  return new Proxy({} as DeckyApi, {
    get(_target, property) {
      const activation = state.activation;
      const api = activation?.binding?.connection.api;
      if (property === '_version') {
        return api?._version ?? Math.min(state.requestedVersion, 2);
      }
      if (property === 'openFilePicker') {
        let opener = methods.get(property);
        if (!opener) {
          opener = (...args: never[]) => {
            const current = state.activation;
            const target = current?.binding?.connection.api;
            if (!target) return unavailable(state.pluginName);
            const open = target.openFilePicker.bind(target) as (
              ...pickerArgs: unknown[]
            ) => Promise<FilePickerResult>;
            return runWithPickerOwner(current?.pickerOwner, () => open(...args));
          };
          methods.set(property, opener);
        }
        return opener;
      }
      const value = api ? (Reflect.get(api, property, api) as unknown) : undefined;
      if (typeof value !== 'function') {
        return value;
      }
      let wrapper = methods.get(property);
      if (!wrapper) {
        wrapper = (...args: never[]) => {
          const target = state.activation?.binding?.connection.api;
          if (!target) {
            if (property === 'callable') {
              return (..._lateArgs: unknown[]) => unavailable(state.pluginName);
            }
            if (property === 'call' || property === 'executeInTab' || property === 'fetchNoCors') {
              return unavailable(state.pluginName);
            }
            return undefined;
          }
          const method = Reflect.get(target, property, target) as unknown;
          if (typeof method !== 'function') return method;
          return (method as (...methodArgs: unknown[]) => unknown).apply(target, args);
        };
        methods.set(property, wrapper);
      }
      return wrapper;
    },
  });
}

function stableApiState(pluginName: string): StableApiState {
  let state = pluginApiStates.get(pluginName);
  if (!state) {
    state = {
      pluginName,
      requestedVersion: 2,
      usesDeckyApi: false,
      managedByLoader: false,
      activation: null,
      api: undefined as unknown as DeckyApi,
    };
    state.api = createStableApiFacade(state);
    pluginApiStates.set(pluginName, state);
  }
  return state;
}

function createStableBinding(
  state: StableApiState,
  activation: StableApiActivation,
  version: number,
): void {
  if (activation.disposed || state.activation !== activation || !activeApiFactory) return;
  if (activation.binding) {
    const previous = activation.binding;
    activation.binding = null;
    previous.connection.dispose();
  }
  const connection = activeApiFactory(version, activation.pluginName);
  activation.binding = { connection };
}

/**
 * Installs the global `@decky/api` connection hook. It must be present before any plugin module is
 * imported, because `@decky/api` reads it during module evaluation.
 */
export function installDeckyApi(factory: DeckyApiFactory): void {
  activeApiFactory = factory;
  const scope = globalThis as LoaderGlobal;
  scope.__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit = {
    connect(version, pluginName) {
      const state = stableApiState(pluginName);
      state.requestedVersion = version;
      state.usesDeckyApi = true;
      if (!state.activation || state.activation.disposed) {
        if (state.managedByLoader) return state.api;
        state.activation = {
          id: ++nextActivationId,
          pluginName,
          binding: null,
          disposed: false,
        };
      }
      createStableBinding(state, state.activation, version);
      return state.api;
    },
  };
}

/**
 * Starts an API activation for one plugin load. A cached ESM module keeps the same facade object,
 * but receives a fresh router binding and listener map; the returned handle conditionally releases
 * only this activation so late cleanup from an older attempt cannot detach a newer one.
 */
export function activateDeckyApi(pluginName: string, pickerOwner?: object): DeckyApiActivation {
  const state = stableApiState(pluginName);
  state.managedByLoader = true;
  const previous = state.activation;
  if (previous) {
    previous.disposed = true;
    disposeActivationBinding(previous);
  }
  const activation: StableApiActivation = {
    id: ++nextActivationId,
    pluginName,
    pickerOwner,
    binding: null,
    disposed: false,
  };
  state.activation = activation;
  return {
    ensureBound() {
      if (activation.disposed || activation.binding || !state.usesDeckyApi) return;
      createStableBinding(state, activation, state.requestedVersion);
    },
    dispose() {
      if (activation.disposed) return;
      activation.disposed = true;
      disposeActivationBinding(activation);
      if (state.activation === activation) {
        state.activation = null;
      }
    },
  };
}

/** Releases the API listeners registered by one plugin's current activation. */
export function disposeDeckyApi(pluginName: string): void {
  const state = pluginApiStates.get(pluginName);
  if (!state) return;
  const activation = state.activation;
  if (!activation) return;
  activation.disposed = true;
  disposeActivationBinding(activation);
  state.activation = null;
}
