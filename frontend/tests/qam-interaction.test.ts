// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';

test('clicking the ordering control invokes the callback with the selected plugin', async () => {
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
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }

  const { createRoot } = await import('react-dom/client');
  const { QamView } = await import('../src/qam/view.ts');
  const moves: Array<[string, -1 | 1]> = [];
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamView, {
        open: true,
        selected: 'Demo',
        errors: [],
        cefState: 'active',
        plugins: [
          { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
          { name: 'Other', version: '1.0', state: 'Running', disabled: false },
        ],
        onToggleOpen: () => {},
        onSelect: () => {},
        onTogglePlugin: () => {},
        onReload: () => {},
        onMove: (name: string, direction: -1 | 1) => {
          moves.push([name, direction]);
        },
      }),
    );
  });

  const button = dom.window.document.querySelector('[aria-label="Move Demo down"]');
  assert.ok(button instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (button as HTMLButtonElement).click();
  });
  assert.deepEqual(moves, [['Demo', 1]]);
  await act(async () => {
    root.unmount();
  });
});

function BoomPanel(): never {
  throw new Error('panel exploded');
}

async function mount(
  props: Record<string, unknown>,
): Promise<{ dom: JSDOM; root: { unmount: () => void } }> {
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
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  const { createRoot } = await import('react-dom/client');
  const { QamView } = await import('../src/qam/view.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamView, {
        open: true,
        selected: null,
        errors: [],
        cefState: 'active',
        plugins: [],
        onToggleOpen: () => {},
        onSelect: () => {},
        onTogglePlugin: () => {},
        onReload: () => {},
        onMove: () => {},
        ...props,
      } as never),
    );
  });
  return { dom, root };
}

test('selecting a plugin row invokes the callback with its name', async () => {
  const selected: string[] = [];
  const { dom, root } = await mount({
    plugins: [
      { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
      { name: 'Other', version: '1.0', state: 'Running', disabled: false },
    ],
    onSelect: (name: string) => selected.push(name),
  });
  const row = dom.window.document.querySelector('[aria-label="Open Other, Running"]');
  assert.ok(row instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (row as HTMLButtonElement).click();
  });
  assert.deepEqual(selected, ['Other']);
  await act(async () => root.unmount());
});

test('the close control invokes the toggle callback', async () => {
  let closed = 0;
  const { dom, root } = await mount({ onToggleOpen: () => (closed += 1) });
  const close = dom.window.document.querySelector('[aria-label="Close ZeroDeck menu"]');
  assert.ok(close instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (close as HTMLButtonElement).click();
  });
  assert.equal(closed, 1);
  await act(async () => root.unmount());
});

test('a busy plugin disables its actions and reports progress', async () => {
  const { dom, root } = await mount({
    selected: 'Demo',
    busy: 'Demo',
    plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
  });
  const buttons = [...dom.window.document.querySelectorAll('button')];
  const reload = buttons.find((button) => button.textContent?.includes('Working…'));
  assert.ok(reload, 'the reload control shows progress');
  assert.equal((reload as HTMLButtonElement).disabled, false);
  assert.equal(reload.getAttribute('aria-disabled'), 'true');
  assert.equal(reload.getAttribute('aria-busy'), 'true');
  const move = dom.window.document.querySelector('[aria-label="Move Demo down"]');
  assert.equal((move as HTMLButtonElement).disabled, true);
  await act(async () => root.unmount());
});

test('a throwing plugin panel is contained by the error boundary', async () => {
  const originalError = console.error;
  console.error = () => {};
  try {
    const { dom, root } = await mount({
      selected: 'Demo',
      plugins: [
        {
          name: 'Demo',
          version: '1.0',
          state: 'Running',
          disabled: false,
          content: createElement(BoomPanel),
        },
      ],
    });
    const fallback = dom.window.document.querySelector(
      '[data-testid="zerodeck-plugin-render-error"]',
    );
    assert.ok(fallback, 'the boundary renders its fallback');
    assert.match(fallback.textContent ?? '', /Frontend failed/);
    await act(async () => root.unmount());
  } finally {
    console.error = originalError;
  }
});

test('QamApp does not steal focus on initial closed mount and ignores Escape when closed', async () => {
  const dom = new JSDOM(
    '<!doctype html><html><body><button id="steam-item">Steam</button><div id="root"></div></body></html>',
    { url: 'http://127.0.0.1/' },
  );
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

  const steamBtn = dom.window.document.getElementById('steam-item') as HTMLButtonElement;
  steamBtn.focus();
  assert.equal(dom.window.document.activeElement, steamBtn);

  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const fakeLoader = {
    subscribe: () => () => {},
    plugins: () => [],
    loadErrors: () => [],
    pluginSummaries: () => [],
    markInventoryStale: () => {},
  };
  const fakeRouter = {
    call: async () => [],
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };

  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamApp, {
        router: fakeRouter as never,
        loader: fakeLoader as never,
        origin: 'http://127.0.0.1:1337',
        getToken: () => 'tok',
      }),
    );
  });

  assert.equal(
    dom.window.document.activeElement,
    steamBtn,
    'initial closed mount must not steal focus onto the ZeroDeck toggle',
  );

  await act(async () => {
    dom.window.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Escape' }));
  });
  assert.equal(
    dom.window.document.activeElement,
    steamBtn,
    'pressing Escape while closed must not steal focus',
  );

  await act(async () => root.unmount());
});

