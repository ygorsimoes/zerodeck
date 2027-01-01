import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { createLoaderApi, installDeckyApi, type RouterLike } from '../src/decky/api.ts';
import { PluginLoader, type PluginSummary } from '../src/decky/plugin-loader.ts';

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

  emit(plugin: string, event: string, args: unknown[]): void {
    for (const listener of this.listeners.get('loader/plugin_event') ?? []) {
      listener({ plugin, event, args });
    }
  }

  listenerCount(event: string): number {
    return this.listeners.get(event)?.size ?? 0;
  }
}

function summary(overrides: Partial<PluginSummary> = {}): PluginSummary {
  return {
    name: 'Demo',
    version: '1.2.3',
    load_type: 1,
    disabled: false,
    loadable: true,
    passive: false,
    state: 'Running',
    ...overrides,
  };
}

interface DeckyApiBridge {
  connect(
    version: number,
    pluginName: string,
  ): {
    addEventListener(event: string, listener: (...args: unknown[]) => unknown): unknown;
  };
}

function deckyApiBridge(): DeckyApiBridge | undefined {
  return (
    globalThis as typeof globalThis & {
      __DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit?: DeckyApiBridge;
    }
  ).__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit;
}

test('removing an ESM plugin before its import resolves never runs its factory (finding 06)', async () => {
  let resolveImport: ((value: { default?: () => { content: string } }) => void) | undefined;
  const importPromise = new Promise<{ default?: () => { content: string } }>((resolve) => {
    resolveImport = resolve;
  });
  let factories = 0;
  const router = new FakeRouter();
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: () => importPromise,
  });

  const pending = loader.sync([summary({ name: 'Late' })]);
  await loader.sync([]);
  resolveImport?.({
    default: () => {
      factories += 1;
      return { content: 'late' };
    },
  });
  await pending;

  assert.equal(
    factories,
    0,
    `an uninstalled plugin must not evaluate its ESM factory; ran ${factories}x`,
  );
  assert.equal(loader.plugins().length, 0);
});

test('removing a legacy plugin before its bundle download resolves never evaluates it (finding 06)', async () => {
  let resolveFetch: ((source: string) => void) | undefined;
  const fetchPromise = new Promise<string>((resolve) => {
    resolveFetch = resolve;
  });
  const key = '__zerodeckValidationFinding06LegacyFactories';
  const scope = globalThis as Record<string, unknown>;
  scope[key] = 0;
  const router = new FakeRouter();
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      throw new Error('unexpected ESM import');
    },
    fetchText: () => fetchPromise,
  });

  try {
    const pending = loader.sync([summary({ name: 'Old', version: null, load_type: 0 })]);
    await loader.sync([]);
    resolveFetch?.(
      `((api) => { globalThis[${JSON.stringify(key)}] = (globalThis[${JSON.stringify(key)}] ?? 0) + 1; return { content: 'late' }; })`,
    );
    await pending;

    assert.equal(
      scope[key],
      0,
      `an uninstalled legacy bundle must not evaluate its factory; ran ${String(scope[key])}x`,
    );
    assert.equal(loader.plugins().length, 0);
  } finally {
    delete scope[key];
  }
});

test('a plugin that connects the API and fails to load leaks no event listener (finding 06)', async () => {
  const router = new FakeRouter();
  installDeckyApi((version, pluginName) =>
    createLoaderApi(
      router,
      pluginName,
      { origin: 'http://127.0.0.1:1337', getToken: () => 'tok' },
      version,
    ),
  );
  const received: unknown[] = [];
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      const api = deckyApiBridge()?.connect(2, 'Broken');
      assert.ok(api);
      api.addEventListener('tick', (...args: unknown[]) => {
        received.push(args);
      });
      throw new Error('import failed after connect');
    },
  });

  await loader.sync([summary({ name: 'Broken' })]);
  assert.equal(loader.loadErrors().length, 1);
  const listenersAfterFailure = router.listenerCount('loader/plugin_event');
  router.emit('Broken', 'tick', [1]);
  const eventsAfterFailure = received.length;
  await loader.sync([]);
  const listenersAfterRemoval = router.listenerCount('loader/plugin_event');

  assert.equal(loader.plugins().length, 0);
  assert.equal(
    listenersAfterFailure,
    0,
    [
      'a failed load must release its API listener',
      `afterFailure=${listenersAfterFailure}`,
      `afterRemoval=${listenersAfterRemoval}`,
      `eventsDelivered=${eventsAfterFailure}`,
    ].join(', '),
  );
  assert.deepEqual(received, [], 'a failed plugin must not still receive plugin events');
  assert.equal(listenersAfterRemoval, 0, 'removing a failed plugin must release its API listener');
});

test('removing a plugin whose import failed clears its stale load error (finding 06)', async () => {
  const router = new FakeRouter();
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      throw new Error('load failed');
    },
  });

  await loader.sync([summary({ name: 'Broken' })]);
  assert.deepEqual(loader.loadErrors(), [{ name: 'Broken', error: 'Error: load failed' }]);

  await loader.sync([]);
  assert.deepEqual(
    loader.loadErrors(),
    [],
    'removing a plugin from the inventory must drop its stale import error',
  );
});
