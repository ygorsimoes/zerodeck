// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';

function installDom(): JSDOM {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
    ['HTMLButtonElement', dom.window.HTMLButtonElement],
    ['CustomEvent', dom.window.CustomEvent],
    ['KeyboardEvent', dom.window.KeyboardEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  return dom;
}

function deferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
}

function summary(name: string, overrides: Record<string, unknown> = {}) {
  return {
    name,
    version: '1.0.0',
    load_type: 1,
    disabled: false,
    loadable: true,
    passive: false,
    state: 'Running',
    ...overrides,
  };
}

function createLoader(initial: Array<Record<string, unknown>>) {
  let snapshot = {
    plugins: [],
    summaries: initial,
    errors: [] as Array<{ name: string; error: string }>,
  };
  const listeners = new Set<() => void>();
  let stale = 0;
  return {
    snapshot: () => snapshot,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    plugins: () => snapshot.plugins,
    pluginSummaries: () => snapshot.summaries,
    loadErrors: () => snapshot.errors,
    markInventoryStale: () => {
      stale += 1;
    },
    staleCalls: () => stale,
    listenerCount: () => listeners.size,
    setSummaries: (summaries: Array<Record<string, unknown>>) => {
      snapshot = { ...snapshot, summaries };
      for (const listener of [...listeners]) listener();
    },
    setSummariesUnnotified: (summaries: Array<Record<string, unknown>>) => {
      snapshot = { ...snapshot, summaries };
    },
  };
}

function createRouter() {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  const handlers = new Map<string, (...args: unknown[]) => unknown>();
  return {
    calls,
    setHandler(route: string, handler: (...args: unknown[]) => unknown) {
      handlers.set(route, handler);
    },
    call: async (route: string, ...args: unknown[]) => {
      calls.push({ route, args });
      const handler = handlers.get(route);
      if (handler) return await handler(...args);
      if (route === 'zerodeck/health') return [];
      if (route === 'zerodeck/update_status') {
        return {
          installed: {
            version: '0.1.7',
            build_id: 'build-a',
            safe_mode: false,
            python_host_ready: true,
          },
          update: { outcome: 'never' },
        };
      }
      return [];
    },
    isConnected: () => true,
    subscribeConnection: () => () => {},
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };
}

async function mountApp(options: {
  loader?: ReturnType<typeof createLoader>;
  router?: ReturnType<typeof createRouter>;
  openPicker?: (request: unknown) => Promise<{ path: string; realpath: string }>;
  confirm?: (message: string) => boolean | Promise<boolean>;
}) {
  const dom = installDom();
  const loader = options.loader ?? createLoader([summary('Demo')]);
  const router = options.router ?? createRouter();
  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamApp, {
        router: router as never,
        loader: loader as never,
        origin: 'http://127.0.0.1:1337',
        getToken: () => 'tok',
        ...(options.openPicker ? { openPicker: options.openPicker as never } : {}),
        ...(options.confirm ? { confirm: options.confirm } : {}),
      }),
    );
  });
  const run = async (action: () => void | Promise<void>) => {
    await act(async () => {
      await action();
      await flush();
    });
  };
  return { dom, document: dom.window.document, window: dom.window, loader, router, root, run };
}

function buttonByText(document: Document, text: string): HTMLButtonElement {
  const button = [...document.querySelectorAll('button')].find((candidate) =>
    candidate.textContent?.includes(text),
  );
  assert.ok(button instanceof HTMLButtonElement, `expected a button containing ${text}`);
  return button;
}

function openPanel(app: Awaited<ReturnType<typeof mountApp>>): Promise<void> {
  return app.run(() => {
    const toggle = app.document.querySelector('[data-testid="zerodeck-qam-toggle"]');
    assert.ok(toggle instanceof HTMLButtonElement);
    toggle.click();
  });
}

function selectPlugin(app: Awaited<ReturnType<typeof mountApp>>, name: string): Promise<void> {
  return app.run(() => {
    const row = app.document.querySelector(`[aria-label^="Open ${name},"]`);
    assert.ok(row instanceof HTMLButtonElement);
    row.click();
  });
}

