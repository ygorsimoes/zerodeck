import assert from 'node:assert/strict';
import { test, vi } from 'vite-plus/test';

import type { CefSnapshot } from '../src/qam/inspector.ts';
import { Inspector } from '../src/qam/inspector.ts';

function deferred<T>() {
  let resolve!: (value: T) => void;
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

const installed = {
  version: '0.1.7',
  build_id: 'build-a',
  safe_mode: false,
  python_host_ready: true,
};

const activeCef: CefSnapshot = {
  ok: true,
  state: 'active',
  environment: { client_running: true, cef_marker: 'present' },
};

test('inspector polls only between start and stop and stops idempotently', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  const signals: Array<AbortSignal | undefined> = [];
  let fetchCalls = 0;
  let healthCalls = 0;
  let updateCalls = 0;
  let systemRefreshes = 0;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => 'tok',
    router: {
      call: async (route: string) => {
        if (route === 'zerodeck/health') {
          healthCalls += 1;
          return [{ name: 'Demo', state: 'Running' }];
        }
        if (route === 'zerodeck/update_status') {
          updateCalls += 1;
          return { installed, update: { outcome: 'never' } };
        }
        return [];
      },
    } as never,
    fetchCefState: async (_origin, _token, signal) => {
      fetchCalls += 1;
      signals.push(signal);
      return activeCef;
    },
    refreshSystem: async () => {
      systemRefreshes += 1;
    },
  });

  try {
    assert.equal(inspector.store.get().cefState, 'unknown');
    assert.equal(fetchCalls, 0);
    inspector.start();
    inspector.start();
    await flush();
    assert.equal(fetchCalls, 1, 'start is idempotent and polls immediately');
    assert.equal(healthCalls, 1);
    assert.equal(updateCalls, 1);
    assert.equal(systemRefreshes, 1);
    const state = inspector.store.get();
    assert.equal(state.cefState, 'active');
    assert.deepEqual(state.environment, activeCef.environment);
    assert.equal(state.health.Demo?.state, 'Running');
    assert.deepEqual(state.update, { outcome: 'never' });
    assert.equal(state.installed?.version, '0.1.7');

    vi.advanceTimersByTime(4999);
    await flush();
    assert.equal(fetchCalls, 1);
    vi.advanceTimersByTime(1);
    await flush();
    assert.equal(fetchCalls, 2);
    assert.equal(healthCalls, 2);

    inspector.stop();
    inspector.stop();
    vi.advanceTimersByTime(20_000);
    await flush();
    assert.equal(fetchCalls, 2, 'stop clears the interval and is idempotent');
    assert.equal(healthCalls, 2);
    assert.equal(updateCalls, 2);
    assert.equal(systemRefreshes, 2);

    inspector.start();
    await flush();
    assert.equal(fetchCalls, 3, 'restart polls immediately');
    inspector.stop();
  } finally {
    inspector.stop();
    vi.useRealTimers();
  }
});

test('inspector never overlaps polls and shares the in-flight promise with refresh', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  let current = deferred<CefSnapshot>();
  let fetchCalls = 0;
  let healthCalls = 0;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
    router: {
      call: async (route: string) => {
        if (route === 'zerodeck/health') {
          healthCalls += 1;
          return [];
        }
        if (route === 'zerodeck/update_status') return { installed, update: { outcome: 'never' } };
        return [];
      },
    } as never,
    fetchCefState: () => {
      fetchCalls += 1;
      return current.promise;
    },
  });

  try {
    inspector.start();
    await flush();
    assert.equal(fetchCalls, 1);
    const first = inspector.refresh();
    const second = inspector.refresh();
    assert.equal(first, second, 'concurrent refreshes share one promise');
    vi.advanceTimersByTime(15_000);
    await flush();
    assert.equal(fetchCalls, 1, 'timer ticks during an in-flight poll are ignored');
    assert.equal(healthCalls, 1);

    current.resolve(activeCef);
    await flush();
    assert.equal(inspector.store.get().cefState, 'active');

    current = deferred<CefSnapshot>();
    vi.advanceTimersByTime(5000);
    await flush();
    assert.equal(fetchCalls, 2, 'the next tick polls again after settlement');
    current.resolve({ ok: true, state: 'degraded', environment: null });
    await flush();
    assert.equal(inspector.store.get().cefState, 'degraded');
  } finally {
    inspector.stop();
    vi.useRealTimers();
  }
});

