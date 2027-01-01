import assert from 'node:assert/strict';
import test from 'node:test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();

function baseStatus() {
  return {
    schema: 1,
    installed: { version: '0.1.7', build_id: 'build-a' },
    selected_channel: 'stable',
    available: null,
    rollback_available: true,
    pinned: false,
    preview: null,
    operation: null,
    pending_plan: null,
    qam: {
      surface: 'overlay',
      phase: 'degraded',
      registered: false,
      mounted: true,
      visible: true,
    },
    admin_authorization: 'cli-only',
    capabilities: ['qam-status-v2', 'qam-admin-v1'],
  };
}

async function flush(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
}

test('QAM polling only runs while open on the system tab and stops when closed', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval'] });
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

  const originalFetch = globalThis.fetch;
  let fetchCalls = 0;
  globalThis.fetch = (async () => {
    fetchCalls += 1;
    return new Response(JSON.stringify({ state: 'active', environment: null }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  }) as typeof fetch;

  const calls: Array<{ route: string; args: unknown[] }> = [];
  const connected = true;
  const connectionListeners = new Set<(connected: boolean) => void>();
  const fakeRouter = {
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
      if (route === 'zerodeck/system/status') return baseStatus();
      return [];
    },
    isConnected: () => connected,
    subscribeConnection: (listener: (connected: boolean) => void) => {
      connectionListeners.add(listener);
      return () => {
        connectionListeners.delete(listener);
      };
    },
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };
  const pluginSnapshot = { plugins: [], summaries: [], errors: [] };
  const fakeLoader = {
    snapshot: () => pluginSnapshot,
    subscribe: () => () => {},
    plugins: () => [],
    pluginSummaries: () => [],
    loadErrors: () => [],
    markInventoryStale: () => {},
  };

  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  try {
    await act(async () => {
      root.render(
        createElement(QamApp, {
          router: fakeRouter as never,
          loader: fakeLoader as never,
          origin: 'http://127.0.0.1:1337',
          getToken: () => 'tok',
          connection: fakeRouter,
        }),
      );
    });
    assert.equal(calls.length, 0, 'closed QAM must not poll');
    assert.equal(fetchCalls, 0, 'closed QAM must not fetch CEF status');

    const toggle = dom.window.document.querySelector('[data-testid="zerodeck-qam-toggle"]');
    assert.ok(toggle instanceof dom.window.HTMLButtonElement);
    await act(async () => {
      (toggle as HTMLButtonElement).click();
      await flush();
    });
    assert.equal(calls.length, 0, 'the plugin tab must not poll system status');
    assert.equal(fetchCalls, 0);

    const tabs = [...dom.window.document.querySelectorAll('[role="tab"]')];
    const systemTab = tabs.find((tab) => tab.textContent === 'ZeroDeck');
    assert.ok(systemTab instanceof dom.window.HTMLButtonElement);
    await act(async () => {
      (systemTab as HTMLButtonElement).click();
      await flush();
    });
    const routes = calls.map((call) => call.route);
    assert.ok(routes.includes('zerodeck/system/status'));
    assert.ok(routes.includes('zerodeck/health'));
    assert.ok(routes.includes('zerodeck/update_status'));
    assert.ok(fetchCalls >= 1);
    assert.match(dom.window.document.body.textContent ?? '', /0\.1\.7/);

    const close = dom.window.document.querySelector('[aria-label="Close ZeroDeck menu"]');
    assert.ok(close instanceof dom.window.HTMLButtonElement);
    await act(async () => {
      (close as HTMLButtonElement).click();
      await flush();
    });
    const callsAfterClose = calls.length;
    const fetchCallsAfterClose = fetchCalls;
    await act(async () => {
      t.mock.timers.tick(6000);
      await flush();
    });
    assert.equal(calls.length, callsAfterClose, 'closing QAM must clear the polling interval');
    assert.equal(fetchCalls, fetchCallsAfterClose);
  } finally {
    await act(async () => {
      root.unmount();
    });
    globalThis.fetch = originalFetch;
    t.mock.timers.reset();
  }
});

