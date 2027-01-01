import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

import {
  FULL_SYNC_AT_MOST_ONCE,
  IndeterminateOutcomeError,
  LocalCallTimeoutError,
  MessageType,
  PyError,
  parseAuthResponse,
  type WebSocketLike,
  WSRouter,
} from '../src/wsrouter.ts';

class MockWebSocket implements WebSocketLike {
  readyState = 1;
  sent: string[] = [];
  closed = 0;
  private listeners = new Map<string, Set<(event: unknown) => void>>();

  addEventListener(type: string, listener: (event: unknown) => void): void {
    const existing = this.listeners.get(type) ?? new Set();
    existing.add(listener);
    this.listeners.set(type, existing);
  }

  send(data: string): void {
    this.sent.push(data);
  }

  close(): void {
    this.closed += 1;
    this.readyState = 3;
  }

  emit(type: string, event: unknown): void {
    for (const listener of this.listeners.get(type) ?? []) {
      listener(event);
    }
  }
}

test('WSRouter.call sends CALL and resolves REPLY with RECEIVED_RESPONSE ack', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const connPromise = router.connect('tok-1');
  sockets[0].emit('open', {});
  await connPromise;

  // Initial connect sends empty FULL_SYNC
  assert.equal(JSON.parse(sockets[0].sent[0]).type, MessageType.FullSync);

  const callPromise = router.call<[string], string>('utilities/ping', 'hi');
  const sentCall = JSON.parse(sockets[0].sent[1]);
  assert.equal(sentCall.type, MessageType.Call);
  assert.equal(sentCall.id, 1);
  assert.equal(sentCall.route, 'utilities/ping');
  assert.deepEqual(sentCall.args, ['hi']);

  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'pong' }),
  });

  const result = await callPromise;
  assert.equal(result, 'pong');
  assert.deepEqual(JSON.parse(sockets[0].sent[2]), {
    type: MessageType.ReceivedResponse,
    id: 1,
  });
});

test('an invalid frame never settles a pending call', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const connPromise = router.connect('tok-invalid');
  sockets[0].emit('open', {});
  await connPromise;

  const callPromise = router.call('utilities/ping');
  // Missing `result`, a wrong-direction CALL and malformed JSON must all be ignored.
  sockets[0].emit('message', { data: '{"type":1,"id":1}' });
  sockets[0].emit('message', { data: '{"type":0,"id":1,"route":"x","args":[]}' });
  sockets[0].emit('message', { data: 'not json' });
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'pong' }),
  });

  assert.equal(await callPromise, 'pong');
});

test('WSRouter rejects with PyError on ERROR (-1)', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const connPromise = router.connect('tok-2');
  sockets[0].emit('open', {});
  await connPromise;

  const callPromise = router.call('broken/route');
  sockets[0].emit('message', {
    data: JSON.stringify({
      type: MessageType.Error,
      id: 1,
      error: { name: 'RouteNotFoundError', error: 'missing', traceback: null },
    }),
  });

  await assert.rejects(callPromise, (err: unknown) => {
    assert.ok(err instanceof PyError);
    assert.equal(err.message, 'missing');
    return true;
  });
});

test('WSRouter dispatches EVENT (5) and replays in-flight CALLs on FULL_SYNC (4)', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn1 = router.connect('tok-3');
  sockets[0].emit('open', {});
  await conn1;

  const receivedEvents: unknown[] = [];
  router.addEventListener('loader/plugin_event', (payload) => {
    receivedEvents.push(payload);
  });

  sockets[0].emit('message', {
    data: JSON.stringify({
      type: MessageType.Event,
      event: 'loader/plugin_event',
      args: [{ plugin: 'Demo' }],
    }),
  });
  assert.deepEqual(receivedEvents, [{ plugin: 'Demo' }]);

  const pendingCall = router.call('slow/method', 99);
  const conn2 = router.connect('tok-3', true);
  sockets[1].emit('open', {});
  await conn2;

  const fullSync = JSON.parse(sockets[1].sent[0]);
  assert.equal(fullSync.type, MessageType.FullSync);
  assert.equal(fullSync.messages.length, 1);
  assert.equal(fullSync.messages[0].route, 'slow/method');

  sockets[1].emit('message', {
    data: JSON.stringify({
      type: MessageType.Reply,
      id: 1,
      result: 'recovered',
    }),
  });
  assert.equal(await pendingCall, 'recovered');
});

test('WSRouter rejects pending call on DISCARD (2) and survives malformed JSON', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-4');
  sockets[0].emit('open', {});
  await conn;

  sockets[0].emit('message', { data: '{invalid json' });

  const discardedCall = router.call('plugin/unloaded');
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Discard, id: 1 }),
  });

  await assert.rejects(discardedCall, /discarded/i);
});

