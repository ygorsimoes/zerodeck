import assert from 'node:assert/strict';
import test from 'node:test';

import { isSuperseded, readInjection } from '../src/cef-attempt.ts';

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
