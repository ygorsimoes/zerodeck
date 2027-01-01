// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';

test('store notifies subscribers on changes, supports functional updates and unsubscribes', async () => {
  const { createStore } = await import('../src/state/store.ts');
  const store = createStore(0, (a, b) => Object.is(a, b));
  const seen: number[] = [];
  const unsubscribe = store.subscribe((value) => seen.push(value));

  assert.equal(store.get(), 0);
  store.set(1);
  store.set((previous) => previous + 2);
  store.set(3);
  assert.equal(store.get(), 3);
  assert.deepEqual(seen, [1, 3]);

  unsubscribe();
  store.set(4);
  assert.deepEqual(seen, [1, 3]);
  assert.equal(store.get(), 4);
});

test('store equality suppresses no-op writes and custom equality can compare objects', async () => {
  const { createStore } = await import('../src/state/store.ts');
  const plain = createStore({ count: 0 });
  const plainSeen: number[] = [];
  plain.subscribe((value) => plainSeen.push(value.count));
  plain.set({ count: 0 });
  assert.deepEqual(plainSeen, [0], 'Object.is compares object identity');

  const shaped = createStore(
    { count: 0, label: 'a' },
    (previous, next) => previous.count === next.count,
  );
  let emits = 0;
  shaped.subscribe(() => {
    emits += 1;
  });
  shaped.set({ count: 0, label: 'b' });
  assert.equal(emits, 0);
  shaped.set({ count: 1, label: 'b' });
  assert.equal(emits, 1);
});

test('store isolates listeners from throws and subscription changes during dispatch', async () => {
  const { createStore } = await import('../src/state/store.ts');
  const store = createStore(0);
  const seen: string[] = [];
  let unsubscribeSecond = () => {};
  store.subscribe(() => {
    seen.push('first');
    unsubscribeSecond();
    throw new Error('listener failed');
  });
  const second = (value: number) => seen.push(`second:${value}`);
  unsubscribeSecond = store.subscribe(second);

  store.set(1);
  assert.deepEqual(seen, ['first', 'second:1'], 'throwing or unsubscribing listeners isolate');

  store.set(2);
  assert.deepEqual(seen, ['first', 'second:1', 'first']);
});

test('useStore renders selected state, skips equal slices and cleans up on unmount', async () => {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  const { act, createElement } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { createStore, useStore } = await import('../src/state/store.ts');

  const store = createStore({ count: 1, label: 'one' });
  let subscriptions = 0;
  let unsubscriptions = 0;
  const originalSubscribe = store.subscribe;
  const trackedStore = {
    ...store,
    subscribe: (listener: (value: { count: number; label: string }) => void) => {
      subscriptions += 1;
      const unsubscribe = originalSubscribe(listener);
      return () => {
        unsubscriptions += 1;
        unsubscribe();
      };
    },
  };
  const selectCount = (state: { count: number; label: string }) => state.count;
  let renders = 0;
  function Probe() {
    renders += 1;
    const count = useStore(trackedStore, selectCount);
    return createElement('span', { 'data-testid': 'count' }, String(count));
  }
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  try {
    await act(async () => {
      root.render(createElement(Probe));
    });
    const read = () => dom.window.document.querySelector('[data-testid="count"]')?.textContent;
    assert.equal(read(), '1');
    assert.equal(subscriptions, 1);
    const rendersBefore = renders;

    await act(async () => {
      store.set((previous) => ({ ...previous, label: 'two' }));
    });
    assert.equal(renders, rendersBefore, 'equal selected slice must not rerender');
    assert.equal(read(), '1');

    await act(async () => {
      store.set((previous) => ({ ...previous, count: 2 }));
    });
    assert.equal(read(), '2');
    assert.ok(renders > rendersBefore);
  } finally {
    await act(async () => {
      root.unmount();
    });
  }
  assert.equal(unsubscriptions, 1);
  const rendersAfterUnmount = renders;
  store.set((previous) => ({ ...previous, count: 3 }));
  assert.equal(renders, rendersAfterUnmount, 'unmounted hook ignores later store writes');
});