test('WSRouter keeps dispatching EVENT to other listeners when one throws synchronously', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-5');
  sockets[0].emit('open', {});
  await conn;

  const received: unknown[] = [];
  router.addEventListener('loader/tick', () => {
    throw new Error('listener bug');
  });
  router.addEventListener('loader/tick', (payload) => {
    received.push(payload);
  });

  const originalError = console.error;
  console.error = () => {};
  try {
    assert.doesNotThrow(() => {
      sockets[0].emit('message', {
        data: JSON.stringify({ type: MessageType.Event, event: 'loader/tick', args: [7] }),
      });
    });
  } finally {
    console.error = originalError;
  }
  assert.deepEqual(received, [7]);
});

test('WSRouter sends one stable session id across reconnects', async () => {
  const sockets: MockWebSocket[] = [];
  const urls: string[] = [];
  const options = {
    createSocket: (url: string) => {
      urls.push(url);
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  };
  const router = new WSRouter(options);

  const first = router.connect('tok');
  sockets[0].emit('open', {});
  await first;
  const second = router.connect('tok');
  sockets[1].emit('open', {});
  await second;

  const sessionOf = (url: string) => new URL(url).searchParams.get('session');
  assert.ok(router.sessionId.length > 0);
  assert.equal(sessionOf(urls[0]), router.sessionId);
  assert.equal(sessionOf(urls[1]), router.sessionId);

  const other = new WSRouter(options);
  assert.notEqual(other.sessionId, router.sessionId);
});

test('WSRouter fetches a fresh auth token before reconnecting', async () => {
  const sockets: MockWebSocket[] = [];
  const urls: string[] = [];
  const router = new WSRouter({
    reconnectDelayMs: 0,
    refreshAuthToken: async () => 'tok-new',
    createSocket: (url) => {
      urls.push(url);
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-old');
  sockets[0].emit('open', {});
  await conn;

  sockets[0].emit('close', {});
  await new Promise((resolve) => setTimeout(resolve, 10));

  assert.equal(urls.length, 2);
  assert.match(urls[0], /auth=tok-old&session=/);
  assert.match(urls[1], /auth=tok-new&session=/);
});

test('WSRouter backs off exponentially between failed reconnects and resets after open', async () => {
  const sockets: MockWebSocket[] = [];
  const delays: number[] = [];
  const pending: (() => void)[] = [];
  const router = new WSRouter({
    reconnectDelayMs: 100,
    maxReconnectDelayMs: 1000,
    reconnectJitterRatio: 0,
    schedule: (callback, delayMs) => {
      delays.push(delayMs);
      pending.push(callback);
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-6');
  sockets[0].emit('open', {});
  await conn;

  // The daemon goes away: every reconnect attempt closes without ever opening.
  sockets[0].emit('close', {});
  for (let attempt = 1; attempt <= 5; attempt++) {
    pending.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    sockets[attempt].emit('close', {});
  }
  assert.deepEqual(delays, [100, 200, 400, 800, 1000, 1000]);

  // Once a reconnect succeeds, the next drop starts from the base delay again.
  pending.shift()?.();
  await new Promise((resolve) => setTimeout(resolve, 0));
  sockets[6].emit('open', {});
  sockets[6].emit('close', {});
  assert.equal(delays.at(-1), 100);
});

test('WSRouter.start keeps retrying until the daemon hands out a token', async () => {
  const urls: string[] = [];
  const delays: number[] = [];
  const pending: (() => void)[] = [];
  let tokenRequests = 0;
  const router = new WSRouter({
    reconnectDelayMs: 100,
    reconnectJitterRatio: 0,
    refreshAuthToken: async () => {
      tokenRequests += 1;
      if (tokenRequests < 3) throw new Error('connection refused');
      return 'tok-late';
    },
    schedule: (callback, delayMs) => {
      delays.push(delayMs);
      pending.push(callback);
    },
    createSocket: (url) => {
      urls.push(url);
      return new MockWebSocket();
    },
  });

  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    router.start();
    for (let i = 0; i < 2; i++) {
      await new Promise((resolve) => setTimeout(resolve, 0));
      pending.shift()?.();
    }
    await new Promise((resolve) => setTimeout(resolve, 0));
  } finally {
    console.warn = originalWarn;
  }

  assert.equal(tokenRequests, 3);
  assert.deepEqual(delays, [100, 200]);
  assert.equal(urls.length, 1);
  assert.match(urls[0], /auth=tok-late&session=/);
});

test('WSRouter.start requires refreshAuthToken', () => {
  assert.throws(() => new WSRouter().start(), /refreshAuthToken/);
});

test('parseAuthResponse reads the at-most-once capability from /auth/token headers', () => {
  assert.deepEqual(parseAuthResponse('tok', FULL_SYNC_AT_MOST_ONCE), {
    token: 'tok',
    capabilities: [FULL_SYNC_AT_MOST_ONCE],
  });
  assert.deepEqual(parseAuthResponse('tok', null), { token: 'tok', capabilities: [] });
  assert.deepEqual(parseAuthResponse('tok', ` one , ${FULL_SYNC_AT_MOST_ONCE} ,two `), {
    token: 'tok',
    capabilities: ['one', FULL_SYNC_AT_MOST_ONCE, 'two'],
  });
});

test('WSRouter sends calls created while disconnected as CALLs, not FULL_SYNC replays', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const pending = router.call<[string, number], boolean>('loader/set_setting', 'demo.key', 1);
  const conn = router.connect('tok-unsent', true);
  sockets[0].emit('open', {});
  await conn;

  const frames = sockets[0].sent.map((raw) => JSON.parse(raw));
  assert.equal(frames[0].type, MessageType.FullSync);
  assert.deepEqual(frames[0].messages, []);
  assert.equal(frames[1].type, MessageType.Call);
  assert.equal(frames[1].route, 'loader/set_setting');

  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: true }),
  });
  assert.equal(await pending, true);
});

test('WSRouter refuses to replay a sent call when at-most-once FULL_SYNC is unavailable', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-old', true);
  sockets[0].emit('open', {});
  await conn;

  const pending = router.call<[string, number], boolean>('loader/set_setting', 'demo.key', 1);
  assert.equal(JSON.parse(sockets[0].sent.at(-1) ?? '{}').type, MessageType.Call);

  const conn2 = router.connect('tok-new', false);
  sockets[1].emit('open', {});
  await conn2;

  await assert.rejects(pending, (err: unknown) => {
    assert.ok(err instanceof IndeterminateOutcomeError);
    assert.match(err.message, /may already have been applied/i);
    return true;
  });
  const frames = sockets[1].sent.map((raw) => JSON.parse(raw));
  assert.deepEqual(frames[0].messages, []);
  assert.equal(
    frames.some((frame) => frame.type === MessageType.Call),
    false,
  );
});