test('concurrent enable A and reload B keep busy and error state independent', async () => {
  const originalError = console.error;
  console.error = () => {};
  const alpha = deferred();
  const beta = deferred();
  const router = createRouter();
  router.setHandler('loader/enable_plugin', () => alpha.promise);
  router.setHandler('loader/reload_plugin', () => beta.promise);
  const loader = createLoader([summary('Alpha', { disabled: true }), summary('Beta')]);
  const app = await mountApp({ loader, router });
  try {
    await openPanel(app);
    await selectPlugin(app, 'Alpha');
    await app.run(() => {
      buttonByText(app.document, 'Enable').click();
    });
    assert.ok(buttonByText(app.document, 'Working…'), 'Alpha shows its pending action');
    assert.equal(buttonByText(app.document, 'Enable').disabled, false);
    assert.equal(buttonByText(app.document, 'Enable').getAttribute('aria-disabled'), 'true');

    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[aria-label="Back to plugins"]')?.click();
    });
    await selectPlugin(app, 'Beta');
    await app.run(() => {
      buttonByText(app.document, 'Reload').click();
    });
    assert.ok(buttonByText(app.document, 'Working…'), 'Beta shows its own pending reload');

    await app.run(async () => {
      beta.reject(new Error('reload boom'));
      await beta.promise.catch(() => {});
    });
    const betaError = app.document.querySelector('[data-testid="zerodeck-action-error"]');
    assert.ok(betaError, 'Beta displays its own action error');
    assert.match(betaError.textContent ?? '', /Beta: Error: reload boom/);

    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[aria-label="Back to plugins"]')?.click();
    });
    await selectPlugin(app, 'Alpha');
    assert.ok(
      buttonByText(app.document, 'Working…'),
      'Beta settling must not clear Alpha busy state',
    );
    assert.equal(
      app.document.querySelector('[data-testid="zerodeck-action-error"]'),
      null,
      'Beta error must not leak into Alpha detail',
    );

    await app.run(async () => {
      alpha.resolve();
      await alpha.promise;
    });
    assert.equal(buttonByText(app.document, 'Reload').textContent, 'Reload');
    assert.equal(app.document.querySelector('[data-testid="zerodeck-action-error"]'), null);
    assert.equal(router.calls.filter((call) => call.route === 'loader/enable_plugin').length, 1);
    assert.equal(router.calls.filter((call) => call.route === 'loader/reload_plugin').length, 1);
  } finally {
    await app.run(() => app.root.unmount());
    console.error = originalError;
  }
});

test('duplicate local install is ignored while the picker is open', async () => {
  const picker = deferred<{ path: string; realpath: string }>();
  let pickerCalls = 0;
  const router = createRouter();
  router.setHandler('loader/install_plugin', () => undefined);
  const app = await mountApp({
    router,
    openPicker: () => {
      pickerCalls += 1;
      return picker.promise;
    },
  });
  try {
    await openPanel(app);
    const install = app.document.querySelector('[data-testid="zerodeck-install-local"]');
    assert.ok(install instanceof HTMLButtonElement);
    await app.run(() => {
      install.click();
      install.click();
    });
    await app.run(() => {
      install.click();
    });
    assert.equal(pickerCalls, 1, 'only one picker opens for duplicate install clicks');

    await app.run(async () => {
      picker.resolve({ path: '/home/deck/demo.zip', realpath: '/home/deck/demo.zip' });
      await picker.promise;
    });
    const installs = router.calls.filter((call) => call.route === 'loader/install_plugin');
    assert.equal(installs.length, 1, 'the install RPC is sent once');
    assert.equal(installs[0]?.args[0], '/home/deck/demo.zip');
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('a late action after unmount does not mark inventory stale or mutate the loader', async () => {
  const pending = deferred();
  const router = createRouter();
  router.setHandler('loader/reload_plugin', () => pending.promise);
  const loader = createLoader([summary('Demo')]);
  const app = await mountApp({ loader, router });
  await openPanel(app);
  await selectPlugin(app, 'Demo');
  await app.run(() => {
    buttonByText(app.document, 'Reload').click();
  });
  assert.equal(router.calls.filter((call) => call.route === 'loader/reload_plugin').length, 1);
  const staleBeforeUnmount = loader.staleCalls();

  await app.run(() => app.root.unmount());
  assert.equal(loader.listenerCount(), 0, 'unmount releases the loader subscription');
  await act(async () => {
    pending.resolve();
    await pending.promise;
    await flush();
  });
  assert.equal(
    loader.staleCalls(),
    staleBeforeUnmount,
    'late completion after unmount must not mark inventory stale',
  );
  assert.equal(loader.listenerCount(), 0);
});
