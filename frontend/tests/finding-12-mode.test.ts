import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import type { QamContext } from '../src/qam/context.ts';
import { QamGuard } from '../src/qam/native/guard.ts';
import type { QamStatus } from '../src/qam/status.ts';
import type { ComponentCandidate } from '../src/steam/patch.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { QamHost } = await import('../src/qam/host.ts');

const bundleSource = readFileSync(
  new URL('../../packages/runtime/steam_bundle/bundle.blood', import.meta.url),
  'utf8',
);
const bootstrapMatch = bundleSource.match(/pub const BOOTSTRAP_PAGE_JS: str = r#"([\s\S]*?)"#/);
assert.ok(bootstrapMatch, 'could not locate BOOTSTRAP_PAGE_JS in steam_bundle/bundle.blood');
const bootstrapSource = bootstrapMatch[1];

interface FakeElement {
  id: string;
  style: Record<string, string>;
  isConnected: boolean;
  removed: boolean;
  remove(): void;
}

function fakeElement(): FakeElement {
  const element: FakeElement = {
    id: '',
    style: {},
    isConnected: false,
    removed: false,
    remove() {
      element.removed = true;
      element.isConnected = false;
    },
  };
  return element;
}

const GLOBAL_KEYS = [
  'window',
  'document',
  'addEventListener',
  'removeEventListener',
  'dispatchEvent',
  'CustomEvent',
  'fetch',
  'SP_REACT',
  'SP_REACTDOM',
  'SP_JSX',
  'webpackChunksteamui',
  '__zerodeckOwner',
  '__zerodeckBootstrapHandoff',
  '__zerodeckSteamStrategy',
  '__zerodeckBootstrap',
  '__zerodeckCef',
  '__zerodeckFrontendBase',
  '__zerodeckQamMode',
  '__zerodeckTeardown',
  'DeckyBackend',
  'DFL',
  'DeckyPluginLoader',
  'deckyAuthToken',
  'zerodeckAuthToken',
  '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
] as const;

type SavedGlobals = Map<string, PropertyDescriptor | undefined>;

function snapshotGlobals(): SavedGlobals {
  return new Map(GLOBAL_KEYS.map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
}

function restoreGlobals(saved: SavedGlobals): void {
  for (const key of GLOBAL_KEYS) {
    const descriptor = saved.get(key);
    try {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    } catch {
      // Best effort test cleanup.
    }
  }
}

function installFakeDocument() {
  const scope = globalThis as unknown as Record<string, unknown>;
  const globalListeners = new Map<string, Set<(event: { type: string }) => void>>();
  const windowListeners = new Map<string, Set<(event: { type: string }) => void>>();
  const fakeDocument = {
    title: 'Steam Big Picture Mode',
    visibilityState: 'visible',
    defaultView: undefined as unknown,
    createElement: (tag?: string) => {
      const element = fakeElement();
      if (tag === 'script') {
        return Object.assign(element, { dataset: {} });
      }
      return element;
    },
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
    body: {
      appendChild: (node: FakeElement) => {
        node.isConnected = true;
      },
    },
    documentElement: {
      appendChild: () => undefined,
    },
  };
  const fakeWindow = {
    document: fakeDocument,
    innerWidth: 1280,
    innerHeight: 800,
    name: 'Steam Big Picture Mode',
    addEventListener: (type: string, listener: (event: { type: string }) => void) => {
      const set = windowListeners.get(type) ?? new Set();
      set.add(listener);
      windowListeners.set(type, set);
    },
    removeEventListener: (type: string, listener: (event: { type: string }) => void) => {
      windowListeners.get(type)?.delete(listener);
    },
    dispatchEvent: (event: { type: string }) => {
      for (const listener of windowListeners.get(event.type) ?? []) listener(event);
      return true;
    },
  };
  fakeDocument.defaultView = fakeWindow;
  class PageCustomEvent {
    readonly type: string;
    readonly detail?: unknown;

    constructor(type: string, init?: { detail?: unknown }) {
      this.type = type;
      this.detail = init?.detail;
    }
  }
  scope.window = globalThis;
  scope.document = fakeDocument;
  scope.addEventListener = (type: string, listener: (event: { type: string }) => void) => {
    const set = globalListeners.get(type) ?? new Set();
    set.add(listener);
    globalListeners.set(type, set);
  };
  scope.removeEventListener = (type: string, listener: (event: { type: string }) => void) => {
    globalListeners.get(type)?.delete(listener);
  };
  scope.dispatchEvent = (event: { type: string }) => {
    for (const listener of globalListeners.get(event.type) ?? []) listener(event);
    return true;
  };
  scope.CustomEvent = PageCustomEvent;
  scope.fetch = async () => {
    throw new Error('offline');
  };
  return { fakeDocument, fakeWindow };
}

function fakeWebpackRenderer(steamTabs: Array<{ id: string }>) {
  const key = 'QuickAccessMenuBrowserView';
  const original = (value: unknown) => value;
  const exports: Record<string, unknown> = { [key]: original };
  const chunks: unknown[] = [];
  chunks.push = (...items: unknown[]) => {
    for (const item of items) {
      const tuple = item as [unknown, unknown, (request: { c: Record<string, unknown> }) => void];
      tuple[2]?.({ c: { 'finding-12-renderer': { exports } } });
    }
    return chunks.length;
  };
  return {
    key,
    original,
    exports,
    chunks,
    render(value: unknown = { props: { tabs: [...steamTabs] } }) {
      return (exports[key] as (arg: unknown) => { props: { tabs: Array<{ id?: string }> } })(value);
    },
  };
}

test('finding 12: production auto -> off -> auto in the same document remounts the native surface after a real off transition', async () => {
  const saved = snapshotGlobals();
  const scope = globalThis as unknown as Record<string, unknown>;
  const savedError = console.error;
  const savedWarn = console.warn;
  try {
    installFakeDocument();
    const renderer = fakeWebpackRenderer([{ id: 'steam' }]);
    scope.webpackChunksteamui = renderer.chunks;
    scope.__zerodeckFrontendBase = 'http://127.0.0.1:1337/frontend/';
    scope.__zerodeckQamMode = 'auto';
    scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-1' };
    scope.__zerodeckBootstrap = {
      status: 'pending',
      instance: 'daemon-1',
      context: 'ctx-1',
      attempt: 'attempt-1',
      mode: 'auto',
    };
    scope.SP_REACTDOM = { createRoot: () => ({ render: () => {}, unmount: () => {} }) };
    console.error = () => {};
    console.warn = () => {};

    const loadIndex = async (attempt: string) => {
      scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt };
      const indexUrl = new URL('../src/index.ts', import.meta.url);
      indexUrl.search = `cef_attempt=${attempt}&cef_instance=daemon-1&cef_context=ctx-1`;
      await import(indexUrl.href);
    };

    await loadIndex('attempt-1');

    let output = renderer.render();
    assert.deepEqual(
      output.props.tabs.map((tab) => tab.id),
      ['steam', 'zerodeck-qam'],
      'initial auto mode must mount the native tab',
    );
    const nativeTab = output.props.tabs.find((tab) => tab.id === 'zerodeck-qam') as
      | { content?: { props?: { onReady?: () => void } } }
      | undefined;
    nativeTab?.content?.props?.onReady?.();
    assert.equal(
      (scope.__zerodeckBootstrap as { status?: string } | undefined)?.status,
      'active',
      'the native panel reports committed so the same-context page is reusable',
    );

    // Configured mode changes to off in the same document. A re-injected bootstrap with the
    // same context must either remount or otherwise stop the native surface.
    scope.__zerodeckQamMode = 'off';
    const bootstrap = new Function('page', `${bootstrapSource}\nreturn zerodeckBootstrap;`)(
      globalThis,
    );
    scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-2' };
    bootstrap(globalThis);
    output = renderer.render();
    const tabsDuringOff = output.props.tabs.map((tab) => tab.id);
    assert.deepEqual(
      tabsDuringOff,
      ['steam'],
      'while configured mode is off, the native renderer must not still inject the ZeroDeck tab',
    );

    // Return to auto in the same document after a real off transition: reload the frontend as a
    // CEF retry would, then verify the native surface can mount again.
    try {
      (scope.__zerodeckTeardown as (() => void) | undefined)?.();
    } catch {
      // Teardown may already have run when the off transition coordinated unmount.
    }
    scope.__zerodeckQamMode = 'auto';
    scope.__zerodeckBootstrap = {
      status: 'pending',
      instance: 'daemon-1',
      context: 'ctx-1',
      attempt: 'attempt-3',
      mode: 'auto',
    };
    await loadIndex('attempt-3');
    output = renderer.render();
    assert.deepEqual(
      output.props.tabs.map((tab) => tab.id),
      ['steam', 'zerodeck-qam'],
      'auto must remount the native tab after a real off transition',
    );
  } finally {
    try {
      (scope.__zerodeckTeardown as (() => void) | undefined)?.();
    } catch {
      // Best effort teardown stops timers before restoring globals.
    }
    await new Promise((resolve) => setTimeout(resolve, 0));
    console.error = savedError;
    console.warn = savedWarn;
    restoreGlobals(saved);
  }
});

test('finding 12: the guard requires a build identifier to bound failures', () => {
  const identified = new QamGuard({ maxFailures: 2 });
  identified.recordFailure('steam-build-1');
  identified.recordFailure('steam-build-1');
  assert.equal(identified.canAttempt('steam-build-1'), false);

  // Without an identifier the guard cannot bind a failure to a build. This documents why the
  // host must supply a reliable identity instead of calling recordFailure(undefined).
  const unidentified = new QamGuard({ maxFailures: 2 });
  unidentified.recordFailure(undefined);
  unidentified.recordFailure(undefined);
  assert.equal(unidentified.canAttempt(undefined), true);

  // A transient missing identifier must not erase the failure history of the observed build.
  identified.canAttempt(undefined);
  identified.recordFailure('steam-build-1');
  assert.equal(identified.canAttempt('steam-build-1'), false);
});

test('finding 12: the host binds its guard to the supplied build identity across remounts', () => {
  const key = 'QuickAccessMenuBrowserView';
  const original = (value: unknown) => value;
  const target: Record<string, unknown> = { [key]: original };
  const descriptor = Object.getOwnPropertyDescriptor(target, key);
  assert.ok(descriptor);
  const candidate: ComponentCandidate = {
    owner: target,
    key,
    descriptor,
    evidence: [],
    confidence: 'high',
  };
  const renderer = {
    candidate,
    render: () => null,
    steamBuild: 'steam-build-1',
  };
  const context: QamContext = {
    window: {
      innerWidth: 1280,
      innerHeight: 800,
      name: 'Steam Big Picture Mode',
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => true,
    } as unknown as Window,
    document: {
      title: 'Steam Big Picture Mode',
      visibilityState: 'visible',
      defaultView: undefined,
      createElement: () => fakeElement(),
      body: { appendChild: () => {} },
    } as unknown as Document,
  };
  (context.document as unknown as { defaultView: Window }).defaultView = context.window;
  const statuses: QamStatus[] = [];
  const host = new QamHost({
    router: {
      isConnected: () => false,
      subscribeConnection: () => () => {},
    } as never,
    loader: {} as never,
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
    resolveContext: () => context,
    reactDom: { createRoot: () => ({ render: () => {}, unmount: () => {} }) },
    nativeRenderer: renderer,
    steamBuild: 'steam-build-1',
    onStatusChange: (status: QamStatus) => statuses.push(status),
  } as never);

  const surfaces: Array<string | null> = [];
  for (let attempt = 0; attempt < 3; attempt += 1) {
    assert.equal(host.mount(), true);
    surfaces.push(host.surface);
    if (host.surface === 'native') {
      (target[key] as (value: unknown) => unknown)({ props: { tabs: 'broken' } });
    }
    host.unmount();
  }
  assert.deepEqual(
    surfaces,
    ['native', 'native', 'overlay'],
    'after max failures the same Steam build must skip native and use the overlay directly',
  );
});
