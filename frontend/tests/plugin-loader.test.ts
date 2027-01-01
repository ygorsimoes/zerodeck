import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';
import type { RouterLike } from '../src/decky/api.ts';
import { PluginLoader, type PluginSummary } from '../src/decky/plugin-loader.ts';

class FakeRouter implements RouterLike {
  calls: Array<{ route: string; args: unknown[] }> = [];

  async call<Args extends unknown[] = [], Return = unknown>(
    route: string,
    ...args: Args
  ): Promise<Return> {
    this.calls.push({ route, args });
    return undefined as Return;
  }

  addEventListener(): unknown {
    return undefined;
  }

  removeEventListener(): void {}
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

function loaderFor(importModule: (url: string) => Promise<{ default?: unknown }>) {
  const router = new FakeRouter();
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule,
  });
  return { loader, router };
}

test('ESM plugins load from the generation URL and dismount once', async () => {
  const urls: string[] = [];
  let dismounts = 0;
  const { loader } = loaderFor(async (url) => {
    urls.push(url);
    return {
      default: () => ({
        content: 'panel',
        onDismount: () => {
          dismounts += 1;
        },
      }),
    };
  });

  await loader.sync([summary()]);
  assert.equal(loader.plugins().length, 1);
  assert.match(urls[0], /\/plugins\/Demo\/dist\/index\.js\?generation=1\.2\.3-1-0$/);

  loader.unload('Demo');
  assert.equal(dismounts, 1);
  assert.equal(loader.plugins().length, 0);
});

test('legacy IIFE plugins receive the legacy API object', async () => {
  const { loader, router } = loaderFor(async () => {
    throw new Error('ESM import must not be used for legacy plugins');
  });
  const loaderWithFetch = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      throw new Error('unexpected ESM import');
    },
    fetchText: async (url, headers) => {
      assert.match(url, /\/plugins\/Old\/frontend_bundle$/);
      assert.equal(headers['X-Decky-Auth'], 'tok');
      return '((api) => ({ content: typeof api.callPluginMethod }))';
    },
  });

  await loaderWithFetch.sync([summary({ name: 'Old', version: null, load_type: 0 })]);
  assert.equal(loaderWithFetch.plugins()[0]?.definition.content, 'function');
  assert.equal(loader.plugins().length, 0);
});

test('one failing plugin does not prevent the others from loading', async () => {
  const { loader } = loaderFor(async (url) => {
    if (url.includes('Bad')) throw new Error('load failed');
    return { default: () => ({ content: 'ok' }) };
  });

  await loader.sync([summary({ name: 'Bad' }), summary({ name: 'Good' })]);
  assert.deepEqual(
    loader.plugins().map((plugin) => plugin.name),
    ['Good'],
  );
  assert.deepEqual(loader.loadErrors(), [{ name: 'Bad', error: 'Error: load failed' }]);
});

test('sync unloads disabled plugins and keeps unchanged ones untouched', async () => {
  const urls: string[] = [];
  const { loader } = loaderFor(async (url) => {
    urls.push(url);
    return { default: () => ({ content: 'ok' }) };
  });

  await loader.sync([summary()]);
  await loader.sync([summary()]);
  assert.equal(urls.length, 1);

  await loader.sync([summary({ disabled: true })]);
  assert.equal(loader.plugins().length, 0);
});

test('reload uses a fresh generation URL', async () => {
  const urls: string[] = [];
  const { loader } = loaderFor(async (url) => {
    urls.push(url);
    return { default: () => ({ content: 'ok' }) };
  });

  await loader.sync([summary()]);
  await loader.reload('Demo');
  assert.equal(urls.length, 2);
  assert.match(urls[1], /generation=1\.2\.3-1-1$/);
});

test('a load that finishes after disable never runs its factory', async () => {
  let resolveImport: ((value: { default?: () => { content: string } }) => void) | undefined;
  const importPromise = new Promise<{ default?: () => { content: string } }>((resolve) => {
    resolveImport = resolve;
  });
  let factories = 0;
  const { loader } = loaderFor(() => importPromise);

  const firstLoad = loader.sync([summary()]);
  await loader.sync([summary({ disabled: true })]);
  resolveImport?.({
    default: () => {
      factories += 1;
      return { content: 'late' };
    },
  });
  await firstLoad;

  assert.equal(loader.plugins().length, 0);
  assert.equal(factories, 0, 'a disabled plugin must not run its stale factory');
});

