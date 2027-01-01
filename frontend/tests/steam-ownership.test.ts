import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  claimOwner,
  clearOwnershipHandoff,
  createOwnership,
  type OwnerMark,
  offerOwnershipHandoff,
  PropertyTransaction,
  releaseOwner,
  rollbackPendingOwnershipHandoff,
  takeOwnershipHandoff,
  updateOwnerAttempt,
} from '../src/steam/ownership.ts';

function owner(instance: string): OwnerMark {
  return { instance, context: 'ctx', attempt: 'attempt' };
}

test('an older ZeroDeck owner is stale when no foreign loader is present', () => {
  const scope: Record<string, unknown> = {
    __zerodeckOwner: owner('old'),
    SP_REACT: {},
    SP_REACTDOM: {},
  };
  assert.equal(claimOwner(scope, owner('new')), 'stale');
  assert.deepEqual(scope.__zerodeckOwner, owner('new'));
  assert.equal(claimOwner({ DeckyPluginLoader: {} }, owner('new')), 'foreign');
});

test('a stale ZeroDeck marker cannot justify overwriting explicit third-party artifacts', () => {
  for (const artifact of [
    'DeckyPluginLoader',
    'DeckyBackend',
    'deckyAuthToken',
    '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
  ]) {
    const foreignValue = { owner: 'third-party' };
    const borrowedReact = { borrowed: true };
    const scope: Record<string, unknown> = {
      __zerodeckOwner: owner('old'),
      SP_REACT: borrowedReact,
      SP_REACTDOM: borrowedReact,
      [artifact]: foreignValue,
    };
    assert.equal(claimOwner(scope, owner('new')), 'foreign', artifact);
    assert.deepEqual(scope.__zerodeckOwner, owner('old'), artifact);
    assert.equal(scope[artifact], foreignValue, artifact);
    assert.equal(scope.SP_REACT, borrowedReact, artifact);
    assert.equal(scope.SP_REACTDOM, borrowedReact, artifact);
  }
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

test('ownership handoff transfers the exact transaction to the matching mount only', () => {
  const scope: Record<string, unknown> = {};
  const mark: OwnerMark = { instance: 'i', context: 'c', attempt: 'a', mount: 'm1' };
  assert.equal(claimOwner(scope, mark), 'owned');
  const ownership = createOwnership(scope, mark);
  assert.equal(ownership.publish('SP_JSX', { synthesized: true }), true);
  assert.equal(offerOwnershipHandoff(scope, ownership), true);

  assert.equal(
    takeOwnershipHandoff(scope, { ...mark, mount: 'other-mount' }),
    undefined,
    'another mount cannot take the handoff',
  );
  const taken = takeOwnershipHandoff(scope, mark);
  assert.equal(taken, ownership);
  assert.equal(Object.hasOwn(scope, '__zerodeckBootstrapHandoff'), false);
  ownership.restore();
  assert.equal('SP_JSX' in scope, false);
});

test('a pending bootstrap handoff can be cleared or rolled back before a new mount', () => {
  const scope: Record<string, unknown> = {};
  const first: OwnerMark = { instance: 'i', context: 'c', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, first), 'owned');
  const ownership = createOwnership(scope, first);
  assert.equal(ownership.publish('SP_REACT', { synthesized: true }), true);
  assert.equal(offerOwnershipHandoff(scope, ownership), true);
  clearOwnershipHandoff(scope, first);
  assert.equal('__zerodeckBootstrapHandoff' in scope, false);
  assert.equal('SP_REACT' in scope, true);

  assert.equal(offerOwnershipHandoff(scope, ownership), true);
  rollbackPendingOwnershipHandoff(scope);
  assert.equal('__zerodeckBootstrapHandoff' in scope, false);
  assert.equal('SP_REACT' in scope, false);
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

test('loader artifacts published by an earlier mount stay recoverable with a stale marker', () => {
  const scope: Record<string, unknown> = {};
  const oldMark: OwnerMark = { instance: 'old', context: 'ctx', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, oldMark), 'owned');
  const oldOwnership = createOwnership(scope, oldMark);
  const keys = [
    'DeckyBackend',
    'DeckyPluginLoader',
    'deckyAuthToken',
    '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
  ] as const;
  const oldValues = new Map<string, unknown>();
  for (const key of keys) {
    const value = { key, owner: 'old' };
    oldValues.set(key, value);
    assert.equal(oldOwnership.publish(key, value), true, key);
    assert.equal(PropertyTransaction.ownsCurrentPublication(scope, key), true, key);
  }

  const newMark: OwnerMark = { instance: 'new', context: 'ctx', attempt: 'a2', mount: 'm2' };
  assert.equal(claimOwner(scope, newMark), 'stale');
  assert.deepEqual(scope.__zerodeckOwner, newMark);
  for (const key of keys) assert.equal(scope[key], oldValues.get(key), key);

  const newOwnership = createOwnership(scope, newMark);
  const replacements = new Map<string, unknown>();
  for (const key of keys) {
    const value = { key, owner: 'new' };
    replacements.set(key, value);
    assert.equal(newOwnership.publish(key, value), true, key);
    assert.equal(PropertyTransaction.ownsCurrentPublication(scope, key), true, key);
  }
  // The stale mount's teardown cannot remove the recovered publications.
  oldOwnership.restore();
  for (const key of keys) assert.equal(scope[key], replacements.get(key), key);
});

test('an external artifact or replacement blocks even after ZeroDeck published another artifact', () => {
  const scope: Record<string, unknown> = {};
  const oldMark: OwnerMark = { instance: 'old', context: 'ctx', attempt: 'a1', mount: 'm1' };
  assert.equal(claimOwner(scope, oldMark), 'owned');
  const ownership = createOwnership(scope, oldMark);
  const ownBackend = { backend: 'ours' };
  assert.equal(ownership.publish('DeckyBackend', ownBackend), true);

  const externalLoader = { loader: 'external' };
  scope.DeckyPluginLoader = externalLoader;
  const newMark: OwnerMark = { instance: 'new', context: 'ctx', attempt: 'a2', mount: 'm2' };
  assert.equal(claimOwner(scope, newMark), 'foreign');
  assert.deepEqual(scope.__zerodeckOwner, oldMark);
  assert.equal(scope.DeckyBackend, ownBackend);
  assert.equal(scope.DeckyPluginLoader, externalLoader);

  const externalBackend = { backend: 'external' };
  scope.DeckyBackend = externalBackend;
  assert.equal(PropertyTransaction.ownsCurrentPublication(scope, 'DeckyBackend'), false);
  delete scope.DeckyPluginLoader;
  assert.equal(claimOwner(scope, newMark), 'foreign');
  assert.equal(scope.DeckyBackend, externalBackend);
  assert.deepEqual(scope.__zerodeckOwner, oldMark);
});

test('uninspectable or getter-backed loader artifacts fail closed', () => {
  const oldMark: OwnerMark = { instance: 'old', context: 'ctx', attempt: 'a1', mount: 'm1' };
  const newMark: OwnerMark = { instance: 'new', context: 'ctx', attempt: 'a2', mount: 'm2' };
  const setUps: Array<(scope: Record<string, unknown>) => void> = [
    (scope) => {
      Object.defineProperty(scope, 'DeckyPluginLoader', {
        get: () => ({ loader: true }),
        configurable: true,
      });
    },
    (scope) => {
      Object.defineProperty(scope, 'DeckyBackend', {
        get() {
          throw new Error('hostile getter');
        },
        configurable: true,
      });
    },
    (scope) => {
      Object.defineProperty(scope, 'deckyAuthToken', {
        get: () => 'token',
        set: () => {},
        configurable: true,
      });
    },
  ];
  for (const setUp of setUps) {
    const scope: Record<string, unknown> = { __zerodeckOwner: oldMark };
    setUp(scope);
    assert.equal(claimOwner(scope, newMark), 'foreign');
    assert.deepEqual(scope.__zerodeckOwner, oldMark);
  }

  const proxied = new Proxy<Record<string, unknown>>(
    { __zerodeckOwner: oldMark },
    {
      getOwnPropertyDescriptor(target, key) {
        if (key === 'DeckyBackend') throw new Error('hostile proxy');
        return Reflect.getOwnPropertyDescriptor(target, key);
      },
    },
  );
  assert.equal(claimOwner(proxied, newMark), 'foreign');
  assert.deepEqual(proxied.__zerodeckOwner, oldMark);

  const hostileMarker: Record<string, unknown> = {
    DeckyPluginLoader: {},
  };
  Object.defineProperty(hostileMarker, '__zerodeckOwner', {
    get: () => oldMark,
    configurable: true,
  });
  assert.equal(claimOwner(hostileMarker, newMark), 'foreign');
});

test('normal teardown clears publication identities and leaves the next mount free', () => {
  const scope: Record<string, unknown> = {};
  const first: OwnerMark = { instance: 'i', context: 'c', attempt: 'a1', mount: 'm1' };
  const second: OwnerMark = { instance: 'i', context: 'c', attempt: 'a2', mount: 'm2' };
  assert.equal(claimOwner(scope, first), 'owned');
  const ownership = createOwnership(scope, first);
  for (const [key, value] of [
    ['DeckyBackend', { backend: true }],
    ['DeckyPluginLoader', { loader: true }],
    ['deckyAuthToken', 'token'],
  ] as const) {
    assert.equal(ownership.publish(key, value), true, key);
  }
  ownership.restore();
  releaseOwner(scope, first);
  for (const key of ['DeckyBackend', 'DeckyPluginLoader', 'deckyAuthToken']) {
    assert.equal(key in scope, false, key);
    assert.equal(PropertyTransaction.ownsCurrentPublication(scope, key), false, key);
  }
  assert.equal(claimOwner(scope, second), 'owned');
  assert.deepEqual(scope.__zerodeckOwner, second);
});
