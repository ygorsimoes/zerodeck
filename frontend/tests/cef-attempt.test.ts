import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { adoptCefAttempt, isSuperseded, readInjection } from '../src/cef-attempt.ts';

test('the injection tuple comes from the module URL, not newer page globals', () => {
  const owner = readInjection(
    'http://127.0.0.1:1337/frontend/index.js?cef_instance=a&cef_context=c&cef_attempt=7',
    { instance: 'b', context: 'c', attempt: '8' },
  );
  assert.deepEqual(owner, { instance: 'a', context: 'c', attempt: '7' });
});

test('a bundle without a URL attempt falls back to the page globals', () => {
  const owner = readInjection('http://127.0.0.1:1337/frontend/index.js', {
    instance: 'a',
    attempt: '3',
  });
  assert.deepEqual(owner, { instance: 'a', context: '', attempt: '3' });
});

test('only an older attempt is superseded', () => {
  assert.equal(isSuperseded({ attempt: '7' }, '8'), true);
  assert.equal(isSuperseded({ attempt: '8' }, '8'), false);
  // A direct load (no attempt) and a page that has not recorded one yet are never stale.
  assert.equal(isSuperseded({ attempt: '' }, '8'), false);
  assert.equal(isSuperseded({ attempt: '7' }, undefined), false);
});

test('adoptCefAttempt accepts a newer attempt for the same context', () => {
  const current = { instance: 'inst-1', context: 'ctx-1', attempt: 'att-1' };
  assert.deepEqual(
    adoptCefAttempt(current, { instance: 'inst-2', context: 'ctx-1', attempt: 'att-2' }),
    { instance: 'inst-2', context: 'ctx-1', attempt: 'att-2' },
  );
  assert.equal(
    adoptCefAttempt(current, { instance: 'inst-2', context: 'ctx-2', attempt: 'att-2' }),
    null,
  );
  assert.equal(
    adoptCefAttempt(current, { instance: 'inst-2', context: 'ctx-1', attempt: '' }),
    null,
  );
});

test('the mount identity is read from the module URL and survives attempt adoption', () => {
  const mounted = readInjection(
    'http://127.0.0.1:1337/frontend/index.js?cef_instance=a&cef_context=c&cef_attempt=7&cef_mount=mount-1',
  );
  assert.equal(mounted.mount, 'mount-1');
  assert.deepEqual(adoptCefAttempt(mounted, { instance: 'a', context: 'c', attempt: '8' }), {
    instance: 'a',
    context: 'c',
    attempt: '8',
    mount: 'mount-1',
  });
  assert.equal(
    adoptCefAttempt(mounted, { instance: 'a', context: 'c', attempt: '8', mount: 'mount-2' }),
    null,
  );
});
