// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { afterEach, test, vi } from 'vite-plus/test';

import { JSDOM } from 'jsdom';

import { createLoaderApi, installDeckyApi, type RouterLike } from '../src/decky/api.ts';
import {
  type PluginImportTimeoutDiagnostic,
  PluginLoader,
  type PluginSummary,
} from '../src/decky/plugin-loader.ts';
import { cancelActivePickers, openFilePicker } from '../src/qam/file-picker.ts';

afterEach(() => {
  vi.useRealTimers();
});

class FakeRouter implements RouterLike {
  private readonly listeners = new Map<string, Set<(...args: unknown[]) => unknown>>();

  async call<Args extends unknown[] = [], Return = unknown>(
    _route: string,
    ..._args: Args
  ): Promise<Return> {
    return undefined as Return;
  }

  addEventListener(event: string, listener: (...args: unknown[]) => unknown): unknown {
    const set = this.listeners.get(event) ?? new Set();
    set.add(listener);
    this.listeners.set(event, set);
    return listener;
  }

  removeEventListener(event: string, listener: (...args: unknown[]) => unknown): void {
    this.listeners.get(event)?.delete(listener);
  }

  listenerCount(event: string): number {
    return this.listeners.get(event)?.size ?? 0;
  }
}

interface DeckyApiBridge {
  connect(
    version: number,
    pluginName: string,
  ): {
    addEventListener(event: string, listener: (...args: unknown[]) => unknown): unknown;
    openFilePicker(
      select: number,
      startPath: string,
      includeFiles?: boolean,
      includeFolders?: boolean,
    ): Promise<{ path: string; realpath: string }>;
  };
}

function deckyApiBridge(): DeckyApiBridge | undefined {
  return (
    globalThis as typeof globalThis & {
      __DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit?: DeckyApiBridge;
    }
  ).__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit;
}

function summary(overrides: Partial<PluginSummary> = {}): PluginSummary {
  return {
    name: 'Demo',
    version: '1.0.0',
    load_type: 1,
    disabled: false,
    loadable: true,
    passive: false,
    state: 'Running',
    ...overrides,
  };
}

async function flush(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
}

test('disable during pending native ESM import still observes top-level evaluation while blocking factory and activation', async () => {
  const scope = globalThis as Record<string, unknown>;
  const evalKey = '__zerodeckTestEsmTopLevelEvalCount';
  const factoryKey = '__zerodeckTestEsmFactoryCount';
  const gateKey = '__zerodeckTestEsmGate';
  const startedKey = '__zerodeckTestEsmStarted';
  let releaseModule: (() => void) | undefined;
  let notifyStarted: (() => void) | undefined;
  scope[evalKey] = 0;
  scope[factoryKey] = 0;
  scope[gateKey] = new Promise<void>((resolve) => {
    releaseModule = resolve;
  });
  const started = new Promise<void>((resolve) => {
    notifyStarted = resolve;
  });
  scope[startedKey] = notifyStarted;

  const moduleSource = [
    `globalThis.${evalKey} += 1;`,
    `globalThis.${startedKey}();`,
    `await globalThis.${gateKey};`,
    `export default () => {`,
    `  globalThis.${factoryKey} += 1;`,
    `  return { content: 'activated' };`,
    `};`,
  ].join('\n');
  const dataUrl = `data:text/javascript;base64,${Buffer.from(moduleSource, 'utf8').toString('base64')}`;

  try {
    const loader = new PluginLoader({
      origin: 'http://127.0.0.1:1337',
      router: new FakeRouter(),
      getToken: () => 'tok',
      importModule: () => import(dataUrl) as Promise<{ default?: unknown }>,
    });

    const pending = loader.sync([summary({ name: 'SideEffect' })]);
    await started;
    assert.equal(scope[evalKey], 1, 'native ESM import evaluates top-level code before resolving');
    assert.equal(scope[factoryKey], 0, 'factory has not run while module import is pending');

    await loader.sync([summary({ name: 'SideEffect', disabled: true })]);
    releaseModule?.();
    await pending;

    assert.equal(scope[evalKey], 1, 'top-level side effect cannot be undone by generation guard');
    assert.equal(scope[factoryKey], 0, 'generation guard must still block stale factory execution');
    assert.equal(loader.plugins().length, 0, 'stale plugin must never activate');
  } finally {
    delete scope[evalKey];
    delete scope[factoryKey];
    delete scope[gateKey];
    delete scope[startedKey];
  }
});

