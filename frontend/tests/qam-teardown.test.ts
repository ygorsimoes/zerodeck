import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  registerCleanup,
  runCleanup,
  runCleanupSteps,
  teardownForUninstall,
} from '../src/qam/teardown.ts';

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

test('teardown steps run in reverse order, isolate failures and are one-shot', () => {
  const order: string[] = [];
  const steps = [
    () => order.push('first'),
    () => {
      throw new Error('boom');
    },
    () => order.push('last'),
  ];
  assert.doesNotThrow(() => runCleanupSteps(steps));
  assert.deepEqual(order, ['last', 'first']);
  runCleanupSteps(steps);
  assert.deepEqual(order, ['last', 'first']);
});

test('uninstall teardown survives non-configurable ZeroDeck state', () => {
  const scope: Record<string, unknown> = {};
  Object.defineProperty(scope, '__zerodeckOwner', {
    value: {},
    configurable: false,
  });
  scope.__zerodeckQamTab = {};
  assert.doesNotThrow(() => teardownForUninstall(scope));
  assert.equal('__zerodeckQamTab' in scope, false);
});
