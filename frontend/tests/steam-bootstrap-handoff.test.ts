import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  claimOwner,
  createOwnership,
  offerOwnershipHandoff,
  releaseOwner,
  takeOwnershipHandoff,
} from '../src/steam/ownership.ts';
import { installSteamGlobalsWithEsm } from '../src/steam-globals.ts';

class FakeComponent {}
const fragment = Symbol('fragment');
const react = {
  Component: FakeComponent,
  PureComponent: FakeComponent,
  Fragment: fragment,
  createElement: () => ({}),
  useCallback: () => {},
  useEffect: () => {},
  useLayoutEffect: () => {},
  useMemo: () => {},
  useRef: () => {},
  useState: () => {},
};
const reactDom = { createRoot: () => {}, createPortal: () => {} };
const jsx = { jsx: () => ({}), jsxs: () => ({}), Fragment: fragment };

const GLOBAL_KEYS = [
  'window',
  'document',
  'addEventListener',
  'removeEventListener',
  'dispatchEvent',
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

interface FakeScript {
  type: string;
  dataset: Record<string, string>;
  src: string;
  listeners: Record<string, () => void>;
  remove(): void;
  addEventListener(type: string, callback: () => void): void;
}

interface FakeDocument {
  document: Document;
  scripts: FakeScript[];
  window: Record<string, unknown>;
}

function fakeDocument(): FakeDocument {
  const scripts: FakeScript[] = [];
  const document = {
    title: '',
    visibilityState: 'hidden',
    defaultView: undefined as unknown,
    createElement: (): FakeScript => {
      const script: FakeScript = {
        type: '',
        dataset: {},
        src: '',
        listeners: {},
        remove() {
          const index = scripts.indexOf(script);
          if (index >= 0) scripts.splice(index, 1);
        },
        addEventListener(type, callback) {
          script.listeners[type] = callback;
        },
      };
      return script;
    },
    querySelector: (selector: string): FakeScript | null => {
      const match = selector.match(/^script\[data-zerodeck-module="(.+)"\]$/);
      if (!match?.[1]) return null;
      return scripts.find((script) => script.dataset.zerodeckModule === match[1]) ?? null;
    },
    getElementById: () => null,
    documentElement: {
      appendChild: (node: FakeScript): FakeScript => {
        scripts.push(node);
        return node;
      },
    },
    body: { appendChild: () => undefined },
  };
  const window = {
    document,
    innerWidth: 1280,
    innerHeight: 720,
    name: 'QuickAccess',
  };
  document.defaultView = window;
  return { document: document as unknown as Document, scripts, window };
}

function cachedSteamScope(): Record<string, unknown> {
  const cache = {
    react: { exports: { default: react } },
    dom: { exports: { createPortal: reactDom.createPortal } },
    client: { exports: { createRoot: reactDom.createRoot } },
  };
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: { c: unknown }) => void])[2]({ c: cache });
    return 1;
  };
  return { webpackChunksteamui: chunks };
}

async function waitFor(check: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  throw new Error('timed out waiting for bootstrap');
}

function setupBrowserGlobals(attempt: string): FakeDocument {
  const fake = fakeDocument();
  const scope = globalThis as Record<string, unknown>;
  scope.__zerodeckFrontendBase = 'http://127.0.0.1:1337/frontend/';
  scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt };
  scope.__zerodeckBootstrap = {
    status: 'pending',
    instance: 'daemon-1',
    context: 'ctx-1',
    attempt,
  };
  scope.window = globalThis;
  scope.document = fake.document;
  scope.addEventListener = () => {};
  scope.removeEventListener = () => {};
  scope.dispatchEvent = () => true;
  scope.fetch = async () => {
    throw new Error('offline');
  };
  return fake;
}