test('importTimeoutMs emits a structured diagnostic warning without cancelling pending import', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const diagnostics: PluginImportTimeoutDiagnostic[] = [];
  let releaseImport: ((value: { default: () => { content: string } }) => void) | undefined;
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router: new FakeRouter(),
    getToken: () => 'tok',
    importTimeoutMs: 5000,
    onImportTimeout: (diagnostic) => diagnostics.push(diagnostic),
    importModule: () =>
      new Promise((resolve) => {
        releaseImport = resolve;
      }),
  });

  const pending = loader.sync([summary({ name: 'Slow' })]);
  await Promise.resolve();
  vi.advanceTimersByTime(4999);
  assert.equal(diagnostics.length, 0);

  vi.advanceTimersByTime(1);
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0]?.name, 'Slow');
  assert.equal(typeof diagnostics[0]?.attempt, 'number');
  assert.match(
    diagnostics[0]?.url ?? '',
    /\/plugins\/Slow\/dist\/index\.js\?generation=1\.0\.0-1-0$/,
  );
  assert.equal(diagnostics[0]?.timeoutMs, 5000);

  releaseImport?.({ default: () => ({ content: 'eventually-loaded' }) });
  await pending;
  assert.equal(loader.plugins().length, 1, 'diagnostic timeout must not cancel a slow import');
  assert.equal(loader.plugins()[0]?.definition.content, 'eventually-loaded');
  assert.deepEqual(loader.loadErrors(), []);
});

test('importTimeoutMs falls back to console.warn with structured diagnostic metadata', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const savedWarn = console.warn;
  const calls: unknown[][] = [];
  console.warn = (...args: unknown[]) => {
    calls.push(args);
  };
  let releaseImport: ((value: { default: () => { content: string } }) => void) | undefined;
  try {
    const loader = new PluginLoader({
      origin: 'http://127.0.0.1:1337',
      router: new FakeRouter(),
      getToken: () => 'tok',
      importTimeoutMs: 250,
      importModule: () =>
        new Promise((resolve) => {
          releaseImport = resolve;
        }),
    });

    const pending = loader.sync([summary({ name: 'Warned' })]);
    await Promise.resolve();
    vi.advanceTimersByTime(250);

    assert.equal(calls.length, 1);
    assert.match(String(calls[0]?.[0]), /ESM import/);
    const payload = calls[0]?.[1] as PluginImportTimeoutDiagnostic;
    assert.equal(payload.name, 'Warned');
    assert.equal(typeof payload.attempt, 'number');
    assert.match(payload.url, /\/plugins\/Warned\/dist\/index\.js\?generation=1\.0\.0-1-0$/);
    assert.equal(payload.timeoutMs, 250);

    releaseImport?.({ default: () => ({ content: 'ok' }) });
    await pending;
    assert.equal(loader.plugins().length, 1);
  } finally {
    console.warn = savedWarn;
  }
});

test('importTimeoutMs does not warn when import settles or is disabled before timeout', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const diagnostics: PluginImportTimeoutDiagnostic[] = [];
  let releasePending: ((value: { default: () => { content: string } }) => void) | undefined;
  let calls = 0;
  let staleFactories = 0;
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router: new FakeRouter(),
    getToken: () => 'tok',
    importTimeoutMs: 1000,
    onImportTimeout: (diagnostic) => diagnostics.push(diagnostic),
    importModule: () => {
      calls += 1;
      if (calls === 1) {
        return Promise.resolve({ default: () => ({ content: 'fast' }) });
      }
      return new Promise((resolve) => {
        releasePending = resolve;
      });
    },
  });

  await loader.sync([summary({ name: 'Fast' })]);
  vi.advanceTimersByTime(5000);
  assert.equal(diagnostics.length, 0, 'fast import must clear its diagnostic timer');

  const pending = loader.sync([summary({ name: 'Fast' }), summary({ name: 'Cancelled' })]);
  await Promise.resolve();
  await loader.sync([summary({ name: 'Fast' }), summary({ name: 'Cancelled', disabled: true })]);
  vi.advanceTimersByTime(5000);
  assert.equal(diagnostics.length, 0, 'disabling before timeout must clear the diagnostic timer');

  releasePending?.({
    default: () => {
      staleFactories += 1;
      return { content: 'stale' };
    },
  });
  await pending;
  assert.equal(staleFactories, 0);
});