test('WSRouter rejects calls that exceed callTimeoutMs and stops replaying them', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    callTimeoutMs: 10,
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-7');
  sockets[0].emit('open', {});
  await conn;

  await assert.rejects(router.call('slow/never'), /timed out after 10ms/);

  const conn2 = router.connect('tok-7');
  sockets[1].emit('open', {});
  await conn2;
  assert.deepEqual(JSON.parse(sockets[1].sent[0]).messages, []);
});

test('vite steamExternalsPlugin exports named JSX and React bindings', async () => {
  const { renderSteamGlobalModule } = await import('../vite.config.ts');
  const jsxShim = renderSteamGlobalModule('react/jsx-runtime', 'SP_JSX');
  assert.match(jsxShim, /export const jsx\b/);
  assert.match(jsxShim, /export const jsxs\b/);
  assert.match(jsxShim, /export const Fragment\b/);

  const reactShim = renderSteamGlobalModule('react', 'SP_REACT');
  assert.match(reactShim, /export const useState\b/);
  assert.match(reactShim, /export default\b/);

  const viteSrc = readFileSync(new URL('../vite.config.ts', import.meta.url), 'utf8');
  assert.match(viteSrc, /renderSteamGlobalModule/);
});

test('WSRouter rejects unserializable call arguments immediately', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-serialization');
  sockets[0].emit('open', {});
  await conn;

  await assert.rejects(router.call('broken', 1n), /BigInt|serialize/i);
  assert.equal(
    sockets[0].sent.some((raw) => JSON.parse(raw).type === MessageType.Call),
    false,
  );
});

test('WSRouter ignores messages from a superseded socket', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const first = router.connect('tok-stale');
  sockets[0].emit('open', {});
  await first;

  const second = router.connect('tok-stale');
  sockets[1].emit('open', {});
  await second;

  const pending = router.call('loader/get_plugins');
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'stale' }),
  });
  assert.equal(await Promise.race([pending, Promise.resolve('pending')]), 'pending');

  sockets[1].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'fresh' }),
  });
  assert.equal(await pending, 'fresh');
});

test('WSRouter.start enables at-most-once replay from the auth response capability', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    refreshAuthToken: async () => parseAuthResponse('tok-cap', FULL_SYNC_AT_MOST_ONCE),
    reconnectDelayMs: 0,
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  router.start();
  await new Promise((resolve) => setTimeout(resolve, 0));
  sockets[0].emit('open', {});
  const pending = router.call('slow/method');
  sockets[0].emit('close', {});
  await new Promise((resolve) => setTimeout(resolve, 0));
  sockets[1].emit('open', {});

  const sync = JSON.parse(sockets[1].sent[0]);
  assert.equal(sync.type, MessageType.FullSync);
  assert.equal(sync.messages.length, 1);

  sockets[1].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'recovered' }),
  });
  assert.equal(await pending, 'recovered');
});

test('WSRouter onOpen runs after the initial FULL_SYNC flush', async () => {
  const sockets: MockWebSocket[] = [];
  let opened = 0;
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
    onOpen: () => {
      opened += 1;
      assert.equal(JSON.parse(sockets[0].sent[0]).type, MessageType.FullSync);
    },
  });

  const conn = router.connect('tok-on-open');
  assert.equal(opened, 0);
  sockets[0].emit('open', {});
  await conn;
  assert.equal(opened, 1);
});

