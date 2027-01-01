// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';

import { createQamVisibilityStore } from '../src/qam/native/visibility-store.ts';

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
  };
}

function createRouter() {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  return {
    calls,
    call: async (route: string, ...args: unknown[]) => {
      calls.push({ route, args });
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

async function mountApp(
  options: {
    confirm?: (message: string) => boolean | Promise<boolean>;
    nativeVisibility?: ReturnType<typeof createQamVisibilityStore>;
  } = {},
) {
  const dom = installDom();
  const loader = createLoader([summary('Demo')]);
  const router = createRouter();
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
        ...(options.confirm ? { confirm: options.confirm } : {}),
        ...(options.nativeVisibility ? { nativeVisibility: options.nativeVisibility } : {}),
      }),
    );
  });
  const run = async (action: () => void | Promise<void>) => {
    await act(async () => {
      await action();
      await flush();
    });
  };
  return {
    dom,
    document: dom.window.document,
    window: dom.window as unknown as Window & typeof globalThis,
    loader,
    router,
    root,
    run,
  };
}

async function openUninstallDialog(app: Awaited<ReturnType<typeof mountApp>>) {
  await app.run(() => {
    app.document.querySelector<HTMLButtonElement>('[data-testid="zerodeck-qam-toggle"]')?.click();
  });
  await app.run(() => {
    app.document.querySelector<HTMLButtonElement>('[aria-label^="Open Demo,"]')?.click();
  });
  const uninstall = app.document.querySelector('[data-testid="zerodeck-uninstall-plugin"]');
  assert.ok(uninstall instanceof HTMLButtonElement);
  uninstall.focus();
  await app.run(() => {
    uninstall.click();
  });
  return uninstall;
}

function pressEscape(window: Window & typeof globalThis): Promise<void> {
  return Promise.resolve().then(() => {
    window.dispatchEvent(
      new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
    );
  });
}