function qamSummary(name: string, overrides: Record<string, unknown> = {}) {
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

function appDeferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function createFakeLoader(initial: Array<Record<string, unknown>>) {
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
  };
}

function createFakeRouter() {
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
      if (route === 'zerodeck/update_status') return { update: { outcome: 'never' } };
      return [];
    },
    isConnected: () => true,
    subscribeConnection: () => () => {},
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };
}

function installQamAppDom(): { dom: JSDOM; restore: () => void } {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  const names = [
    'window',
    'document',
    'navigator',
    'HTMLElement',
    'HTMLButtonElement',
    'CustomEvent',
    'KeyboardEvent',
    'IS_REACT_ACT_ENVIRONMENT',
  ] as const;
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const name of names) previous.set(name, Object.getOwnPropertyDescriptor(scope, name));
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
  return {
    dom,
    restore: () => {
      for (const name of names) {
        const descriptor = previous.get(name);
        if (descriptor) Object.defineProperty(scope, name, descriptor);
        else delete scope[name];
      }
    },
  };
}

async function mountQamApp(
  options: {
    loader?: ReturnType<typeof createFakeLoader>;
    router?: ReturnType<typeof createFakeRouter>;
    openPicker?: (request: unknown) => Promise<{ path: string; realpath: string }>;
    confirm?: (message: string) => boolean | Promise<boolean>;
  } = {},
) {
  const { dom, restore } = installQamAppDom();
  const loader = options.loader ?? createFakeLoader([qamSummary('Demo')]);
  const router = options.router ?? createFakeRouter();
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
      await new Promise((resolve) => setImmediate(resolve));
    });
  };
  const findButton = (text: string): HTMLButtonElement => {
    const button = [...dom.window.document.querySelectorAll('button')].find((candidate) =>
      candidate.textContent?.includes(text),
    );
    assert.ok(button instanceof dom.window.HTMLButtonElement, `expected button ${text}`);
    return button as HTMLButtonElement;
  };
  const openPanel = () =>
    run(() => {
      const toggle = dom.window.document.querySelector('[data-testid="zerodeck-qam-toggle"]');
      assert.ok(toggle instanceof dom.window.HTMLButtonElement);
      (toggle as HTMLButtonElement).click();
    });
  const selectPlugin = (name: string) =>
    run(() => {
      const row = dom.window.document.querySelector(`[aria-label^="Open ${name},"]`);
      assert.ok(row instanceof dom.window.HTMLButtonElement);
      (row as HTMLButtonElement).click();
    });
  const unmount = async () => {
    await run(() => root.unmount());
    restore();
  };
  return {
    dom,
    document: dom.window.document,
    loader,
    router,
    root,
    run,
    findButton,
    openPanel,
    selectPlugin,
    unmount,
  };
}

test('QamApp keeps concurrent plugin busy and error state independent', async () => {
  const originalError = console.error;
  console.error = () => {};
  const alpha = appDeferred();
  const beta = appDeferred();
  const router = createFakeRouter();
  router.setHandler('loader/enable_plugin', () => alpha.promise);
  router.setHandler('loader/reload_plugin', () => beta.promise);
  const loader = createFakeLoader([qamSummary('Alpha', { disabled: true }), qamSummary('Beta')]);
  const app = await mountQamApp({ loader, router });
  try {
    await app.openPanel();
    await app.selectPlugin('Alpha');
    await app.run(() => app.findButton('Enable').click());
    assert.ok(app.document.body.textContent?.includes('Working…'));
    assert.equal(app.findButton('Enable').disabled, false);
    assert.equal(app.findButton('Enable').getAttribute('aria-disabled'), 'true');
    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[aria-label="Back to plugins"]')?.click();
    });
    await app.selectPlugin('Beta');
    await app.run(() => app.findButton('Reload').click());
    await app.run(async () => {
      beta.reject(new Error('reload boom'));
      await beta.promise.catch(() => {});
    });
    const betaError = app.document.querySelector('[data-testid="zerodeck-action-error"]');
    assert.match(betaError?.textContent ?? '', /Beta: Error: reload boom/);
    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[aria-label="Back to plugins"]')?.click();
    });
    await app.selectPlugin('Alpha');
    assert.ok(app.findButton('Working…'), 'Alpha stays busy after Beta settles');
    assert.equal(app.document.querySelector('[data-testid="zerodeck-action-error"]'), null);
    await app.run(async () => {
      alpha.resolve();
      await alpha.promise;
    });
    assert.equal(app.findButton('Reload').textContent, 'Reload');
  } finally {
    await app.unmount();
    console.error = originalError;
  }
});

