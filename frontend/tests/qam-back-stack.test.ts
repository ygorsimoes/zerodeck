import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { type BackHandler, type BackStack, createBackStack } from '../src/qam/back-stack.ts';

test('back stack pops handlers in LIFO order', () => {
  const stack: BackStack = createBackStack();
  const calls: string[] = [];
  const first: BackHandler = () => calls.push('first');
  const second: BackHandler = () => calls.push('second');
  assert.equal(stack.size(), 0);
  stack.push(first);
  stack.push(second);
  assert.equal(stack.size(), 2);
  assert.equal(stack.back(), true);
  assert.deepEqual(calls, ['second']);
  assert.equal(stack.size(), 1);
  assert.equal(stack.back(), true);
  assert.deepEqual(calls, ['second', 'first']);
  assert.equal(stack.size(), 0);
  assert.equal(stack.back(), false);
  assert.deepEqual(calls, ['second', 'first']);
});

test('pop removes the top handler without invoking it and reports whether one existed', () => {
  const stack = createBackStack();
  let calls = 0;
  stack.push(() => {
    calls += 1;
  });
  assert.equal(stack.pop(), true);
  assert.equal(calls, 0);
  assert.equal(stack.size(), 0);
  assert.equal(stack.pop(), false);
  assert.equal(stack.back(), false);
  assert.equal(calls, 0);
});

test('a handler can push and pop while consuming Back', () => {
  const stack = createBackStack();
  const calls: string[] = [];
  stack.push(() => {
    calls.push('outer');
    stack.push(() => calls.push('nested'));
  });
  stack.push(() => calls.push('top'));
  assert.equal(stack.back(), true);
  assert.equal(stack.back(), true);
  assert.equal(stack.size(), 1);
  assert.equal(stack.back(), true);
  assert.equal(stack.size(), 0);
  assert.deepEqual(calls, ['top', 'outer', 'nested']);
});
