import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  createLegacyPluginApi,
  createLoaderApi,
  disposeDeckyApi,
  installDeckyApi,
  type RouterLike,
} from '../src/decky/api.ts';

// `@decky/api` reads this global through `window`; Node tests have no browser window.
(globalThis as { window?: unknown }).window = globalThis;

class FakeRouter implements RouterLike {
  calls: Array<{ route: string; args: unknown[] }> = [];
  private listeners = new Map<string, Set<(...args: unknown[]) => unknown>>();

  async call<Args extends unknown[] = [], Return = unknown>(
    route: string,
    ...args: Args
  ): Promise<Return> {
    this.calls.push({ route, args });
    return 'result' as Return;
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

  emit(event: string, ...args: unknown[]): void {
    for (const listener of this.listeners.get(event) ?? []) {
      listener(...args);
    }
  }
}

const options = {
  origin: 'http://127.0.0.1:1337',
  getToken: () => 'tok',
};

test('call and callable route plugin methods through loader/call_plugin_method', async () => {
  const router = new FakeRouter();
  const { api } = createLoaderApi(router, 'Demo', options);

  assert.equal(await api.call('ping', 1), 'result');
  assert.equal(await api.callable<[number], string>('ping')(2), 'result');
  assert.deepEqual(router.calls, [
    { route: 'loader/call_plugin_method', args: ['Demo', 'ping', 1] },
    { route: 'loader/call_plugin_method', args: ['Demo', 'ping', 2] },
  ]);
});

test('plugin events are filtered by plugin and disposed with the API', async () => {
  const router = new FakeRouter();
  const { api, dispose } = createLoaderApi(router, 'Demo', options);
  const received: unknown[] = [];
  api.addEventListener('tick', (...args) => {
    received.push(args);
  });

  router.emit('loader/plugin_event', { plugin: 'Other', event: 'tick', args: [1] });
  router.emit('loader/plugin_event', { plugin: 'Demo', event: 'tick', args: [2, 3] });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(received, [[2, 3]]);

  dispose();
  router.emit('loader/plugin_event', { plugin: 'Demo', event: 'tick', args: [4] });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(received, [[2, 3]]);
});

test('external resource URLs use the authenticated fetch proxy', () => {
  const router = new FakeRouter();
  const { api } = createLoaderApi(router, 'Demo', options);
  assert.equal(
    api.getExternalResourceURL('https://example.com/a b'),
    'http://127.0.0.1:1337/fetch?auth=tok&fetch_url=https%3A%2F%2Fexample.com%2Fa%20b',
  );
});

test('legacy API dispatches legacy plugin methods', async () => {
  const router = new FakeRouter();
  const api = createLegacyPluginApi(router, 'Old', options);
  await api.callPluginMethod('ping', { value: 1 });
  assert.deepEqual(router.calls, [
    {
      route: 'loader/call_legacy_plugin_method',
      args: ['Old', 'ping', { value: 1 }],
    },
  ]);

  await api.callServerMethod('ping');
  await api.callServerMethod('filepicker', { path: '/home/deck' });
  assert.deepEqual(router.calls.slice(1), [
    { route: 'utilities/ping', args: [{}] },
    { route: 'utilities/filepicker', args: [{ path: '/home/deck' }] },
  ]);
});

test('installDeckyApi connects each plugin and disposeDeckyApi removes its listener', async () => {
  const router = new FakeRouter();
  installDeckyApi((version, pluginName) => createLoaderApi(router, pluginName, options, version));
  const api =
    window.__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit?.connect(
      2,
      'Demo',
    );
  assert.equal(api?._version, 2);

  const received: unknown[] = [];
  api?.addEventListener('tick', (...args) => {
    received.push(args);
  });
  disposeDeckyApi('Demo');
  router.emit('loader/plugin_event', { plugin: 'Demo', event: 'tick', args: [1] });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(received, []);
});

test('openFilePicker forwards the public positional arguments as one request', async () => {
  const router = new FakeRouter();
  const requests: unknown[] = [];
  const { api } = createLoaderApi(router, 'Demo', {
    ...options,
    openPicker: async (request) => {
      requests.push(request);
      return { path: '/home/deck/a.zip', realpath: '/home/deck/a.zip' };
    },
  });

  const selected = await api.openFilePicker(
    0,
    '/home/deck',
    true,
    false,
    /\.zip$/,
    ['.zip'],
    true,
    false,
    250,
  );
  assert.deepEqual(selected, { path: '/home/deck/a.zip', realpath: '/home/deck/a.zip' });
  assert.deepEqual(requests, [
    {
      select: 0,
      startPath: '/home/deck',
      includeFiles: true,
      includeFolders: false,
      filter: /\.zip$/,
      extensions: ['.zip'],
      showHiddenFiles: true,
      allowAllFiles: false,
      max: 250,
    },
  ]);
});

test('legacy openFilePicker uses the same picker and folder mode for files-off', async () => {
  const router = new FakeRouter();
  const requests: Array<{ select: number; includeFiles?: boolean }> = [];
  const legacy = createLegacyPluginApi(router, 'Old', {
    ...options,
    openPicker: async (request) => {
      requests.push(request);
      return { path: '/home/deck/plugins', realpath: '/home/deck/plugins' };
    },
  });

  await legacy.openFilePicker('/home/deck', false);
  await legacy.openFilePickerV2('/home/deck', true);
  assert.deepEqual(requests, [
    {
      select: 1,
      startPath: '/home/deck',
      includeFiles: false,
      includeFolders: true,
      filter: undefined,
      extensions: undefined,
      showHiddenFiles: undefined,
      allowAllFiles: undefined,
      max: undefined,
    },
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