test('QamApp ignores duplicate install and late actions after unmount', async () => {
  const picker = appDeferred<{ path: string; realpath: string }>();
  let pickerCalls = 0;
  const router = createFakeRouter();
  const app = await mountQamApp({
    router,
    openPicker: () => {
      pickerCalls += 1;
      return picker.promise;
    },
  });
  try {
    await app.openPanel();
    const install = app.document.querySelector('[data-testid="zerodeck-install-local"]');
    assert.ok(install instanceof app.dom.window.HTMLButtonElement);
    const installButton = install as HTMLButtonElement;
    await app.run(() => {
      installButton.click();
      installButton.click();
    });
    await app.run(() => installButton.click());
    assert.equal(pickerCalls, 1);
    await app.run(async () => {
      picker.resolve({ path: '/home/deck/demo.zip', realpath: '/home/deck/demo.zip' });
      await picker.promise;
    });
    assert.equal(router.calls.filter((call) => call.route === 'loader/install_plugin').length, 1);
  } finally {
    await app.unmount();
  }

  const pending = appDeferred();
  const reloadRouter = createFakeRouter();
  reloadRouter.setHandler('loader/reload_plugin', () => pending.promise);
  const loader = createFakeLoader([qamSummary('Demo')]);
  const second = await mountQamApp({ loader, router: reloadRouter });
  await second.openPanel();
  await second.selectPlugin('Demo');
  await second.run(() => second.findButton('Reload').click());
  const staleBefore = loader.staleCalls();
  await second.unmount();
  assert.equal(loader.listenerCount(), 0);
  await act(async () => {
    pending.resolve();
    await pending.promise;
    await new Promise((resolve) => setImmediate(resolve));
  });
  assert.equal(loader.staleCalls(), staleBefore);
});

test('QamApp uninstall uses the Dialog, restores focus and closes through the back stack', async () => {
  const originalConfirm = globalThis.confirm;
  let confirmCalls = 0;
  globalThis.confirm = (() => {
    confirmCalls += 1;
    throw new Error('globalThis.confirm must not be used');
  }) as typeof confirm;
  const app = await mountQamApp();
  try {
    await app.openPanel();
    await app.selectPlugin('Demo');
    const uninstall = app.document.querySelector('[data-testid="zerodeck-uninstall-plugin"]');
    assert.ok(uninstall instanceof app.dom.window.HTMLButtonElement);
    const uninstallButton = uninstall as HTMLButtonElement;
    uninstallButton.focus();
    await app.run(() => uninstallButton.click());
    const dialog = app.document.querySelector('[role="dialog"]');
    assert.ok(dialog);
    assert.match(dialog.textContent ?? '', /Remove plugin Demo\?/);
    assert.equal(confirmCalls, 0);
    assert.equal(app.document.activeElement?.textContent, 'Cancel');

    await app.run(() => {
      app.dom.window.dispatchEvent(
        new app.dom.window.KeyboardEvent('keydown', {
          key: 'Escape',
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'));
    assert.equal(app.document.activeElement, uninstallButton);

    await app.run(() => {
      app.dom.window.dispatchEvent(new app.dom.window.CustomEvent('zerodeck:qam-back'));
    });
    assert.equal(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'), null);
  } finally {
    await app.unmount();
    globalThis.confirm = originalConfirm;
  }
});

test('QamApp confirmation sends uninstall once and keeps the injected confirm seam', async () => {
  const router = createFakeRouter();
  const app = await mountQamApp({ router });
  try {
    await app.openPanel();
    await app.selectPlugin('Demo');
    const uninstall = app.document.querySelector('[data-testid="zerodeck-uninstall-plugin"]');
    assert.ok(uninstall instanceof app.dom.window.HTMLButtonElement);
    await app.run(() => (uninstall as HTMLButtonElement).click());
    const confirm = app.document.querySelector('[data-testid="zerodeck-confirm-confirm"]');
    assert.ok(confirm instanceof app.dom.window.HTMLButtonElement);
    await app.run(() => {
      (confirm as HTMLButtonElement).click();
      (confirm as HTMLButtonElement).click();
    });
    const uninstalls = router.calls.filter((call) => call.route === 'loader/uninstall_plugin');
    assert.equal(uninstalls.length, 1);
    assert.deepEqual(uninstalls[0]?.args, ['Demo']);
  } finally {
    await app.unmount();
  }

  const injected: string[] = [];
  const injectedRouter = createFakeRouter();
  const second = await mountQamApp({
    router: injectedRouter,
    confirm: (message) => {
      injected.push(message);
      return true;
    },
  });
  try {
    await second.openPanel();
    await second.selectPlugin('Demo');
    const uninstall = second.document.querySelector('[data-testid="zerodeck-uninstall-plugin"]');
    assert.ok(uninstall instanceof second.dom.window.HTMLButtonElement);
    await second.run(() => (uninstall as HTMLButtonElement).click());
    assert.deepEqual(injected, ['Remove plugin Demo?']);
    assert.equal(second.document.querySelector('[role="dialog"]'), null);
    assert.deepEqual(
      injectedRouter.calls
        .filter((call) => call.route === 'loader/uninstall_plugin')
        .map((call) => call.args),
      [['Demo']],
    );
  } finally {
    await second.unmount();
  }
});
