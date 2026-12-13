import assert from 'node:assert/strict';
import test from 'node:test';

import { registerCleanup, runCleanup } from '../src/qam/teardown.ts';

test('cleanup runs once and in reverse registration order', () => {
  runCleanup();
  const order: string[] = [];
  registerCleanup(() => order.push('first'));
  registerCleanup(() => order.push('second'));
  runCleanup();
  runCleanup();
  assert.deepEqual(order, ['second', 'first']);
});

test('a throwing cleanup does not stop the remaining cleanup', () => {
  runCleanup();
  const order: string[] = [];
  registerCleanup(() => order.push('last'));
  registerCleanup(() => {
    throw new Error('boom');
  });
  registerCleanup(() => order.push('first'));
  assert.doesNotThrow(() => runCleanup());
  assert.deepEqual(order, ['first', 'last']);
});

test('uninstall teardown removes only ZeroDeck ownership', async () => {
  const { teardownForUninstall } = await import('../src/qam/teardown.ts');
  const foreign = { DeckyPluginLoader: {} };
  const owned = {
    __zerodeckOwner: { instance: 'x', context: 'c', attempt: 'a' },
    __zerodeckQamTab: {},
  };
  teardownForUninstall(owned);
  teardownForUninstall(foreign);
  assert.equal('__zerodeckOwner' in owned, false);
  assert.equal('__zerodeckQamTab' in owned, false);
  assert.equal('DeckyPluginLoader' in foreign, true);
});
