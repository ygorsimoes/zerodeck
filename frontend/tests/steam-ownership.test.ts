import assert from 'node:assert/strict';
import test from 'node:test';

import {
  claimOwner,
  createOwnership,
  type OwnerMark,
  PropertyTransaction,
  releaseOwner,
  updateOwnerAttempt,
} from '../src/steam/ownership.ts';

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

test('borrowed Steam React globals are never foreign-loader indicators', () => {
  const scope: Record<string, unknown> = {
    SP_REACT: {},
    SP_REACTDOM: {},
    SP_JSX: {},
  };
  assert.equal(claimOwner(scope, owner('new')), 'owned');
  assert.deepEqual(scope.__zerodeckOwner, owner('new'));
});

test('explicit third-party loader artifacts still block ownership', () => {
  for (const artifact of [
    'DeckyPluginLoader',
    'DeckyBackend',
    'deckyAuthToken',
    '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
  ]) {
    assert.equal(claimOwner({ [artifact]: {} }, owner('new')), 'foreign', artifact);
  }
});

test('ownership tracks original descriptors, restores in reverse order and preserves changes', () => {
  const scope: Record<string, unknown> = {};
  Object.defineProperty(scope, 'first', {
    value: 'original-first',
    writable: true,
    enumerable: false,
    configurable: true,
  });
  const mark: OwnerMark = { instance: 'i', context: 'c', attempt: 'a', mount: 'm1' };
  assert.equal(claimOwner(scope, mark), 'owned');
  const owned = createOwnership(scope, mark);
  const order: string[] = [];
  scope.__order = order;
  assert.equal(owned.publish('first', 'published-first'), true);
  assert.equal(owned.publish('second', 'published-second'), true);
  assert.equal(owned.publish('third', 'published-third'), true);
  // A third-party replacement of `third` must not be removed by our teardown.
  scope.third = 'third-party';
  const descriptor = Object.getOwnPropertyDescriptor(scope, 'first');
  assert.equal(descriptor?.enumerable, false);
  owned.restore();
  assert.equal(scope.first, 'original-first');
  assert.equal(Object.getOwnPropertyDescriptor(scope, 'first')?.enumerable, false);
  assert.equal('second' in scope, false);
  assert.equal(scope.third, 'third-party');
  owned.restore();
  assert.equal(scope.first, 'original-first');
});

test('a stale mount teardown cannot delete or overwrite a newer mount', () => {
  const scope: Record<string, unknown> = {};
  const first: OwnerMark = { instance: 'i', context: 'c', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, first), 'owned');
  const oldOwnership = createOwnership(scope, first);
  assert.equal(oldOwnership.publish('DFL', { owner: 'old' }), true);

  const second: OwnerMark = { instance: 'i', context: 'c', attempt: 'a2', mount: 'm2' };
  assert.equal(claimOwner(scope, second), 'stale');
  const newOwnership = createOwnership(scope, second);
  assert.equal(newOwnership.publish('DFL', { owner: 'new' }), true);

  oldOwnership.restore();
  assert.deepEqual(scope.__zerodeckOwner, second);
  assert.deepEqual(scope.DFL, { owner: 'new' });
  releaseOwner(scope, first);
  assert.deepEqual(scope.__zerodeckOwner, second);
  releaseOwner(scope, second);
  assert.equal('__zerodeckOwner' in scope, false);
});

test('a new mount restores its publications after the stale teardown already ran', () => {
  const scope: Record<string, unknown> = {};
  const first: OwnerMark = { instance: 'i', context: 'c', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, first), 'owned');
  const oldOwnership = createOwnership(scope, first);
  assert.equal(oldOwnership.publish('DFL', { owner: 'old' }), true);
  oldOwnership.restore();
  releaseOwner(scope, first);
  assert.equal('DFL' in scope, false);

  const second: OwnerMark = { instance: 'i', context: 'c', attempt: 'a2', mount: 'm2' };
  assert.equal(claimOwner(scope, second), 'owned');
  const newOwnership = createOwnership(scope, second);
  assert.equal(newOwnership.publish('DFL', { owner: 'new' }), true);
  newOwnership.restore();
  releaseOwner(scope, second);
  assert.equal('DFL' in scope, false);
  assert.equal('__zerodeckOwner' in scope, false);
});

test('mount identity is separate from the adopted CEF attempt', () => {
  const scope: Record<string, unknown> = {};
  const mounted: OwnerMark = { instance: 'i', context: 'c', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, mounted), 'owned');
  const adopted: OwnerMark = { ...mounted, attempt: 'a2' };
  assert.equal(claimOwner(scope, adopted), 'owned');
  assert.equal(scope.__zerodeckOwner instanceof Object, true);
  assert.deepEqual(updateOwnerAttempt(scope, mounted, 'a3'), {
    instance: 'i',
    context: 'c',
    attempt: 'a3',
    mount: 'm1',
  });
  releaseOwner(scope, mounted);
  assert.equal('__zerodeckOwner' in scope, false);
});

test('publication identity prevents a stale transaction from deleting the same singleton value', () => {
  const scope: Record<string, unknown> = {};
  const shared = { singleton: true };
  const oldTransaction = new PropertyTransaction(scope);
  assert.equal(oldTransaction.publish('DFL', shared), true);
  const newTransaction = new PropertyTransaction(scope);
  assert.equal(newTransaction.publish('DFL', shared), true);

  oldTransaction.restore();
  // Without publication identity the old transaction would delete the property because the value
  // is still the shared singleton reference.
  assert.equal('DFL' in scope, true);
  assert.equal(scope.DFL, shared);
  newTransaction.restore();
  assert.equal(scope.DFL, shared);
});

test('property transaction ignores a throwing getter on a preexisting property', () => {
  const scope: Record<string, unknown> = {};
  Object.defineProperty(scope, 'guarded', {
    get() {
      throw new Error('lazy getter');
    },
    configurable: true,
    enumerable: true,
  });
  const transaction = new PropertyTransaction(scope);
  assert.equal(transaction.publish('guarded', 'ours'), true);
  assert.equal(scope.guarded, 'ours');
  transaction.restore();
  assert.equal(typeof Object.getOwnPropertyDescriptor(scope, 'guarded')?.get, 'function');
  assert.throws(() => scope.guarded);
});