test('stop closes the socket, rejects pending calls and suppresses reconnects', async () => {
  const sockets: MockWebSocket[] = [];
  let scheduled = 0;
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    schedule: () => {
      scheduled += 1;
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const connected = router.connect('tok');
  sockets[0].emit('open', {});
  await connected;

  const pending = router.call<[], string>('loader/get_plugins');
  assert.equal(sockets[0].sent.length, 2);

  router.stop();
  await assert.rejects(pending, /stopped/);
  assert.equal(sockets[0].closed, 1);

  sockets[0].emit('close', {});
  assert.equal(scheduled, 0, 'a stopped router must not schedule a reconnect');
  assert.equal(sockets.length, 1);
});

test('a stopped router rejects new calls instead of queueing them', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    baseUrl: 'ws://127.0.0.1:1337',
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const connected = router.connect('tok');
  sockets[0].emit('open', {});
  await connected;
  router.stop();

  await assert.rejects(router.call('loader/get_plugins'), /stopped/);
  assert.equal(sockets[0].sent.length, 1, 'a stopped router must not write the call');
});

test('WSRouter applies jitter to reconnect delays and honors reconnectJitterRatio: 0', async () => {
  const mkRouter = (random: () => number, reconnectJitterRatio?: number) => {
    const sockets: MockWebSocket[] = [];
    const delays: number[] = [];
    const router = new WSRouter({
      reconnectDelayMs: 100,
      maxReconnectDelayMs: 1000,
      reconnectJitterRatio,
      random,
      schedule: (_cb, delayMs) => {
        delays.push(delayMs);
        return () => {};
      },
      createSocket: () => {
        const ws = new MockWebSocket();
        sockets.push(ws);
        return ws;
      },
    });
    return { router, sockets, delays };
  };

  const low = mkRouter(() => 0);
  const lowConn = low.router.connect('tok-low');
  low.sockets[0].emit('open', {});
  await lowConn;
  low.sockets[0].emit('close', {});
  assert.ok(low.delays[0] < 100, `expected jittered low delay < 100, got ${low.delays[0]}`);
  assert.ok(low.delays[0] >= 50, `expected bounded low delay >= 50, got ${low.delays[0]}`);
  low.router.stop();

  const high = mkRouter(() => 1);
  const highConn = high.router.connect('tok-high');
  high.sockets[0].emit('open', {});
  await highConn;
  high.sockets[0].emit('close', {});
  assert.ok(high.delays[0] > 100, `expected jittered high delay > 100, got ${high.delays[0]}`);
  assert.ok(high.delays[0] <= 150, `expected bounded high delay <= 150, got ${high.delays[0]}`);
  high.router.stop();

  const exact = mkRouter(() => 0, 0);
  const exactConn = exact.router.connect('tok-exact');
  exact.sockets[0].emit('open', {});
  await exactConn;
  exact.sockets[0].emit('close', {});
  assert.equal(exact.delays[0], 100);
  exact.router.stop();
});

test('WSRouter rejects calls beyond maxPendingCalls and recovers when slots free', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    maxPendingCalls: 2,
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-cap-pending');
  sockets[0].emit('open', {});
  await conn;

  const p1 = router.call<[], string>('slow/one');
  const p2 = router.call<[], string>('slow/two');
  await assert.rejects(router.call('slow/three'), /Too many pending WebSocket calls/);
  assert.equal(sockets[0].sent.length, 3); // FULL_SYNC + 2 CALLs

  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'ok-1' }),
  });
  assert.equal(await p1, 'ok-1');

  const p3 = router.call<[], string>('slow/accepted-again');
  assert.equal(sockets[0].sent.length, 5); // + ReceivedResponse(1) + CALL(3)
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 2, result: 'ok-2' }),
  });
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 3, result: 'ok-3' }),
  });
  assert.equal(await p2, 'ok-2');
  assert.equal(await p3, 'ok-3');
  router.stop();
});

test('WSRouter applies default deadlines and per-route overrides for admin operations', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    callTimeoutMs: 15,
    routeTimeoutsMs: { 'loader/install_plugin': 120 },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });

  const conn = router.connect('tok-route-deadlines');
  sockets[0].emit('open', {});
  await conn;

  const fastTimeout = router.call('plugin/slow');
  const adminCall = router.call<[], string>('loader/install_plugin');

  await assert.rejects(fastTimeout, /timed out after 15ms/);
  await new Promise((resolve) => setTimeout(resolve, 25));
  sockets[0].emit('message', {
    data: JSON.stringify({ type: MessageType.Reply, id: 2, result: 'installed' }),
  });
  assert.equal(await adminCall, 'installed');
  router.stop();
});

