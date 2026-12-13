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
