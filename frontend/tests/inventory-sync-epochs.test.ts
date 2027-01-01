import assert from 'node:assert/strict';
import test from 'node:test';

import type { PluginLoader } from '../src/decky/plugin-loader.ts';
import { InventorySync } from '../src/inventory-sync.ts';
import type { WSRouter } from '../src/wsrouter.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();

function summary(name: string, overrides: Record<string, unknown> = {}) {
  return {
    name,
    version: '1.0.0',
    load_type: 1,
    disabled: false,
    loadable: false,
    passive: false,
    state: 'Stopped',
    ...overrides,
  };
}

function recorder() {
  const applied: string[][] = [];
  const errors: unknown[] = [];
  const sync = new InventorySync({
    apply: (plugins) => applied.push(plugins.map((plugin) => plugin.name)),
    onError: (error) => errors.push(error),
  });
  return { sync, applied, errors };
}

async function flushMicrotasks(turns = 4): Promise<void> {
  for (let i = 0; i < turns; i += 1) {
    await Promise.resolve();
  }
}

async function settleWithin<T>(promise: Promise<T>, timeoutMs: number, label: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      promise,
      new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => reject(new Error(`timed out waiting for ${label}`)), timeoutMs);
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

test('reset abandons a never-resolving in-flight read and applies the new epoch immediately', async () => {
  const { sync, applied, errors } = recorder();
  let oldReadStarted = false;
  let queuedReadStarted = false;
  let resolveOldRead: ((value: unknown) => void) | undefined;
  const oldRead = new Promise<unknown>((resolve) => {
    resolveOldRead = resolve;
  });

  const stale = sync.apply(
    () => {
      oldReadStarted = true;
      return oldRead;
    },
    { revision: 15 },
  );
  const staleQueued = sync.apply(
    async () => {
      queuedReadStarted = true;
      return [summary('Queued')];
    },
    { revision: 16 },
  );

  // Ensure the old epoch's read is genuinely in flight before resetting.
  await flushMicrotasks();
  assert.equal(oldReadStarted, true);
  assert.equal(queuedReadStarted, false);

  sync.reset();

  await settleWithin(
    sync.apply(async () => [summary('NewEpoch')], { revision: 1 }),
    200,
    'new-epoch apply while old read is unresolved',
  );
  await settleWithin(
    Promise.all([stale, staleQueued]),
    200,
    'abandoned old-epoch promises settling after reset',
  );

  assert.deepEqual(applied, [['NewEpoch']]);
  assert.equal(queuedReadStarted, false, 'queued old-epoch read must never start after reset');
  assert.deepEqual(errors, []);

  // Resolving the abandoned read later with a higher revision must not alter state.
  resolveOldRead?.([summary('LateStale')]);
  await flushMicrotasks();
  assert.deepEqual(applied, [['NewEpoch']]);
  assert.deepEqual(errors, []);
});

test('abandoned epoch read rejection is swallowed without calling onError or unhandledRejection', async () => {
  const { sync, applied, errors } = recorder();
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => unhandled.push(reason);
  process.on('unhandledRejection', onUnhandled);
  try {
    let rejectOldRead: ((reason: unknown) => void) | undefined;
    const oldRead = new Promise<unknown>((_resolve, reject) => {
      rejectOldRead = reject;
    });
    const stale = sync.apply(() => oldRead, { revision: 3 });
    await flushMicrotasks();

    sync.reset();
    rejectOldRead?.(new Error('late failure on dropped socket'));
    await settleWithin(stale, 200, 'abandoned rejected promise settling after reset');

    await settleWithin(
      sync.apply(async () => [summary('Fresh')], { revision: 1 }),
      200,
      'fresh epoch apply after abandoned rejection',
    );
    await new Promise((resolve) => setImmediate(resolve));

    assert.deepEqual(applied, [['Fresh']]);
    assert.deepEqual(errors, [], 'abandoned epoch rejection must not invoke onError');
    assert.deepEqual(unhandled, [], 'abandoned epoch rejection must not leak unhandledRejection');
  } finally {
    process.off('unhandledRejection', onUnhandled);
  }
});

