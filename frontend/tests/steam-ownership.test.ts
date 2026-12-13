import assert from 'node:assert/strict';
import test from 'node:test';

import { claimOwner, type OwnerMark, releaseOwner } from '../src/steam/ownership.ts';

function owner(instance: string): OwnerMark {
  return { instance, context: 'ctx', attempt: 'attempt' };
}

test('an older ZeroDeck owner is stale while a foreign loader is not claimed', () => {
  const scope: Record<string, unknown> = {
    __zerodeckOwner: owner('old'),
    DeckyPluginLoader: {},
    deckyAuthToken: 'ours',
  };
  assert.equal(claimOwner(scope, owner('new')), 'stale');
  assert.deepEqual(scope.__zerodeckOwner, owner('new'));
  assert.equal(claimOwner({ DeckyPluginLoader: {} }, owner('new')), 'foreign');
});

test('claiming an empty scope installs the owner marker once', () => {
  const scope: Record<string, unknown> = {};
  assert.equal(claimOwner(scope, owner('new')), 'owned');
  assert.deepEqual(scope.__zerodeckOwner, owner('new'));
  assert.equal(claimOwner(scope, owner('new')), 'owned');
});

test('release removes only the matching owner', () => {
  const scope: Record<string, unknown> = { __zerodeckOwner: owner('new') };
  releaseOwner(scope, owner('old'));
  assert.deepEqual(scope.__zerodeckOwner, owner('new'));
  releaseOwner(scope, owner('new'));
  assert.equal('__zerodeckOwner' in scope, false);
});