test('WSRouter sets a finite default timeout even when callTimeoutMs is omitted', async () => {
  const sockets: MockWebSocket[] = [];
  let scheduledTimeoutMs: number | undefined;
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const origSetTimeout = globalThis.setTimeout;
  globalThis.setTimeout = ((fn: (...args: unknown[]) => void, delay?: number) => {
    scheduledTimeoutMs = delay;
    return origSetTimeout(fn, delay);
  }) as typeof setTimeout;
  try {
    const conn = router.connect('tok-default-timeout');
    sockets[0].emit('open', {});
    await conn;
    const p = router.call('loader/get_plugins');
    assert.ok(
      typeof scheduledTimeoutMs === 'number' && scheduledTimeoutMs > 0,
      `expected positive default call timeout, got ${scheduledTimeoutMs}`,
    );
    sockets[0].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'ok' }),
    });
    assert.equal(await p, 'ok');
  } finally {
    globalThis.setTimeout = origSetTimeout;
    router.stop();
  }
});

type PromiseSettlement =
  | { status: 'resolved' }
  | { status: 'rejected'; reason: unknown }
  | { status: 'pending' };

async function settlement(promise: Promise<unknown>, timeoutMs = 100): Promise<PromiseSettlement> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      promise.then(
        () => ({ status: 'resolved' as const }),
        (reason: unknown) => ({ status: 'rejected' as const, reason }),
      ),
      new Promise<{ status: 'pending' }>((resolve) => {
        timer = setTimeout(() => resolve({ status: 'pending' }), timeoutMs);
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

function assertRejected(result: PromiseSettlement, pattern: RegExp): void {
  assert.equal(result.status, 'rejected', `expected rejection, got ${result.status}`);
  if (result.status === 'rejected') {
    assert.match(String(result.reason), pattern);
  }
}

test('WSRouter.start is idempotent and keeps one active connection attempt', async () => {
  const sockets: MockWebSocket[] = [];
  let tokenRequests = 0;
  const router = new WSRouter({
    refreshAuthToken: async () => {
      tokenRequests += 1;
      return 'tok-idempotent';
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    router.start();
    router.start();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(tokenRequests, 1);
    assert.equal(sockets.length, 1);

    router.start();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(tokenRequests, 1);
    assert.equal(sockets.length, 1);

    sockets[0].emit('open', {});
    router.start();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 1);
  } finally {
    router.stop();
  }
});

test('WSRouter.connect rejects when the socket closes or errors before opening', async () => {
  const sockets: MockWebSocket[] = [];
  const scheduled: (() => void)[] = [];
  const router = new WSRouter({
    reconnectDelayMs: 10,
    reconnectJitterRatio: 0,
    schedule: (callback) => {
      scheduled.push(callback);
      return () => {};
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const closed = router.connect('tok-close');
    sockets[0].emit('close', {});
    const closedResult = await settlement(closed);
    assertRejected(closedResult, /closed before/i);
    assert.equal(scheduled.length, 1);

    const errored = router.connect('tok-error');
    sockets[1].emit('error', { error: new Error('handshake failed') });
    const erroredResult = await settlement(errored);
    assertRejected(erroredResult, /handshake failed/i);
    assert.equal(sockets[1].closed, 1);
    assert.equal(scheduled.length, 2);
    sockets[1].emit('close', {});
    assert.equal(scheduled.length, 2, 'error must not schedule a duplicate reconnect timer');
  } finally {
    router.stop();
  }
});

test('WSRouter.connect supersedes and closes the previous socket', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const first = router.connect('tok-first');
    const firstResult = settlement(first);
    const second = router.connect('tok-second');
    assert.equal(sockets.length, 2);
    assert.equal(sockets[0].closed, 1);

    sockets[0].emit('open', {});
    assert.equal(sockets[0].sent.length, 0, 'a superseded socket must not flush frames');
    assertRejected(await firstResult, /superseded/i);

    sockets[1].emit('open', {});
    assert.equal((await settlement(second)).status, 'resolved');
    assert.equal(JSON.parse(sockets[1].sent[0]).type, MessageType.FullSync);
  } finally {
    router.stop();
  }
});

test('WSRouter.stop settles an in-flight connect promise', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const connecting = router.connect('tok-stopping');
  const result = settlement(connecting);
  router.stop();
  assertRejected(await result, /stopped/i);
  assert.equal(sockets[0].closed, 1);
  sockets[0].emit('open', {});
  assert.equal(sockets[0].sent.length, 0);
});

test('WSRouter.stop cancels the reconnect timer and a stale callback cannot resurrect it', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  let cancels = 0;
  let tokenRequests = 0;
  const router = new WSRouter({
    reconnectDelayMs: 1000,
    refreshAuthToken: async () => {
      tokenRequests += 1;
      return `tok-refreshed-${tokenRequests}`;
    },
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {
        cancels += 1;
      };
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const conn = router.connect('tok-initial');
    sockets[0].emit('open', {});
    await conn;
    sockets[0].emit('close', {});
    assert.equal(callbacks.length, 1);

    router.stop();
    assert.equal(cancels, 1);
    callbacks[0]?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 1);

    router.start();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 2);
    sockets[1].emit('open', {});
    const staleCallback = callbacks[0];
    staleCallback?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 2, 'a stale timer from before stop must be ignored');
  } finally {
    router.stop();
  }
});

