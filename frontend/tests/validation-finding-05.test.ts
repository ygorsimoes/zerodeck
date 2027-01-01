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

test('reactivating an ESM plugin keeps delivering events after disable/re-enable (finding 05)', async () => {
  const router = new FakeRouter();
  installDeckyApi((version, pluginName) =>
    createLoaderApi(
      router,
      pluginName,
      { origin: 'http://127.0.0.1:1337', getToken: () => 'tok' },
      version,
    ),
  );

  let delivered = 0;
  const moduleCache = new Map<string, { default?: unknown }>();
  const importedUrls: string[] = [];

  const importModule = async (url: string): Promise<{ default?: unknown }> => {
    importedUrls.push(url);
    const cached = moduleCache.get(url);
    if (cached) return cached;

    // Simulates an `@decky/api` bundle evaluated once, capturing the connection returned by the
    // loader hook. The factory calls addEventListener on that captured connection on every load.
    const api = deckyApiBridge()?.connect(2, 'Demo');
    assert.ok(api, 'the loader must install the @decky/api bridge before importing a plugin');
    const namespace = {
      default: () => {
        api.addEventListener('tick', () => {
          delivered += 1;
        });
        return { content: delivered };
      },
    };
    moduleCache.set(url, namespace);
    return namespace;
  };

  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule,
  });

  const history: number[] = [];
  const tick = () => {
    router.emit('Demo', 'tick', [1]);
    history.push(delivered);
  };

  await loader.sync([summary()]);
  tick();
  await loader.sync([summary({ disabled: true })]);
  tick();
  await loader.sync([summary()]);
  tick();
  await loader.reload('Demo');
  tick();

  assert.equal(importedUrls[0], importedUrls[1], 'reactivation reuses the cached module URL');
  assert.notEqual(importedUrls[0], importedUrls[2], 'explicit reload uses a fresh module URL');
  assert.deepEqual(
    history,
    [1, 1, 2, 3],
    `reactivation must rebind the plugin event subscription; observed ${JSON.stringify(history)}`,
  );
});