test('ownership teardown removes synthesized globals and leaves borrowed globals untouched', async () => {
  const synthesized = cachedSteamScope();
  const mark = { instance: 'i', context: 'c', attempt: 'a', mount: 'm-synth' };
  assert.equal(claimOwner(synthesized, mark), 'owned');
  const ownership = createOwnership(synthesized, mark);
  const result = await installSteamGlobalsWithEsm(
    synthesized as NonNullable<Parameters<typeof installSteamGlobalsWithEsm>[0]>,
    { publisher: ownership },
  );
  assert.equal(result.ok, true);
  assert.equal(ownership.publish('__zerodeckSteamStrategy', result.strategy), true);
  assert.equal(offerOwnershipHandoff(synthesized, ownership), true);
  assert.equal(takeOwnershipHandoff(synthesized, mark), ownership);

  ownership.restore();
  releaseOwner(synthesized, mark);
  assert.equal('SP_REACT' in synthesized, false);
  assert.equal('SP_REACTDOM' in synthesized, false);
  assert.equal('SP_JSX' in synthesized, false);
  assert.equal('__zerodeckSteamStrategy' in synthesized, false);

  const borrowed: Record<string, unknown> = {};
  for (const [key, value] of [
    ['SP_REACT', react],
    ['SP_REACTDOM', reactDom],
    ['SP_JSX', jsx],
  ] as const) {
    Object.defineProperty(borrowed, key, {
      value,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }
  const borrowedMark = { instance: 'i', context: 'c', attempt: 'a', mount: 'm-borrow' };
  assert.equal(claimOwner(borrowed, borrowedMark), 'owned');
  const borrowedOwnership = createOwnership(borrowed, borrowedMark);
  const borrowedResult = await installSteamGlobalsWithEsm(
    borrowed as NonNullable<Parameters<typeof installSteamGlobalsWithEsm>[0]>,
    { publisher: borrowedOwnership },
  );
  assert.equal(borrowedResult.ok, true);
  borrowedOwnership.restore();
  releaseOwner(borrowed, borrowedMark);
  for (const [key, value] of [
    ['SP_REACT', react],
    ['SP_REACTDOM', reactDom],
    ['SP_JSX', jsx],
  ] as const) {
    const descriptor = Object.getOwnPropertyDescriptor(borrowed, key);
    assert.equal(descriptor?.value, value, key);
    assert.equal(descriptor?.enumerable, false, `${key} descriptor untouched`);
  }
});

test('bootstrap hands ownership to index and index teardown removes synthesized globals', async () => {
  const saved = snapshotGlobals();
  const scope = globalThis as unknown as Record<string, unknown>;
  try {
    const fake = setupBrowserGlobals('attempt-handoff');
    scope.webpackChunksteamui = cachedSteamScope().webpackChunksteamui;
    const savedError = console.error;
    console.error = () => {};
    try {
      await import(
        new URL(
          '../src/bootstrap.ts?cef_attempt=attempt-handoff&cef_instance=daemon-1&cef_context=ctx-1',
          import.meta.url,
        ).href
      );
      await waitFor(() => fake.scripts.some((script) => script.dataset.zerodeckModule === 'index'));

      assert.equal('SP_REACT' in globalThis, true);
      assert.equal('SP_REACTDOM' in globalThis, true);
      assert.equal('SP_JSX' in globalThis, true);
      assert.equal('__zerodeckSteamStrategy' in globalThis, true);
      assert.equal('__zerodeckBootstrapHandoff' in globalThis, true);
      assert.equal('__zerodeckOwner' in globalThis, true);

      const indexScript = fake.scripts.find((script) => script.dataset.zerodeckModule === 'index');
      assert.ok(indexScript, 'bootstrap appends the index module');
      const scriptUrl = new URL(indexScript.src);
      assert.equal(scriptUrl.searchParams.get('cef_attempt'), 'attempt-handoff');
      assert.ok(scriptUrl.searchParams.get('cef_mount'), 'bootstrap propagates the mount');

      // Fail index after it installs teardown; its catch runs the real teardown routine.
      (globalThis as Record<string, unknown>).addEventListener = () => {
        throw new Error('listener install failed');
      };
      // Vitest's module runner normalizes import.meta.url and drops query strings, so mirror the
      // URL-carried mount into the page fallback that readInjection() also reads.
      (scope.__zerodeckCef as { mount?: string }).mount =
        scriptUrl.searchParams.get('cef_mount') ?? undefined;
      const indexUrl = new URL('../src/index.ts', import.meta.url);
      indexUrl.search = scriptUrl.search;
      await import(indexUrl.href);

      assert.equal('SP_REACT' in globalThis, false);
      assert.equal('SP_REACTDOM' in globalThis, false);
      assert.equal('SP_JSX' in globalThis, false);
      assert.equal('__zerodeckSteamStrategy' in globalThis, false);
      assert.equal('__zerodeckTeardown' in globalThis, false);
      assert.equal('__zerodeckBootstrapHandoff' in globalThis, false);
      assert.equal('__zerodeckOwner' in globalThis, false);
    } finally {
      console.error = savedError;
    }
  } finally {
    restoreGlobals(saved);
  }
});

test('bootstrap rolls back synthesized globals when the index module fails to load', async () => {
  const saved = snapshotGlobals();
  const scope = globalThis as unknown as Record<string, unknown>;
  try {
    const fake = setupBrowserGlobals('attempt-load-failure');
    scope.webpackChunksteamui = cachedSteamScope().webpackChunksteamui;
    const savedError = console.error;
    console.error = () => {};
    try {
      await import(
        new URL(
          '../src/bootstrap.ts?cef_attempt=attempt-load-failure&cef_instance=daemon-1&cef_context=ctx-1',
          import.meta.url,
        ).href
      );
      await waitFor(() => fake.scripts.some((script) => script.dataset.zerodeckModule === 'index'));
      const indexScript = fake.scripts.find((script) => script.dataset.zerodeckModule === 'index');
      assert.ok(indexScript);
      const mount = new URL(indexScript.src).searchParams.get('cef_mount');
      assert.ok(mount, 'index URL carries the bootstrap mount');
      assert.equal((scope.__zerodeckBootstrap as { mount?: string } | undefined)?.mount, mount);

      indexScript.listeners.error?.();
      await waitFor(() =>
        fake.scripts.some((script) => script.dataset.zerodeckModule === 'fallback'),
      );

      assert.equal('SP_REACT' in globalThis, false);
      assert.equal('SP_REACTDOM' in globalThis, false);
      assert.equal('SP_JSX' in globalThis, false);
      assert.equal('__zerodeckSteamStrategy' in globalThis, false);
      assert.equal('__zerodeckBootstrapHandoff' in globalThis, false);
      assert.equal('__zerodeckOwner' in globalThis, false);
      assert.equal(
        (scope.__zerodeckBootstrap as { status?: string } | undefined)?.status,
        'failed',
      );

      const fallbackScript = fake.scripts.find(
        (script) => script.dataset.zerodeckModule === 'fallback',
      );
      assert.ok(fallbackScript);
      const fallbackUrl = new URL(fallbackScript.src);
      assert.equal(fallbackUrl.searchParams.get('cef_attempt'), 'attempt-load-failure');
      assert.equal(fallbackUrl.searchParams.get('cef_mount'), mount);
    } finally {
      console.error = savedError;
    }
  } finally {
    restoreGlobals(saved);
  }
});