test('WSRouter handles createSocket throws and schedules a reconnect without unhandled rejection', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  let attempts = 0;
  const router = new WSRouter({
    refreshAuthToken: async () => 'tok-create',
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {};
    },
    createSocket: () => {
      attempts += 1;
      if (attempts === 1) throw new Error('createSocket boom');
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    router.start();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(attempts, 1);
    assert.equal(callbacks.length, 1);

    callbacks.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(attempts, 2);
    assert.equal(sockets.length, 1);
  } finally {
    router.stop();
  }
});

test('WSRouter enforces a handshake timeout separate from RPC call timeouts', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  const router = new WSRouter({
    handshakeTimeoutMs: 10,
    callTimeoutMs: 1000,
    routeTimeoutsMs: { 'loader/install_plugin': 2000 },
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {};
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const connecting = router.connect('tok-handshake');
    const result = await settlement(connecting);
    assertRejected(result, /handshake.*timed out|timed out.*10ms/i);
    assert.equal(sockets[0].closed, 1);
    assert.equal(callbacks.length, 1);

    callbacks.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 2);
    sockets[1].emit('open', {});
    const call = router.call<[], string>('utilities/ping');
    sockets[1].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'pong' }),
    });
    assert.equal(await call, 'pong');
  } finally {
    router.stop();
  }
});

test('WSRouter snapshots call arguments at enqueue time and replays the same id and snapshot', async () => {
  const sockets: MockWebSocket[] = [];
  let serializations = 0;
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const arg = {
      value: 1,
      toJSON() {
        serializations += 1;
        return { value: this.value };
      },
    };
    const pending = router.call<[string, unknown], string>('loader/set_setting', 'demo.key', arg);
    arg.value = 2;
    assert.equal(serializations, 1, 'arguments must serialize at enqueue time');

    const conn = router.connect('tok-snapshot', true);
    sockets[0].emit('open', {});
    await conn;
    const frames = sockets[0].sent.map((raw) => JSON.parse(raw));
    assert.equal(frames[1].type, MessageType.Call);
    assert.equal(frames[1].id, 1);
    assert.deepEqual(frames[1].args, ['demo.key', { value: 1 }]);

    const conn2 = router.connect('tok-snapshot', true);
    sockets[1].emit('open', {});
    await conn2;
    const sync = JSON.parse(sockets[1].sent[0]);
    assert.equal(sync.type, MessageType.FullSync);
    assert.equal(sync.messages.length, 1);
    assert.equal(sync.messages[0].id, 1);
    assert.deepEqual(sync.messages[0].args, ['demo.key', { value: 1 }]);
    assert.equal(serializations, 1, 'replay must not re-serialize the original arguments');

    sockets[1].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'ok' }),
    });
    assert.equal(await pending, 'ok');
  } finally {
    router.stop();
  }
});

test('WSRouter rejects invalid arguments before enqueue without consuming a message id', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const invalid = router.call('broken', 1n);
    const outcome = await Promise.race([
      invalid.then(
        () => 'resolved',
        (err: unknown) => err,
      ),
      new Promise((resolve) => setTimeout(() => resolve('pending'), 20)),
    ]);
    assert.notEqual(outcome, 'pending');
    assert.notEqual(outcome, 'resolved');
    assert.match(String(outcome), /BigInt|serialize/i);

    const pending = router.call<[], string>('loader/get_plugins');
    const conn = router.connect('tok-invalid-offline');
    sockets[0].emit('open', {});
    await conn;
    const frames = sockets[0].sent.map((raw) => JSON.parse(raw));
    assert.deepEqual(frames[0].messages, []);
    assert.equal(frames.length, 2);
    assert.equal(frames[1].type, MessageType.Call);
    assert.equal(frames[1].id, 1);

    sockets[0].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: [] }),
    });
    assert.deepEqual(await pending, []);
  } finally {
    router.stop();
  }
});

test('WSRouter treats a timeout after send as indeterminate and never retries it as CALL', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    callTimeoutMs: 10,
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const conn = router.connect('tok-timeout', true);
    sockets[0].emit('open', {});
    await conn;
    const pending = router.call('loader/set_setting', 'demo.key', 1);
    await assert.rejects(pending, (err: unknown) => {
      assert.ok(err instanceof IndeterminateOutcomeError);
      assert.match(err.message, /timed out after 10ms/i);
      return true;
    });

    const conn2 = router.connect('tok-timeout', true);
    sockets[1].emit('open', {});
    await conn2;
    const frames = sockets[1].sent.map((raw) => JSON.parse(raw));
    assert.equal(frames[0].type, MessageType.FullSync);
    assert.deepEqual(frames[0].messages, []);
    assert.equal(
      frames.some((frame) => frame.type === MessageType.Call),
      false,
    );
  } finally {
    router.stop();
  }
});

