import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
  FULL_SYNC_AT_MOST_ONCE,
  IndeterminateOutcomeError,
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
      schedule: (_cb, delayMs) => delays.push(delayMs),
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