test('legacy IIFE bundles may end with a semicolon and source map comment', async () => {
  const { loader, router } = loaderFor(async () => {
    throw new Error('ESM import must not be used for legacy plugins');
  });
  const legacyLoader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    importModule: async () => {
      throw new Error('unexpected ESM import');
    },
    fetchText: async () =>
      '((api) => ({ content: typeof api.callPluginMethod }));\n//# sourceMappingURL=index.js.map\n',
  });

  await legacyLoader.sync([summary({ name: 'Old', version: null, load_type: 0 })]);
  assert.equal(legacyLoader.plugins()[0]?.definition.content, 'function');
  assert.equal(loader.plugins().length, 0);
});

test('concurrent syncs initialise one plugin factory once', async () => {
  const calls: string[] = [];
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const { loader } = loaderFor(async (_url) => {
    calls.push('import');
    await gate;
    return {
      default: () => {
        calls.push('factory');
        return { content: 'ok' };
      },
    };
  });

  const first = loader.sync([summary()]);
  const second = loader.sync([summary()]);
  release?.();
  await Promise.all([first, second]);

  assert.deepEqual(calls, ['import', 'factory']);
  assert.equal(loader.plugins().length, 1);
});

test('a plugin disabled while importing never runs its factory', async () => {
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  let factories = 0;
  const { loader } = loaderFor(async () => {
    await gate;
    return {
      default: () => {
        factories += 1;
        return { content: 'late' };
      },
    };
  });

  const pending = loader.sync([summary()]);
  await loader.sync([summary({ disabled: true })]);
  release?.();
  await pending;

  assert.equal(factories, 0, 'the stale import must not run its factory');
  assert.equal(loader.plugins().length, 0);
});

test('disposing the loader cancels an in-flight load and drops its listeners', async () => {
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  let factories = 0;
  const { loader } = loaderFor(async () => {
    await gate;
    return {
      default: () => {
        factories += 1;
        return { content: 'late' };
      },
    };
  });

  const pending = loader.sync([summary()]);
  loader.dispose();
  release?.();
  await pending;

  assert.equal(factories, 0, 'a disposed loader must not run a stale factory');
  assert.equal(loader.plugins().length, 0);
  assert.deepEqual(loader.pluginSummaries(), []);
});

test('legacy plugins can open the picker through their compatibility API', async () => {
  const { router } = loaderFor(async () => ({ default: () => ({}) }));
  const requests: unknown[] = [];
  const loader = new PluginLoader({
    origin: 'http://127.0.0.1:1337',
    router,
    getToken: () => 'tok',
    openPicker: async (request) => {
      requests.push(request);
      return { path: '/home/deck/plugin.zip', realpath: '/home/deck/plugin.zip' };
    },
    importModule: async () => {
      throw new Error('unexpected ESM import');
    },
    fetchText: async () =>
      '((api) => ({ content: api.openFilePicker("/home/deck", true).then((r) => r.path) }))',
  });

  await loader.sync([summary({ name: 'Old', version: null, load_type: 0 })]);
  const result = await (loader.plugins()[0]?.definition.content as Promise<string>);
  assert.equal(result, '/home/deck/plugin.zip');
  assert.deepEqual(requests, [
    {
      select: 0,
      startPath: '/home/deck',
      includeFiles: true,
      includeFolders: true,
      filter: undefined,
      extensions: undefined,
      showHiddenFiles: undefined,
      allowAllFiles: undefined,
      max: undefined,
    },
  ]);
});