test('WSRouter flushes FULL_SYNC then queued CALLs before onOpen and connect resolution', async () => {
  const sockets: MockWebSocket[] = [];
  const framesAtOpen: MessageType[] = [];
  let connectResolved = false;
  const router = new WSRouter({
    onOpen: () => {
      framesAtOpen.push(...sockets[0].sent.map((raw) => JSON.parse(raw).type));
      assert.equal(connectResolved, false);
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const queued = router.call<[], string>('loader/get_plugins');
    const conn = router.connect('tok-open-order').then(() => {
      connectResolved = true;
    });
    sockets[0].emit('open', {});
    await conn;
    assert.deepEqual(framesAtOpen, [MessageType.FullSync, MessageType.Call]);
    assert.equal(sockets[0].sent.length, 2);

    sockets[0].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: [] }),
    });
    assert.deepEqual(await queued, []);
  } finally {
    router.stop();
  }
});

test('WSRouter handles onOpen exceptions without leaving connect pending', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    onOpen: () => {
      throw new Error('onOpen boom');
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const originalError = console.error;
  console.error = () => {};
  try {
    const conn = router.connect('tok-on-open-throw');
    sockets[0].emit('open', {});
    assert.equal((await settlement(conn)).status, 'resolved');

    const pending = router.call<[], string>('loader/get_plugins');
    sockets[0].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: [] }),
    });
    assert.deepEqual(await pending, []);
  } finally {
    console.error = originalError;
    router.stop();
  }
});

test('WSRouter rejects and reconnects when FULL_SYNC cannot be written', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  const router = new WSRouter({
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {};
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      if (sockets.length === 0) {
        ws.send = () => {
          throw new Error('send FULL_SYNC failed');
        };
      }
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const conn = router.connect('tok-sync-failure');
    sockets[0].emit('open', {});
    const result = await settlement(conn);
    assertRejected(result, /FULL_SYNC|failed/i);
    assert.equal(sockets[0].closed, 1);
    assert.equal(callbacks.length, 1);

    callbacks.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 2);
  } finally {
    router.stop();
  }
});

test('WSRouter preserves queued calls when flushing a pending CALL fails', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  const router = new WSRouter({
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {};
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      if (sockets.length === 0) {
        const originalSend = ws.send.bind(ws);
        ws.send = (data: string) => {
          if (JSON.parse(data).type === MessageType.Call) {
            throw new Error('send CALL failed');
          }
          originalSend(data);
        };
      }
      sockets.push(ws);
      return ws;
    },
  });
  try {
    const pending = router.call<[], string>('loader/get_plugins');
    const conn = router.connect('tok-call-flush-failure');
    sockets[0].emit('open', {});
    const result = await settlement(conn);
    assertRejected(result, /pending|calls|failed/i);
    assert.equal(sockets[0].closed, 1);
    assert.equal(callbacks.length, 1);
    assert.deepEqual(
      sockets[0].sent.map((raw) => JSON.parse(raw).type),
      [MessageType.FullSync],
    );

    callbacks.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 2);
    sockets[1].emit('open', {});
    const frames = sockets[1].sent.map((raw) => JSON.parse(raw));
    assert.equal(frames[0].type, MessageType.FullSync);
    assert.deepEqual(frames[0].messages, []);
    assert.equal(frames[1].type, MessageType.Call);
    assert.equal(frames[1].route, 'loader/get_plugins');

    sockets[1].emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: [] }),
    });
    assert.deepEqual(await pending, []);
  } finally {
    router.stop();
  }
});