test('uninstall opens a Dialog, Escape closes only the dialog, second Back closes the panel', async () => {
  const originalConfirm = globalThis.confirm;
  let confirmCalls = 0;
  globalThis.confirm = (() => {
    confirmCalls += 1;
    throw new Error('globalThis.confirm must not be used');
  }) as typeof confirm;
  const app = await mountApp();
  try {
    const uninstall = await openUninstallDialog(app);
    const dialog = app.document.querySelector('[role="dialog"]');
    assert.ok(dialog, 'confirm dialog is rendered');
    assert.match(dialog.textContent ?? '', /Remove plugin Demo\?/);
    assert.match(dialog.textContent ?? '', /Confirm/);
    assert.match(dialog.textContent ?? '', /Cancel/);
    assert.equal(confirmCalls, 0, 'the native browser confirm is never called');
    assert.equal(app.document.activeElement?.textContent, 'Cancel');

    await app.run(() => pressEscape(app.window));
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.ok(
      app.document.querySelector('[data-testid="zerodeck-qam-panel"]'),
      'first Back closes the dialog without closing the panel',
    );
    assert.equal(app.document.activeElement, uninstall, 'focus returns to the uninstall control');
    assert.equal(
      app.router.calls.some((call) => call.route === 'loader/uninstall_plugin'),
      false,
    );

    await app.run(() => {
      app.window.dispatchEvent(new app.window.CustomEvent('zerodeck:qam-back'));
    });
    assert.equal(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'), null);
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-toggle"]'));
  } finally {
    await app.run(() => app.root.unmount());
    globalThis.confirm = originalConfirm;
  }
});

test('zerodeck:qam-back closes the dialog first and Escape then closes the panel', async () => {
  const app = await mountApp();
  try {
    const uninstall = await openUninstallDialog(app);
    assert.ok(app.document.querySelector('[role="dialog"]'));

    await app.run(() => {
      app.window.dispatchEvent(new app.window.CustomEvent('zerodeck:qam-back'));
    });
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'));
    assert.equal(app.document.activeElement, uninstall);

    await app.run(() => pressEscape(app.window));
    assert.equal(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'), null);
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('confirming the dialog calls loader/uninstall_plugin exactly once', async () => {
  const app = await mountApp();
  try {
    await openUninstallDialog(app);
    const confirm = app.document.querySelector('[data-testid="zerodeck-confirm-confirm"]');
    assert.ok(confirm instanceof HTMLButtonElement);
    await app.run(() => {
      confirm.click();
      confirm.click();
    });
    const uninstalls = app.router.calls.filter((call) => call.route === 'loader/uninstall_plugin');
    assert.equal(uninstalls.length, 1);
    assert.deepEqual(uninstalls[0]?.args, ['Demo']);
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('cancelling the dialog does not call uninstall', async () => {
  const app = await mountApp();
  try {
    await openUninstallDialog(app);
    const cancel = app.document.querySelector('[data-testid="zerodeck-confirm-cancel"]');
    assert.ok(cancel instanceof HTMLButtonElement);
    await app.run(() => cancel.click());
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'));
    assert.equal(
      app.router.calls.some((call) => call.route === 'loader/uninstall_plugin'),
      false,
    );
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('the injected confirm seam still works without rendering the dialog', async () => {
  const messages: string[] = [];
  const app = await mountApp({
    confirm: (message) => {
      messages.push(message);
      return true;
    },
  });
  try {
    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[data-testid="zerodeck-qam-toggle"]')?.click();
    });
    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[aria-label^="Open Demo,"]')?.click();
    });
    const uninstall = app.document.querySelector('[data-testid="zerodeck-uninstall-plugin"]');
    assert.ok(uninstall instanceof HTMLButtonElement);
    await app.run(() => uninstall.click());
    assert.deepEqual(messages, ['Remove plugin Demo?']);
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    const uninstalls = app.router.calls.filter((call) => call.route === 'loader/uninstall_plugin');
    assert.equal(uninstalls.length, 1);
    assert.deepEqual(uninstalls[0]?.args, ['Demo']);
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('hiding native visibility resolves the pending confirm and clears its back-stack entry', async () => {
  const nativeVisibility = createQamVisibilityStore();
  const app = await mountApp({ nativeVisibility });
  try {
    await openUninstallDialog(app);
    assert.ok(app.document.querySelector('[role="dialog"]'));
    await app.run(() => {
      nativeVisibility.set(true);
      nativeVisibility.set(false);
    });
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.equal(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'), null);
    assert.equal(
      app.router.calls.some((call) => call.route === 'loader/uninstall_plugin'),
      false,
      'cancelling through native visibility must resolve the confirm promise with false',
    );

    await app.run(() => {
      app.document.querySelector<HTMLButtonElement>('[data-testid="zerodeck-qam-toggle"]')?.click();
    });
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'));
    await app.run(() => pressEscape(app.window));
    assert.equal(
      app.document.querySelector('[data-testid="zerodeck-qam-panel"]'),
      null,
      'a stale back-stack entry must not consume the first Back after reopening',
    );
  } finally {
    await app.run(() => app.root.unmount());
  }
});

test('uninstall dialog renders inline when Steam createPortal is missing', async () => {
  const scope = globalThis as Record<string, unknown>;
  const previousReactDom = scope.SP_REACTDOM;
  scope.SP_REACTDOM = {};
  const app = await mountApp();
  try {
    const uninstall = await openUninstallDialog(app);
    const dialog = app.document.querySelector('[role="dialog"]');
    assert.ok(dialog, 'the confirm dialog renders without createPortal');
    assert.equal(
      app.document.querySelector('#zerodeck-qam-panel [role="dialog"]'),
      null,
      'the fallback dialog is not portaled into the panel',
    );
    assert.ok(app.document.getElementById('root')?.contains(dialog));
    assert.equal(app.document.activeElement?.textContent, 'Cancel');

    await app.run(() => pressEscape(app.window));
    assert.equal(app.document.querySelector('[role="dialog"]'), null);
    assert.ok(app.document.querySelector('[data-testid="zerodeck-qam-panel"]'));
    assert.equal(app.document.activeElement, uninstall, 'focus returns to the uninstall control');
  } finally {
    await app.run(() => app.root.unmount());
    if (previousReactDom === undefined) delete scope.SP_REACTDOM;
    else scope.SP_REACTDOM = previousReactDom;
  }
});
