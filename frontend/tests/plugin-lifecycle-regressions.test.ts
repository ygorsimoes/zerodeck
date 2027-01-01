// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';
import { act, type ComponentType, createElement, Fragment, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';

import { createLoaderApi, installDeckyApi, type RouterLike } from '../src/decky/api.ts';
import { bindPluginModalOwner, closeDflModalHosts, DFL, showModal } from '../src/decky/dfl.ts';
import { PluginLoader, type PluginSummary } from '../src/decky/plugin-loader.ts';
import { cancelActivePickers, openFilePicker } from '../src/qam/file-picker.ts';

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
    call?(route: string, ...args: unknown[]): Promise<unknown>;
    callable?(route: string): (...args: unknown[]) => Promise<unknown>;
    executeInTab?<T = unknown>(fn: (arg: unknown) => T | Promise<T>, arg?: unknown): Promise<T>;
    fetchNoCors?(url: string, options?: RequestInit): Promise<Response>;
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

async function flush(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
}

test('ten reactivations each deliver exactly one plugin event per activation', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  const moduleCache = new Map<string, { default: () => { content: number } }>();
  const urls: string[] = [];
  let delivered = 0;

  const importModule = async (url: string) => {
    urls.push(url);
    const cached = moduleCache.get(url);
    if (cached) return cached;
    const api = deckyApiBridge()?.connect(2, 'Reactivate');
    assert.ok(api);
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
    origin,
    router,
    getToken: () => 'tok',
    importModule,
  });

  await loader.sync([summary({ name: 'Reactivate' })]);
  assert.equal(router.listenerCount('loader/plugin_event'), 1);
  for (let cycle = 0; cycle < 10; cycle += 1) {
    router.emit('Reactivate', 'tick', [cycle]);
    assert.equal(delivered, cycle + 1, `cycle ${cycle} delivered exactly once`);
    await loader.sync([summary({ name: 'Reactivate', disabled: true })]);
    assert.equal(router.listenerCount('loader/plugin_event'), 0);
    await loader.sync([summary({ name: 'Reactivate' })]);
    assert.equal(router.listenerCount('loader/plugin_event'), 1);
  }
  router.emit('Reactivate', 'tick', [10]);
  assert.equal(delivered, 11);
  assert.equal(moduleCache.size, 1, 'reactivation reuses the cached module');
  assert.equal(new Set(urls).size, 1, 'reactivation keeps the same generation URL');
  loader.dispose();
  assert.equal(router.listenerCount('loader/plugin_event'), 0);
});

test('reloading plugin A does not change a later load URL for plugin B', async () => {
  const router = new FakeRouter();
  const urls: string[] = [];
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async (url) => {
      urls.push(url);
      return { default: () => ({ content: new URL(url).pathname }) };
    },
  });

  await loader.sync([summary({ name: 'A' }), summary({ name: 'B' })]);
  assert.equal(urls.length, 2);
  await loader.reload('A');
  assert.match(urls[2] ?? '', /\/plugins\/A\/dist\/index\.js\?generation=1\.2\.3-1-1$/);

  await loader.sync([summary({ name: 'A' }), summary({ name: 'B', disabled: true })]);
  await loader.sync([summary({ name: 'A' }), summary({ name: 'B' })]);
  assert.match(
    urls[3] ?? '',
    /\/plugins\/B\/dist\/index\.js\?generation=1\.2\.3-1-0$/,
    'only A has an incremented per-plugin generation',
  );
});