test('applying a snapshot is immediate while its imports are still running', async () => {
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const { loader } = loaderFor(async () => {
    await gate;
    return { default: () => ({ content: 'late' }) };
  });

  const applied = loader.applyInventory([summary()]);
  // The desired state is visible before the import finishes, so a later event is not blocked.
  assert.deepEqual(
    loader.pluginSummaries().map((item) => item.name),
    ['Demo'],
  );
  assert.equal(loader.plugins().length, 0);

  release?.();
  await applied;
  assert.equal(loader.plugins().length, 1);
});

test('a finished plugin is published before a slower sibling finishes importing', async () => {
  let releaseSlow: (() => void) | undefined;
  const slowGate = new Promise<void>((resolve) => {
    releaseSlow = resolve;
  });
  const { loader } = loaderFor(async (url) => {
    const name = new URL(url).pathname.split('/')[2];
    if (name === 'Slow') await slowGate;
    return { default: () => ({ content: name }) };
  });
  const published: string[][] = [];
  loader.subscribe(() => {
    published.push(loader.plugins().map((plugin) => plugin.name));
  });

  const applied = loader.applyInventory([summary({ name: 'Slow' }), summary({ name: 'Fast' })]);
  // Let the fast import settle while the slow one is still pending.
  await new Promise((resolve) => setImmediate(resolve));

  assert.deepEqual(
    published.at(-1),
    ['Fast'],
    'a plugin that finished loading must not wait for a slower sibling',
  );
  releaseSlow?.();
  await applied;
  assert.deepEqual(
    loader
      .plugins()
      .map((plugin) => plugin.name)
      .sort(),
    ['Fast', 'Slow'],
  );
});

test('re-enabling a plugin during its import loads it instead of leaving it empty', async () => {
  let releaseFirst: (() => void) | undefined;
  const firstGate = new Promise<void>((resolve) => {
    releaseFirst = resolve;
  });
  let imports = 0;
  const { loader } = loaderFor(async () => {
    imports += 1;
    if (imports === 1) await firstGate;
    return { default: () => ({ content: `load-${imports}` }) };
  });

  const enabled = loader.applyInventory([summary()]);
  const disabled = loader.applyInventory([summary({ disabled: true })]);
  const reenabled = loader.applyInventory([summary()]);
  releaseFirst?.();
  await Promise.all([enabled, disabled, reenabled]);

  assert.equal(imports, 2, 'the re-enable must start a fresh import');
  assert.equal(loader.plugins().length, 1);
  assert.equal(loader.plugins()[0]?.definition.content, 'load-2');
});

test('a disable event wins over an import that is still running', async () => {
  let release: (() => void) | undefined;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  let factories = 0;
  const { loader } = loaderFor(async () => {
    await gate;
    return {
      default: () => {
        factories += 1;
        return { content: 'stale' };
      },
    };
  });

  const first = loader.applyInventory([summary()]);
  const disabled = loader.applyInventory([summary({ disabled: true })]);
  release?.();
  await Promise.all([first, disabled]);

  assert.equal(factories, 0, 'a disabled plugin must not run its factory');
  assert.equal(loader.plugins().length, 0);
});

test('a new artifact revision reloads a plugin whose version did not change', async () => {
  const urls: string[] = [];
  const { loader } = loaderFor(async (url) => {
    urls.push(url);
    return { default: () => ({ content: `load-${urls.length}` }) };
  });

  await loader.sync([summary({ revision: 'r1' })]);
  await loader.sync([summary({ revision: 'r1' })]);
  assert.equal(urls.length, 1, 'an unchanged revision must not reload');

  await loader.sync([summary({ revision: 'r2' })]);
  assert.equal(urls.length, 2, 'a reinstalled artifact must reload');
  assert.match(urls[1], /generation=r2-0$/);
  assert.equal(loader.plugins()[0]?.definition.content, 'load-2');
});