test('WSRouter discards an auth refresh that resolves after stop and never opens a socket', async () => {
  const sockets: MockWebSocket[] = [];
  const callbacks: (() => void)[] = [];
  let resolveAuth: (token: string) => void = () => {};
  const router = new WSRouter({
    refreshAuthToken: () => {
      return new Promise<string>((resolve) => {
        resolveAuth = resolve;
      });
    },
    schedule: (callback) => {
      callbacks.push(callback);
      return () => {};
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    router.start();
    router.stop();
    resolveAuth('tok-after-stop');
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 0);
    assert.equal(callbacks.length, 0);
  } finally {
    router.stop();
  }
});

test('WSRouter discards a stale auth refresh across stop/start', async () => {
  const sockets: MockWebSocket[] = [];
  const urls: string[] = [];
  const resolvers: ((token: string) => void)[] = [];
  const router = new WSRouter({
    refreshAuthToken: () =>
      new Promise<string>((resolve) => {
        resolvers.push(resolve);
      }),
    createSocket: (url) => {
      urls.push(url);
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    router.start();
    router.stop();
    router.start();
    assert.equal(resolvers.length, 2);
    resolvers[0]?.('tok-old-generation');
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 0);

    resolvers[1]?.('tok-new-generation');
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 1);
    assert.match(urls[0], /auth=tok-new-generation&session=/);
  } finally {
    router.stop();
  }
});

test('WSRouter connection monitor emits only real open/close/stop transitions', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    schedule: () => () => {},
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const events: boolean[] = [];
  const unsubscribe = router.subscribeConnection((connected) => events.push(connected));
  try {
    assert.equal(router.isConnected(), false);
    assert.deepEqual(events, []);

    const first = router.connect('tok-monitor-a');
    sockets[0].emit('open', {});
    await first;
    assert.equal(router.isConnected(), true);
    assert.deepEqual(events, [true]);

    // Repeated close/error notifications on the same dead attempt must not emit duplicates.
    sockets[0].emit('error', { error: new Error('connection dropped') });
    assert.equal(router.isConnected(), false);
    sockets[0].emit('close', {});
    assert.deepEqual(events, [true, false]);

    const second = router.connect('tok-monitor-b');
    sockets[1].emit('open', {});
    await second;
    assert.deepEqual(events, [true, false, true]);

    router.stop();
    assert.equal(router.isConnected(), false);
    assert.deepEqual(events, [true, false, true, false]);
    unsubscribe();
    assert.equal(events.length, 4);
  } finally {
    unsubscribe();
    router.stop();
  }
});

test('WSRouter faults an auth refresh timeout into backoff and aborts the refresh signal', async () => {
  const sockets: MockWebSocket[] = [];
  const urls: string[] = [];
  const signals: AbortSignal[] = [];
  const scheduled: (() => void)[] = [];
  const delays: number[] = [];
  let refreshCalls = 0;
  let resolveLate: (token: string) => void = () => {};
  const router = new WSRouter({
    authTimeoutMs: 10,
    reconnectDelayMs: 100,
    reconnectJitterRatio: 0,
    refreshAuthToken: (signal) => {
      refreshCalls += 1;
      signals.push(signal);
      if (refreshCalls === 1) {
        return new Promise<string>((resolve) => {
          resolveLate = resolve;
        });
      }
      return Promise.resolve('tok-after-timeout');
    },
    schedule: (callback, delayMs) => {
      delays.push(delayMs);
      scheduled.push(callback);
      return () => {};
    },
    createSocket: (url) => {
      urls.push(url);
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    router.start();
    assert.equal(refreshCalls, 1);
    await new Promise((resolve) => setTimeout(resolve, 25));

    assert.equal(signals[0]?.aborted, true);
    assert.deepEqual(delays, [100]);
    assert.equal(scheduled.length, 1);
    assert.equal(sockets.length, 0);

    // A token resolving after the timeout is discarded and cannot open a socket.
    resolveLate('tok-too-late');
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(sockets.length, 0);

    scheduled.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(refreshCalls, 2);
    assert.equal(sockets.length, 1);
    assert.match(urls[0] ?? '', /auth=tok-after-timeout&session=/);
  } finally {
    console.warn = originalWarn;
    router.stop();
  }
});

test('WSRouter.stop cancels an in-flight auth refresh timeout', async () => {
  const sockets: MockWebSocket[] = [];
  let signal: AbortSignal | undefined;
  let scheduled = 0;
  const router = new WSRouter({
    authTimeoutMs: 10,
    refreshAuthToken: (nextSignal) => {
      signal = nextSignal;
      return new Promise<string>(() => {});
    },
    schedule: () => {
      scheduled += 1;
    },
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    router.start();
    router.stop();
    assert.equal(signal?.aborted, true);
    await new Promise((resolve) => setTimeout(resolve, 30));
    assert.equal(scheduled, 0);
    assert.equal(sockets.length, 0);
  } finally {
    router.stop();
  }
});

test('WSRouter rejects an unsent call timeout with LocalCallTimeoutError', async () => {
  const sockets: MockWebSocket[] = [];
  const router = new WSRouter({
    callTimeoutMs: 10,
    createSocket: () => {
      const ws = new MockWebSocket();
      sockets.push(ws);
      return ws;
    },
  });
  try {
    await assert.rejects(router.call('loader/get_plugins'), (err: unknown) => {
      assert.ok(err instanceof LocalCallTimeoutError);
      assert.equal(err.code, 'LocalCallTimeout');
      assert.equal(err instanceof IndeterminateOutcomeError, false);
      return true;
    });

    const conn = router.connect('tok-unsent-timeout', true);
    sockets[0].emit('open', {});
    await conn;
    const frames = sockets[0].sent.map((raw) => JSON.parse(raw));
    assert.deepEqual(frames[0].messages, []);
    assert.equal(
      frames.some((frame) => frame.type === MessageType.Call),
      false,
      'a locally timed-out unsent call must not be flushed later',
    );
  } finally {
    router.stop();
  }
});