test('a CEF retry rebinds a cached ESM module to the new router', async () => {
  const origin = 'http://127.0.0.1:1337';
  const moduleCache = new Map<string, { default: () => { content: string } }>();
  const urls: string[] = [];
  let delivered = 0;

  const makeImport = async (url: string) => {
    urls.push(url);
    const cached = moduleCache.get(url);
    if (cached) return cached;
    const api = deckyApiBridge()?.connect(2, 'Retried');
    assert.ok(api);
    const namespace = {
      default: () => {
        api.addEventListener('tick', () => {
          delivered += 1;
        });
        return { content: 'ok' };
      },
    };
    moduleCache.set(url, namespace);
    return namespace;
  };

  const router1 = new FakeRouter();
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router1, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  const loader1 = new PluginLoader({
    origin,
    router: router1,
    getToken: () => 'tok',
    importModule: makeImport,
  });
  await loader1.sync([summary({ name: 'Retried' })]);
  router1.emit('Retried', 'tick', [1]);
  assert.equal(delivered, 1);

  loader1.dispose();
  assert.equal(router1.listenerCount('loader/plugin_event'), 0);

  const router2 = new FakeRouter();
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router2, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  const loader2 = new PluginLoader({
    origin,
    router: router2,
    getToken: () => 'tok',
    importModule: makeImport,
  });
  await loader2.sync([summary({ name: 'Retried' })]);
  assert.equal(urls[0], urls[1], 'retry reuses the cached module URL');
  assert.equal(router1.listenerCount('loader/plugin_event'), 0);
  assert.equal(router2.listenerCount('loader/plugin_event'), 1);
  router1.emit('Retried', 'tick', [2]);
  assert.equal(delivered, 1, 'the retired router no longer reaches the cached module');
  router2.emit('Retried', 'tick', [3]);
  assert.equal(delivered, 2, 'the cached module is rebound to the current router');
  loader2.dispose();
});

test('late cleanup of an overlapping attempt never detaches the newer activation', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  let releaseFirst: ((value: { default: () => { content: string } }) => void) | undefined;
  const firstImport = new Promise<{ default: () => { content: string } }>((resolve) => {
    releaseFirst = resolve;
  });
  let oldFactories = 0;
  let events = 0;
  let imports = 0;
  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => 'tok',
    importModule: async (url) => {
      imports += 1;
      if (imports === 1) {
        const api = deckyApiBridge()?.connect(2, 'Overlap');
        assert.ok(api);
        api.addEventListener('tick', () => {
          events += 1;
        });
        return firstImport;
      }
      assert.match(url, /generation=1\.2\.3-1-1$/);
      return {
        default: () => {
          const api = deckyApiBridge()?.connect(2, 'Overlap');
          assert.ok(api);
          api.addEventListener('tick', () => {
            events += 1;
          });
          return { content: 'new' };
        },
      };
    },
  });

  const first = loader.sync([summary({ name: 'Overlap' })]);
  await flush();
  const second = loader.reload('Overlap');
  await second;
  releaseFirst?.({
    default: () => {
      oldFactories += 1;
      return { content: 'old' };
    },
  });
  await first;

  assert.equal(oldFactories, 0, 'a stale import must not run its factory');
  assert.equal(loader.plugins().length, 1);
  assert.equal(router.listenerCount('loader/plugin_event'), 1);
  router.emit('Overlap', 'tick', [1]);
  assert.equal(events, 1, 'the newer activation still receives events exactly once');
  loader.dispose();
});

test('disposing the loader releases listeners from a pending connection', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  let releaseImport: ((value: { default: () => { content: string } }) => void) | undefined;
  let lateFactories = 0;
  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => 'tok',
    importModule: async () => {
      const api = deckyApiBridge()?.connect(2, 'Disposed');
      assert.ok(api);
      api.addEventListener('tick', () => {});
      return new Promise((resolve) => {
        releaseImport = resolve;
      });
    },
  });

  const pending = loader.sync([summary({ name: 'Disposed' })]);
  await flush();
  assert.equal(router.listenerCount('loader/plugin_event'), 1);
  loader.dispose();
  assert.equal(router.listenerCount('loader/plugin_event'), 0);
  releaseImport?.({
    default: () => {
      lateFactories += 1;
      return { content: 'late' };
    },
  });
  await pending;
  assert.equal(lateFactories, 0);
  assert.equal(router.listenerCount('loader/plugin_event'), 0);
});

