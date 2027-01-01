import assert from 'node:assert/strict';
import test from 'node:test';

import type { PluginLoader } from '../src/decky/plugin-loader.ts';
import type { WSRouter } from '../src/wsrouter.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();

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

type SavedGlobals = Map<string, PropertyDescriptor | undefined>;

function snapshotGlobals(): SavedGlobals {
  return new Map(GLOBAL_KEYS.map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
}

function restoreGlobals(saved: SavedGlobals): void {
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

interface FakeElement {
  id: string;
  style: Record<string, string>;
  isConnected: boolean;
  remove(): void;
}

function fakeElement(): FakeElement {
  const element: FakeElement = {
    id: '',
    style: {},
    isConnected: false,
    remove() {
      element.isConnected = false;
    },
  };
  return element;
}

function installFakeDocument(): void {
  const scope = globalThis as unknown as Record<string, unknown>;
  const globalListeners = new Map<string, Set<(event: { type: string }) => void>>();
  const windowListeners = new Map<string, Set<(event: { type: string }) => void>>();
  const fakeDocument = {
    title: 'Steam Big Picture Mode',
    visibilityState: 'visible',
    defaultView: undefined as unknown,
    createElement: () => fakeElement(),
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
    body: {
      appendChild: (node: FakeElement) => {
        node.isConnected = true;
      },
    },
    documentElement: {
      appendChild: () => undefined,
    },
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
    dispatchEvent: (event: { type: string }) => {
      for (const listener of windowListeners.get(event.type) ?? []) listener(event);
      return true;
    },
  };
  fakeDocument.defaultView = fakeWindow;
  class PageCustomEvent {
    readonly type: string;
    readonly detail?: unknown;

    constructor(type: string, init?: { detail?: unknown }) {
      this.type = type;
      this.detail = init?.detail;
    }
  }
  scope.window = globalThis;
  scope.document = fakeDocument;
  scope.addEventListener = (type: string, listener: (event: { type: string }) => void) => {
    const set = globalListeners.get(type) ?? new Set();
    set.add(listener);
    globalListeners.set(type, set);
  };
  scope.removeEventListener = (type: string, listener: (event: { type: string }) => void) => {
    globalListeners.get(type)?.delete(listener);
  };
  scope.dispatchEvent = (event: { type: string }) => {
    for (const listener of globalListeners.get(event.type) ?? []) listener(event);
    return true;
  };
  scope.CustomEvent = PageCustomEvent;
}

function summary(name: string) {
  return {
    name,
    version: '1.0.0',
    load_type: 1,
    disabled: false,
    loadable: false,
    passive: false,
    state: 'Stopped',
    failure_reason: null,
    revision: null,
  };
}

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  static onCall: (socket: FakeWebSocket, message: Record<string, unknown>) => void = () => {};
  readyState = 0;
  readonly url: string;
  readonly sent: Array<Record<string, unknown>> = [];
  private readonly listeners = new Map<string, Set<(event: unknown) => void>>();

  constructor(url: string) {
    this.url = url;
    FakeWebSocket.instances.push(this);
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
    this.sent.push(message);
    if (message.type === 0) {
      FakeWebSocket.onCall(this, message);
    }
    if (message.type === 4 && Array.isArray(message.messages)) {
      for (const call of message.messages) {
        FakeWebSocket.onCall(this, call as Record<string, unknown>);
      }
    }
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

async function waitFor(check: () => boolean, timeoutMs = 3000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error('timed out waiting for condition');
}

test('frontend inventory resets on reconnect after a daemon restart', async () => {
  const saved = snapshotGlobals();
  const scope = globalThis as unknown as Record<string, unknown>;
  const savedError = console.error;
  const savedWarn = console.warn;
  const originalWebSocket = FakeWebSocket.instances;
  try {
    installFakeDocument();
    FakeWebSocket.instances = [];
    scope.WebSocket = FakeWebSocket;
    scope.__zerodeckQamMode = 'off';
    scope.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-1' };
    scope.__zerodeckBootstrap = {
      status: 'pending',
      instance: 'daemon-1',
      context: 'ctx-1',
      attempt: 'attempt-1',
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

    const socketGeneration = new WeakMap<FakeWebSocket, number>();
    FakeWebSocket.onCall = (socket, message) => {
      let generation = socketGeneration.get(socket);
      if (generation === undefined) {
        generation = FakeWebSocket.instances.indexOf(socket) + 1;
        socketGeneration.set(socket, generation);
      }
      const route = message.route;
      if (route === 'loader/get_plugins') {
        const result =
          generation === 1
            ? { revision: 15, plugins: [summary('Old')] }
            : { revision: 1, plugins: [summary('Restarted')] };
        socket.receive({ type: 1, id: message.id, result });
        return;
      }
      socket.receive({ type: 1, id: message.id, result: null });
    };

    const indexUrl = new URL('../src/index.ts', import.meta.url);
    indexUrl.search =
      'cef_attempt=attempt-1&cef_instance=daemon-1&cef_context=ctx-1&cef_mount=mount-reconnect';
    await import(indexUrl.href);

    await waitFor(() => {
      const loader = scope.DeckyPluginLoader as PluginLoader | undefined;
      return loader?.pluginSummaries().some((entry) => entry.name === 'Old') ?? false;
    });
    const loader = scope.DeckyPluginLoader as PluginLoader;
    const router = scope.DeckyBackend as WSRouter;
    assert.deepEqual(
      loader.pluginSummaries().map((entry) => entry.name),
      ['Old'],
    );

    const first = FakeWebSocket.instances[0];
    assert.ok(first, 'initial WebSocket was created');
    first.emit('close', {});
    await router.connect('tok-2', true);

    await waitFor(() => loader.pluginSummaries().some((entry) => entry.name === 'Restarted'));
    assert.deepEqual(
      loader.pluginSummaries().map((entry) => entry.name),
      ['Restarted'],
      'the restarted daemon revision 1 must be accepted after the previous revision 15',
    );
  } finally {
    try {
      (scope.__zerodeckTeardown as (() => void) | undefined)?.();
    } catch {
      // Best effort teardown stops timers before restoring globals.
    }
    FakeWebSocket.instances = originalWebSocket;
    FakeWebSocket.onCall = () => {};
    await new Promise((resolve) => setTimeout(resolve, 0));
    console.error = savedError;
    console.warn = savedWarn;
    restoreGlobals(saved);
  }
});