test('stop abandons an in-flight read and ignores later settlement', async () => {
  const { sync, applied, errors } = recorder();
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => unhandled.push(reason);
  process.on('unhandledRejection', onUnhandled);
  try {
    let rejectOldRead: ((reason: unknown) => void) | undefined;
    const oldRead = new Promise<unknown>((_resolve, reject) => {
      rejectOldRead = reject;
    });
    const stale = sync.apply(() => oldRead, { revision: 2 });
    await flushMicrotasks();

    sync.stop();
    await settleWithin(stale, 200, 'pending apply settling on stop');

    rejectOldRead?.(new Error('failure after stop'));
    await sync.apply(async () => [summary('AfterStop')], { revision: 1 });
    await new Promise((resolve) => setImmediate(resolve));

    assert.deepEqual(applied, []);
    assert.deepEqual(errors, []);
    assert.deepEqual(unhandled, []);
  } finally {
    process.off('unhandledRejection', onUnhandled);
  }
});

const GLOBAL_KEYS = [
  'window',
  'document',
  'addEventListener',
  'removeEventListener',
  'dispatchEvent',
  'CustomEvent',
  'fetch',
  'WebSocket',
  'SP_REACT',
  'SP_REACTDOM',
  'SP_JSX',
  'webpackChunksteamui',
  '__zerodeckOwner',
  '__zerodeckBootstrapHandoff',
  '__zerodeckSteamStrategy',
  '__zerodeckBootstrap',
  '__zerodeckCef',
  '__zerodeckFrontendBase',
  '__zerodeckQamMode',
  '__zerodeckTeardown',
  'DeckyBackend',
  'DFL',
  'DeckyPluginLoader',
  'deckyAuthToken',
  'zerodeckAuthToken',
  '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
] as const;