test('a failed import error is cleared when the plugin is disabled or blocked by safe mode', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  let fail = true;
  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => 'tok',
    importModule: async () => {
      if (fail) throw new Error('boom');
      return { default: () => ({ content: 'ok' }) };
    },
  });

  await loader.sync([summary({ name: 'Broken' })]);
  const initialError = loader.loadErrors();
  assert.equal(initialError.length, 1);
  assert.equal(initialError[0]?.name, 'Broken');
  assert.match(initialError[0]?.error ?? '', /boom/);

  await loader.sync([summary({ name: 'Broken', disabled: true })]);
  assert.deepEqual(loader.loadErrors(), [], 'disabled plugin should not keep a stale load error');

  fail = false;
  await loader.sync([summary({ name: 'Broken' })]);
  assert.equal(loader.plugins()[0]?.name, 'Broken');

  fail = true;
  await loader.sync([summary({ name: 'Broken', version: '2.0.0' })]);
  const reloadedError = loader.loadErrors();
  assert.equal(reloadedError.length, 1);
  assert.equal(reloadedError[0]?.name, 'Broken');
  assert.match(reloadedError[0]?.error ?? '', /boom/);

  await loader.sync([summary({ name: 'Broken', version: '2.0.0', loadable: false })]);
  assert.deepEqual(
    loader.loadErrors(),
    [],
    'safe-mode/non-loadable plugin should not keep a stale load error',
  );
});

test('a disposed or unloaded Decky API facade rejects async methods consistently', async () => {
  const router = new FakeRouter();
  const origin = 'http://127.0.0.1:1337';
  const { PluginUnavailableError } = await import('../src/decky/api.ts');
  installDeckyApi((version, pluginName) =>
    createLoaderApi(router, pluginName, { origin, getToken: () => 'tok' }, version),
  );
  let captured:
    | {
        call: (route: string) => Promise<unknown>;
        callable: (route: string) => (...args: unknown[]) => Promise<unknown>;
        openFilePicker: (...args: unknown[]) => Promise<unknown>;
      }
    | undefined;

  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => 'tok',
    importModule: async () => {
      const api = deckyApiBridge()?.connect(2, 'Gone');
      assert.ok(api);
      assert.ok(api.call && api.callable);
      captured = {
        call: api.call.bind(api),
        callable: api.callable.bind(api),
        openFilePicker: (...args: unknown[]) => api.openFilePicker(...(args as [number, string])),
      };
      return { default: () => ({ content: 'ok' }) };
    },
  });

  await loader.sync([summary({ name: 'Gone' })]);
  assert.ok(captured);
  const capturedApi = captured;
  loader.unload('Gone');

  await assert.rejects(
    () => capturedApi.call('ping'),
    (error: unknown) => {
      assert.ok(error instanceof PluginUnavailableError);
      assert.equal((error as Error).name, 'PluginUnavailableError');
      assert.match((error as Error).message, /plugin "Gone" is not loaded/);
      return true;
    },
  );

  const late = capturedApi.callable('ping');
  await assert.rejects(
    () => late(),
    (error: unknown) => {
      assert.ok(error instanceof PluginUnavailableError);
      return true;
    },
  );

  await assert.rejects(
    () => capturedApi.openFilePicker(0, '/home/deck', true),
    (error: unknown) => {
      assert.ok(error instanceof PluginUnavailableError);
      assert.match((error as Error).message, /plugin "Gone" is not loaded/);
      return true;
    },
  );
});