test('disable during pending import cleans up listeners, pickers, and import timer', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const dom = new JSDOM('<!doctype html><html><body></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  const pendingList = () =>
    new Promise<{
      path: string;
      realpath: string;
      files: [];
      truncated: boolean;
    }>(() => {});
  const openPicker = (request: Parameters<typeof openFilePicker>[0]) =>
    openFilePicker(request, {
      list: pendingList,
      document: dom.window.document,
      window: dom.window as unknown as Window,
    });
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok', openPicker }, version),
  );

  const diagnostics: PluginImportTimeoutDiagnostic[] = [];
  let releaseImport: ((value: { default: () => { content: string } }) => void) | undefined;
  let pickerError: unknown;
  let pickerPromise: Promise<unknown> | undefined;
  let otherSettled = false;

  const otherPicker = openFilePicker(
    { select: 0, startPath: '/home/deck' },
    {
      list: pendingList,
      document: dom.window.document,
      window: dom.window as unknown as Window,
      owner: {},
    },
  ).then(
    () => {
      otherSettled = true;
    },
    () => {
      otherSettled = true;
    },
  );

  try {
    const loader = new PluginLoader({
      origin,
      router,
      getToken: () => 'tok',
      openPicker,
      importTimeoutMs: 1000,
      onImportTimeout: (diagnostic) => diagnostics.push(diagnostic),
      importModule: async () => {
        const api = deckyApiBridge()?.connect(2, 'PendingResources');
        assert.ok(api);
        api.addEventListener('tick', () => {});
        pickerPromise = api.openFilePicker(0, '/home/deck', true).catch((err: unknown) => {
          pickerError = err;
        });
        return new Promise((resolve) => {
          releaseImport = resolve;
        });
      },
    });

    const pending = loader.sync([summary({ name: 'PendingResources' })]);
    await flush();
    assert.equal(router.listenerCount('loader/plugin_event'), 1);
    assert.ok(pickerPromise);

    await loader.sync([summary({ name: 'PendingResources', disabled: true })]);
    assert.equal(router.listenerCount('loader/plugin_event'), 0);
    await pickerPromise;
    assert.equal((pickerError as Error | undefined)?.name, 'AbortError');
    assert.equal(otherSettled, false, 'unrelated picker owner must remain open');

    vi.advanceTimersByTime(5000);
    assert.equal(diagnostics.length, 0, 'cancelled attempt must clear its import timer');

    releaseImport?.({ default: () => ({ content: 'stale' }) });
    await pending;
    assert.equal(loader.plugins().length, 0);
    assert.equal(router.listenerCount('loader/plugin_event'), 0);
  } finally {
    cancelActivePickers();
    await otherPicker;
  }
});

test('a throwing onDismount on a stale post-factory definition still releases attempt resources', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  const savedWarn = console.warn;
  console.warn = () => {};
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  let releaseFactory:
    | ((definition: { content: string; onDismount: () => void }) => void)
    | undefined;
  try {
    const loader = new PluginLoader({
      origin,
      router,
      getToken: () => 'tok',
      importModule: async () => {
        const api = deckyApiBridge()?.connect(2, 'ThrowingDismount');
        assert.ok(api);
        api.addEventListener('tick', () => {});
        return {
          default: () =>
            new Promise<{ content: string; onDismount: () => void }>((resolve) => {
              releaseFactory = resolve;
            }),
        };
      },
    });

    const pending = loader.sync([summary({ name: 'ThrowingDismount' })]);
    await flush();
    await loader.sync([summary({ name: 'ThrowingDismount', disabled: true })]);
    assert.equal(router.listenerCount('loader/plugin_event'), 0);

    releaseFactory?.({
      content: 'stale',
      onDismount: () => {
        throw new Error('dismount exploded');
      },
    });
    await pending;
    assert.equal(loader.plugins().length, 0);
    assert.deepEqual(loader.loadErrors(), []);
    assert.equal(router.listenerCount('loader/plugin_event'), 0);
  } finally {
    console.warn = savedWarn;
  }
});