test('plugin snapshot identity is cached until relevant content or order changes', async () => {
  const { loader } = loaderFor(async (url) => ({
    default: () => ({ content: url }),
  }));
  const initial = loader.snapshot();
  assert.equal(loader.snapshot(), initial, 'unchanged snapshot keeps its identity');
  assert.deepEqual(initial.plugins, []);
  assert.deepEqual(initial.summaries, []);
  assert.deepEqual(initial.errors, []);

  const notifications: number[] = [];
  loader.subscribe(() => notifications.push(loader.snapshot().summaries.length));

  await loader.sync([summary({ name: 'A' }), summary({ name: 'B' })]);
  const loadedSnapshot = loader.snapshot();
  assert.notEqual(loadedSnapshot, initial);
  assert.deepEqual(
    loadedSnapshot.summaries.map((item) => item.name),
    ['A', 'B'],
  );
  assert.equal(loadedSnapshot.plugins.length, 2);
  assert.ok(notifications.length >= 1);
  const notificationsAfterLoad = notifications.length;

  await loader.sync([summary({ name: 'A' }), summary({ name: 'B' })]);
  assert.equal(loader.snapshot(), loadedSnapshot, 'a no-op sync keeps the cached snapshot');
  assert.equal(notifications.length, notificationsAfterLoad, 'a no-op sync must not notify');

  await loader.sync([summary({ name: 'B' }), summary({ name: 'A' })]);
  const reordered = loader.snapshot();
  assert.notEqual(reordered, loadedSnapshot);
  assert.deepEqual(
    reordered.summaries.map((item) => item.name),
    ['B', 'A'],
  );
  assert.equal(
    notifications.length,
    notificationsAfterLoad + 1,
    'an order change notifies subscribers once',
  );

  // Public methods preserve their copy semantics while sharing the cached derivation.
  const summaries = loader.pluginSummaries();
  summaries.push(summary({ name: 'Mutated' }));
  const plugins = loader.plugins();
  plugins.pop();
  assert.equal(loader.pluginSummaries().length, 2);
  assert.equal(loader.plugins().length, 2);
});

test('plugin snapshot reflects load errors and recovers without redundant maps', async () => {
  let fail = true;
  const { loader } = loaderFor(async (url) => {
    if (fail && url.includes('Broken')) throw new Error('load failed');
    return { default: () => ({ content: 'ok' }) };
  });
  await loader.sync([summary({ name: 'Broken' }), summary({ name: 'Good' })]);
  const broken = loader.snapshot();
  assert.deepEqual(
    broken.plugins.map((plugin) => plugin.name),
    ['Good'],
  );
  assert.deepEqual(broken.errors, [{ name: 'Broken', error: 'Error: load failed' }]);
  assert.deepEqual(loader.loadErrors(), broken.errors);

  fail = false;
  await loader.sync([summary({ name: 'Broken' }), summary({ name: 'Good' })]);
  const fixed = loader.snapshot();
  assert.notEqual(fixed, broken);
  assert.deepEqual(fixed.plugins.map((plugin) => plugin.name).sort(), ['Broken', 'Good']);
  assert.deepEqual(fixed.errors, []);
});

test('a non-loadable plugin never imports, dismounts when blocked, and ignores reload', async () => {
  let imports = 0;
  let dismounts = 0;
  const { loader } = loaderFor(async () => {
    imports += 1;
    return {
      default: () => ({
        content: 'panel',
        onDismount: () => {
          dismounts += 1;
        },
      }),
    };
  });

  await loader.sync([summary()]);
  assert.equal(loader.plugins().length, 1);
  assert.equal(imports, 1);

  await loader.sync([summary({ loadable: false })]);
  assert.equal(loader.plugins().length, 0);
  assert.equal(dismounts, 1);
  assert.equal(loader.pluginSummaries()[0]?.loadable, false);

  await loader.reload('Demo');
  assert.equal(imports, 1, 'reload must not import a non-loadable plugin');
  await loader.sync([summary({ loadable: false })]);
  assert.equal(imports, 1);
});

test('a safe-mode inventory from an empty state never imports or runs factories', async () => {
  let imports = 0;
  let factories = 0;
  const { loader } = loaderFor(async () => {
    imports += 1;
    return {
      default: () => {
        factories += 1;
        return { content: 'panel' };
      },
    };
  });
  await loader.sync([summary({ loadable: false })]);
  assert.equal(imports, 0);
  assert.equal(factories, 0);
  assert.deepEqual(loader.plugins(), []);
  assert.equal(loader.pluginSummaries().length, 1);
});