test('unload cancels its unpublished picker without touching another owner', async () => {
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
  let releaseFactory: ((definition: { content: string }) => void) | undefined;
  let pickerError: unknown;
  let pickerSettled = false;
  let pickerPromise: Promise<unknown> | undefined;
  const loader = new PluginLoader({
    origin,
    router,
    getToken: () => 'tok',
    openPicker,
    importModule: async () => {
      const api = deckyApiBridge()?.connect(2, 'PendingPicker');
      assert.ok(api);
      return {
        default: () => {
          pickerPromise = api.openFilePicker(0, '/home/deck', true).then(
            (result) => {
              pickerSettled = true;
              return result;
            },
            (error: unknown) => {
              pickerSettled = true;
              pickerError = error;
            },
          );
          return new Promise<{ content: string }>((resolve) => {
            releaseFactory = resolve;
          });
        },
      };
    },
  });

  let otherSettled = false;
  const otherOwner = {};
  const otherPromise = openFilePicker(
    { select: 0, startPath: '/home/deck' },
    {
      list: pendingList,
      document: dom.window.document,
      window: dom.window as unknown as Window,
      owner: otherOwner,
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
    const pending = loader.sync([summary({ name: 'PendingPicker' })]);
    await flush();
    assert.ok(pickerPromise);
    assert.ok(dom.window.document.querySelector('[role="dialog"]'));
    assert.equal(pickerSettled, false);

    loader.unload('PendingPicker');
    await flush();
    await pickerPromise;
    const error = pickerError as Error | undefined;
    assert.equal(pickerSettled, true);
    assert.equal(error?.name, 'AbortError', 'the unloading plugin picker rejects');
    assert.equal(otherSettled, false, 'another owner picker stays open');
    assert.ok(dom.window.document.querySelector('[role="dialog"]'));

    releaseFactory?.({ content: 'late' });
    await pending;
    assert.equal(loader.plugins().length, 0);
  } finally {
    cancelActivePickers();
    await otherPromise;
  }
});

test('releasing a plugin attempt closes only its own DFL modal host', async () => {
  const scope = globalThis as Record<string, unknown>;
  const previousReactDom = scope.SP_REACTDOM;
  const previousActEnvironment = scope.IS_REACT_ACT_ENVIRONMENT;
  scope.SP_REACTDOM = { createRoot };
  scope.IS_REACT_ACT_ENVIRONMENT = true;
  try {
    let failB = false;
    const loader = new PluginLoader({
      origin: 'http://127.0.0.1:1337',
      router: new FakeRouter(),
      getToken: () => 'tok',
      importModule: async (url) => {
        if (url.includes('/plugins/A/')) {
          return { default: () => ({ content: createElement('span', null, 'Plugin A panel') }) };
        }
        if (url.includes('/plugins/B/')) {
          if (failB) throw new Error('plugin B failed to load');
          return { default: () => ({ content: createElement('span', null, 'Plugin B panel') }) };
        }
        throw new Error(`unexpected plugin module ${url}`);
      },
    });
    await loader.sync([summary({ name: 'A' }), summary({ name: 'B' })]);
    const pluginA = loader.plugins().find((plugin) => plugin.name === 'A');
    assert.ok(pluginA, 'plugin A loaded');
    const contentHost = document.createElement('div');
    document.body.append(contentHost);
    const contentRoot = createRoot(contentHost);
    try {
      await act(async () => {
        contentRoot.render(pluginA.definition.content as ReturnType<typeof createElement>);
      });
      const ModalRoot = DFL.ModalRoot as ComponentType<Record<string, unknown>>;
      await act(async () => {
        showModal(createElement(ModalRoot, null, createElement('button', null, 'Plugin A action')));
      });
      assert.ok(document.querySelector('.zerodeck-modal-host'));

      await act(async () => {
        loader.unload('B');
      });
      assert.ok(
        document.querySelector('.zerodeck-modal-host'),
        'unloading plugin B keeps plugin A modal open',
      );

      failB = true;
      await loader.sync([summary({ name: 'A' }), summary({ name: 'B', version: '2.0.0' })]);
      assert.ok(loader.loadErrors().some((error) => error.name === 'B'));
      assert.ok(
        document.querySelector('.zerodeck-modal-host'),
        'failed plugin B load keeps plugin A modal open',
      );

      await act(async () => {
        loader.unload('A');
      });
      assert.equal(document.querySelector('.zerodeck-modal-host'), null);
    } finally {
      await act(async () => {
        contentRoot.unmount();
      });
      contentHost.remove();
    }
  } finally {
    if (previousReactDom === undefined) delete scope.SP_REACTDOM;
    else scope.SP_REACTDOM = previousReactDom;
    if (previousActEnvironment === undefined) delete scope.IS_REACT_ACT_ENVIRONMENT;
    else scope.IS_REACT_ACT_ENVIRONMENT = previousActEnvironment;
  }
});

test('a modal opened during the plugin factory is owned by that attempt and closes on unload', async () => {
  const scope = globalThis as Record<string, unknown>;
  const previousReactDom = scope.SP_REACTDOM;
  const previousActEnvironment = scope.IS_REACT_ACT_ENVIRONMENT;
  scope.SP_REACTDOM = { createRoot };
  scope.IS_REACT_ACT_ENVIRONMENT = true;
  try {
    const ModalRoot = DFL.ModalRoot as ComponentType<Record<string, unknown>>;
    const loader = new PluginLoader({
      origin: 'http://127.0.0.1:1337',
      router: new FakeRouter(),
      getToken: () => 'tok',
      importModule: async (url) => {
        if (!url.includes('/plugins/FactoryModal/')) {
          throw new Error(`unexpected plugin module ${url}`);
        }
        return {
          default: () => {
            showModal(
              createElement(ModalRoot, null, createElement('button', null, 'Factory modal')),
            );
            return { content: createElement('span', null, 'Factory panel') };
          },
        };
      },
    });
    try {
      await act(async () => {
        await loader.sync([summary({ name: 'FactoryModal' })]);
      });
      assert.ok(document.querySelector('.zerodeck-modal-host'));
      await act(async () => {
        loader.unload('FactoryModal');
      });
      assert.equal(document.querySelector('.zerodeck-modal-host'), null);
    } finally {
      loader.dispose();
    }
  } finally {
    if (previousReactDom === undefined) delete scope.SP_REACTDOM;
    else scope.SP_REACTDOM = previousReactDom;
    if (previousActEnvironment === undefined) delete scope.IS_REACT_ACT_ENVIRONMENT;
    else scope.IS_REACT_ACT_ENVIRONMENT = previousActEnvironment;
  }
});

test('a render throw inside a modal owner scope does not leave the owner registered', async () => {
  const scope = globalThis as Record<string, unknown>;
  const previousReactDom = scope.SP_REACTDOM;
  const previousActEnvironment = scope.IS_REACT_ACT_ENVIRONMENT;
  scope.SP_REACTDOM = { createRoot };
  scope.IS_REACT_ACT_ENVIRONMENT = true;
  const ownerA = {};
  const ownerB = {};
  const ErrorBoundary = DFL.ErrorBoundary as ComponentType<{ children?: ReactNode }>;
  const ModalRoot = DFL.ModalRoot as ComponentType<Record<string, unknown>>;
  function Throwing(): never {
    throw new Error('render boom');
  }
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  const originalError = console.error;
  console.error = () => {};
  try {
    await act(async () => {
      root.render(
        createElement(
          Fragment,
          null,
          createElement(
            ErrorBoundary,
            { key: 'b' },
            bindPluginModalOwner(ownerB, createElement('span', null, 'Plugin B')) as ReactNode,
          ),
          createElement(
            ErrorBoundary,
            { key: 'a' },
            bindPluginModalOwner(ownerA, createElement(Throwing)) as ReactNode,
          ),
        ),
      );
    });
    const modal = showModal(
      createElement(ModalRoot, null, createElement('button', null, 'Owned modal')),
    );
    await act(async () => {});
    assert.ok(document.querySelector('.zerodeck-modal-host'));
    closeDflModalHosts(ownerA);
    assert.ok(
      document.querySelector('.zerodeck-modal-host'),
      'the owner whose render threw is not registered',
    );
    closeDflModalHosts(ownerB);
    assert.equal(
      document.querySelector('.zerodeck-modal-host'),
      null,
      'the committed owner remains the fallback',
    );
    modal.Close();
  } finally {
    console.error = originalError;
    await act(async () => {
      root.unmount();
    });
    host.remove();
    if (previousReactDom === undefined) delete scope.SP_REACTDOM;
    else scope.SP_REACTDOM = previousReactDom;
    if (previousActEnvironment === undefined) delete scope.IS_REACT_ACT_ENVIRONMENT;
    else scope.IS_REACT_ACT_ENVIRONMENT = previousActEnvironment;
  }
});