test('reconnect in index.ts applies new refresh while previous loader/get_plugins hangs', async () => {
  const saved = new Map(
    GLOBAL_KEYS.map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]),
  );
  const scope = globalThis as unknown as Record<string, unknown>;
  const savedError = console.error;
  const savedWarn = console.warn;

  class HangingFirstSocket {
    static instances: HangingFirstSocket[] = [];
    readyState = 0;
    private readonly listeners = new Map<string, Set<(event: unknown) => void>>();

    constructor(_url: string) {
      HangingFirstSocket.instances.push(this);
      queueMicrotask(() => {
        if (this.readyState === 3) return;
        this.readyState = 1;
        this.emit('open', {});
      });
    }

    addEventListener(type: string, listener: (event: unknown) => void): void {
      const set = this.listeners.get(type) ?? new Set();
      set.add(listener);
      this.listeners.set(type, set);
    }

    send(data: string): void {
      const message = JSON.parse(data) as Record<string, unknown>;
      if (message.type !== 0) return;
      const generation = HangingFirstSocket.instances.indexOf(this) + 1;
      if (message.route === 'loader/get_plugins') {
        if (generation === 1) {
          // Intentionally never reply on the first socket to simulate a hung RPC.
          return;
        }
        this.receive({
          type: 1,
          id: message.id,
          result: {
            revision: 1,
            plugins: [summary('Recovered', { failure_reason: null, revision: null })],
          },
        });
        return;
      }
      this.receive({ type: 1, id: message.id, result: null });
    }

    close(): void {
      this.readyState = 3;
    }

    emit(type: string, event: unknown): void {
      for (const listener of [...(this.listeners.get(type) ?? [])]) {
        listener(event);
      }
    }

    receive(message: Record<string, unknown>): void {
      queueMicrotask(() => {
        if (this.readyState === 3) return;
        this.emit('message', { data: JSON.stringify(message) });
      });
    }
  }

  try {
    const windowListeners = new Map<string, Set<(event: { type: string }) => void>>();
    const fakeDocument = {
      title: 'Steam Big Picture Mode',
      visibilityState: 'visible',
      defaultView: undefined as unknown,
      createElement: () => ({ id: '', style: {}, isConnected: false, remove() {} }),
      getElementById: () => null,
      querySelector: () => null,
      querySelectorAll: () => [],
      body: { appendChild: () => undefined },
      documentElement: { appendChild: () => undefined },
    };
    const fakeWindow = {
      document: fakeDocument,
      innerWidth: 1280,
      innerHeight: 800,
      name: 'Steam Big Picture Mode',
      addEventListener: (type: string, listener: (event: { type: string }) => void) => {
        const set = windowListeners.get(type) ?? new Set();
        set.add(listener);
        windowListeners.set(type, set);
      },
      removeEventListener: (type: string, listener: (event: { type: string }) => void) => {
        windowListeners.get(type)?.delete(listener);
      },
      dispatchEvent: () => true,
    };
    fakeDocument.defaultView = fakeWindow;
    scope.window = globalThis;
    scope.document = fakeDocument;
    scope.addEventListener = fakeWindow.addEventListener;
    scope.removeEventListener = fakeWindow.removeEventListener;
    scope.dispatchEvent = () => true;
    scope.CustomEvent = class {
      readonly type: string;
      readonly detail?: unknown;
      constructor(type: string, init?: { detail?: unknown }) {
        this.type = type;
        this.detail = init?.detail;
      }
    };
    scope.WebSocket = HangingFirstSocket;
    scope.__zerodeckQamMode = 'off';
    scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-hol' };
    scope.__zerodeckBootstrap = {
      status: 'pending',
      instance: 'daemon-1',
      context: 'ctx-1',
      attempt: 'attempt-hol',
    };
    scope.SP_REACTDOM = { createRoot: () => ({ render: () => {}, unmount: () => {} }) };
    scope.fetch = async (url: string | URL) => {
      if (String(url).endsWith('/auth/token')) {
        return {
          ok: true,
          text: async () => 'tok',
          headers: {
            get: (name: string) =>
              name.toLowerCase() === 'x-zerodeck-capabilities' ? 'full-sync-at-most-once' : null,
          },
        };
      }
      throw new Error(`unexpected fetch ${String(url)}`);
    };
    console.error = () => {};
    console.warn = () => {};

    const indexUrl = new URL('../src/index.ts', import.meta.url);
    indexUrl.search =
      'cef_attempt=attempt-hol&cef_instance=daemon-1&cef_context=ctx-1&cef_mount=mount-hol';
    await import(indexUrl.href);

    const waitFor = async (check: () => boolean, timeoutMs = 400): Promise<void> => {
      const deadline = Date.now() + timeoutMs;
      while (Date.now() < deadline) {
        if (check()) return;
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      throw new Error('timed out waiting for reconnect refresh to bypass hung epoch');
    };

    await waitFor(() => HangingFirstSocket.instances.length === 1);
    const first = HangingFirstSocket.instances[0];
    const router = scope.DeckyBackend as WSRouter;
    const loader = scope.DeckyPluginLoader as PluginLoader;
    assert.ok(first && router && loader);
    assert.deepEqual(loader.pluginSummaries(), []);

    first.emit('close', {});
    await router.connect('tok-2', true);

    await waitFor(() => loader.pluginSummaries().some((entry) => entry.name === 'Recovered'));
    assert.deepEqual(
      loader.pluginSummaries().map((entry) => entry.name),
      ['Recovered'],
    );
  } finally {
    try {
      (scope.__zerodeckTeardown as (() => void) | undefined)?.();
    } catch {
      // Best effort teardown.
    }
    await new Promise((resolve) => setTimeout(resolve, 0));
    console.error = savedError;
    console.warn = savedWarn;
    for (const key of GLOBAL_KEYS) {
      const descriptor = saved.get(key);
      try {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor);
        else Reflect.deleteProperty(globalThis, key);
      } catch {
        // Best effort test cleanup.
      }
    }
  }
});