test('inspector aborts and discards stale replies after stop, then accepts the new generation', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  const first = deferred<CefSnapshot>();
  const second = deferred<CefSnapshot>();
  const queue = [first, second];
  const signals: Array<AbortSignal | undefined> = [];
  let fetchCalls = 0;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => 'tok',
    router: {
      call: async (route: string) => {
        if (route === 'zerodeck/health') return [];
        if (route === 'zerodeck/update_status') return { installed, update: { outcome: 'never' } };
        return [];
      },
    } as never,
    fetchCefState: (_origin, _token, signal) => {
      fetchCalls += 1;
      signals.push(signal);
      return (queue.shift() ?? deferred<CefSnapshot>()).promise;
    },
  });

  try {
    inspector.start();
    await flush();
    assert.equal(fetchCalls, 1);
    const firstSignal = signals[0];
    assert.equal(firstSignal?.aborted, false);
    inspector.stop();
    assert.equal(firstSignal?.aborted, true, 'stop aborts the active CEF fetch');

    first.resolve({ ok: true, state: 'stale', environment: null });
    await flush();
    assert.equal(inspector.store.get().cefState, 'unknown', 'stale reply after stop is dropped');

    inspector.start();
    await flush();
    assert.equal(fetchCalls, 2);
    second.resolve({ ok: true, state: 'fresh', environment: null });
    await flush();
    assert.equal(inspector.store.get().cefState, 'fresh');

    // A reply from an older generation resolving after the new one must still be ignored.
    const third = deferred<CefSnapshot>();
    queue.push(third);
    inspector.stop();
    inspector.start();
    await flush();
    assert.equal(fetchCalls, 3);
    inspector.stop();
    third.resolve({ ok: true, state: 'late', environment: null });
    await flush();
    assert.equal(inspector.store.get().cefState, 'fresh', 'late reply after stop is dropped');
  } finally {
    inspector.stop();
    vi.useRealTimers();
  }
});

test('inspector skips polls while canPoll is false and resumes on the next tick', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  let connected = false;
  let fetchCalls = 0;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => 'tok',
    canPoll: () => connected,
    router: {
      call: async (route: string) => {
        if (route === 'zerodeck/health') return [];
        if (route === 'zerodeck/update_status') return { installed, update: { outcome: 'never' } };
        return [];
      },
    } as never,
    fetchCefState: async () => {
      fetchCalls += 1;
      return activeCef;
    },
  });

  try {
    inspector.start();
    await flush();
    assert.equal(fetchCalls, 0, 'disconnected start must not poll');
    connected = true;
    vi.advanceTimersByTime(5000);
    await flush();
    assert.equal(fetchCalls, 1, 'the next tick resumes once connected');
    connected = false;
    vi.advanceTimersByTime(5000);
    await flush();
    assert.equal(fetchCalls, 1, 'ticks are skipped again after disconnecting');
  } finally {
    inspector.stop();
    vi.useRealTimers();
  }
});

test('inspector degrades on failures while preserving previous successful fields', async () => {
  let fail = false;
  let fetchThrows = false;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => 'tok',
    router: {
      call: async (route: string) => {
        if (fail) throw new Error('offline');
        if (route === 'zerodeck/health') return [{ name: 'Demo', state: 'Running' }];
        if (route === 'zerodeck/update_status') return { installed, update: { outcome: 'never' } };
        return [];
      },
    } as never,
    fetchCefState: async () => {
      if (fetchThrows) throw new Error('network down');
      return activeCef;
    },
    refreshSystem: async () => {
      if (fail) throw new Error('system offline');
    },
  });

  await inspector.refresh();
  assert.equal(inspector.store.get().cefState, 'active');
  assert.equal(inspector.store.get().installed?.version, '0.1.7');

  fail = true;
  fetchThrows = true;
  await inspector.refresh();
  const state = inspector.store.get();
  assert.match(state.cefState, /unavailable/);
  assert.deepEqual(state.environment, activeCef.environment);
  assert.equal(state.health.Demo?.state, 'Running');
  assert.equal(state.installed?.version, '0.1.7');
});

test('inspector stop/start serializes health and update RPCs across generations', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  const health = [deferred<unknown[]>(), deferred<unknown[]>()];
  const updates = [deferred<unknown>(), deferred<unknown>()];
  let healthCalls = 0;
  let updateCalls = 0;
  const inspector = new Inspector({
    origin: 'http://127.0.0.1:1337',
    getToken: () => 'tok',
    router: {
      call: (route: string) => {
        if (route === 'zerodeck/health') {
          const pending = health[healthCalls];
          healthCalls += 1;
          assert.ok(pending);
          return pending.promise;
        }
        if (route === 'zerodeck/update_status') {
          const pending = updates[updateCalls];
          updateCalls += 1;
          assert.ok(pending);
          return pending.promise;
        }
        return Promise.resolve([]);
      },
    } as never,
    fetchCefState: async () => activeCef,
  });

  try {
    inspector.start();
    await flush();
    assert.equal(healthCalls, 1);
    assert.equal(updateCalls, 1);

    inspector.stop();
    inspector.start();
    await flush();
    assert.equal(healthCalls, 1, 'the new generation waits for the in-flight health RPC');
    assert.equal(updateCalls, 1, 'the new generation waits for the in-flight update_status RPC');

    health[0]?.resolve([{ name: 'Old', state: 'Running' }]);
    updates[0]?.resolve({
      installed,
      update: { outcome: 'never' },
    });
    await flush();
    await flush();
    assert.equal(healthCalls, 2, 'health polls again once the old RPC settles');
    assert.equal(updateCalls, 2, 'update_status polls again once the old RPC settles');
    assert.deepEqual(inspector.store.get().health, {}, 'the stale generation never applies state');

    const installedB = { ...installed, build_id: 'build-b' };
    health[1]?.resolve([{ name: 'New', state: 'Running' }]);
    updates[1]?.resolve({
      installed: installedB,
      update: { outcome: 'never' },
    });
    await flush();
    const state = inspector.store.get();
    assert.equal(state.health.New?.state, 'Running');
    assert.equal(state.health.Old, undefined, 'stale health rows are dropped');
    assert.equal(state.installed?.build_id, 'build-b');
  } finally {
    inspector.stop();
    vi.useRealTimers();
  }
});