test('fetchCefState uses AbortController with a bounded timeout', async () => {
  const { fetchCefState } = await import('../src/qam/app.ts');
  const originalFetch = globalThis.fetch;
  let aborted = false;
  globalThis.fetch = ((_input: unknown, init?: RequestInit) => {
    return new Promise<Response>((_resolve, reject) => {
      const signal = init?.signal;
      const onAbort = () => {
        aborted = true;
        reject(new Error('aborted'));
      };
      if (signal?.aborted) onAbort();
      else signal?.addEventListener('abort', onAbort, { once: true });
    });
  }) as typeof fetch;
  try {
    const snapshot = await fetchCefState('http://127.0.0.1:1337', 'tok', undefined, 5);
    assert.equal(snapshot.ok, false);
    assert.match(snapshot.state, /timeout/);
    assert.equal(aborted, true);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test('QamApp follows the router connection monitor for disconnect and one reconnect reconciliation', async () => {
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

  const originalFetch = globalThis.fetch;
  globalThis.fetch = (async () =>
    new Response(JSON.stringify({ state: 'active', environment: null }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    })) as typeof fetch;

  let connected = true;
  let statusCalls = 0;
  const connectionListeners = new Set<(connected: boolean) => void>();
  const fakeRouter = {
    call: async (route: string) => {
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
      if (route === 'zerodeck/system/status') {
        statusCalls += 1;
        return baseStatus();
      }
      return [];
    },
    isConnected: () => connected,
    subscribeConnection: (listener: (connected: boolean) => void) => {
      connectionListeners.add(listener);
      return () => {
        connectionListeners.delete(listener);
      };
    },
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };
  const fakeLoader = {
    snapshot: () => ({ plugins: [], summaries: [], errors: [] }),
    subscribe: () => () => {},
    plugins: () => [],
    pluginSummaries: () => [],
    loadErrors: () => [],
    markInventoryStale: () => {},
  };

  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  try {
    await act(async () => {
      root.render(
        createElement(QamApp, {
          router: fakeRouter as never,
          loader: fakeLoader as never,
          origin: 'http://127.0.0.1:1337',
          getToken: () => 'tok',
          connection: fakeRouter,
        }),
      );
    });
    const toggle = dom.window.document.querySelector('[data-testid="zerodeck-qam-toggle"]');
    await act(async () => {
      (toggle as HTMLButtonElement).click();
      await flush();
    });
    const systemTab = [...dom.window.document.querySelectorAll('[role="tab"]')].find(
      (tab) => tab.textContent === 'ZeroDeck',
    );
    await act(async () => {
      (systemTab as HTMLButtonElement).click();
      await flush();
    });
    assert.equal(statusCalls, 1);
    assert.match(dom.window.document.body.textContent ?? '', /0\.1\.7/);

    // Browser online/offline events are not the daemon connection authority.
    await act(async () => {
      dom.window.dispatchEvent(new dom.window.Event('offline'));
      await flush();
    });
    assert.doesNotMatch(dom.window.document.body.textContent ?? '', /Daemon disconnected/);

    await act(async () => {
      connected = false;
      for (const listener of connectionListeners) listener(false);
      await flush();
    });
    assert.match(dom.window.document.body.textContent ?? '', /Daemon disconnected/);
    assert.match(
      dom.window.document.body.innerHTML,
      /<button[^>]*disabled[^>]*>Check for updates<\/button>/,
    );

    const beforeReconnect = statusCalls;
    await act(async () => {
      connected = true;
      for (const listener of connectionListeners) {
        listener(true);
        listener(true);
      }
      await flush();
    });
    assert.equal(statusCalls, beforeReconnect + 1, 'reconnect reconciles exactly once');
    assert.doesNotMatch(dom.window.document.body.textContent ?? '', /Daemon disconnected/);
  } finally {
    await act(async () => {
      root.unmount();
    });
    globalThis.fetch = originalFetch;
  }
});
