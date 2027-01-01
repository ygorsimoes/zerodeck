import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  InventorySync,
  parseInventoryValue,
  resyncFromMeta,
  revisionFromMeta,
} from '../src/inventory-sync.ts';

function summary(name: string, overrides: Record<string, unknown> = {}) {
  return {
    name,
    version: '1.0.0',
    load_type: 1,
    disabled: false,
    loadable: false,
    passive: false,
    state: 'Stopped',
    ...overrides,
  };
}

function recorder() {
  const applied: string[][] = [];
  const errors: unknown[] = [];
  const sync = new InventorySync({
    apply: (plugins) => applied.push(plugins.map((plugin) => plugin.name)),
    onError: (error) => errors.push(error),
  });
  return { sync, applied, errors };
}

test('reconnect reset accepts a restarted daemon revision lower than the previous one', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('Old')], { revision: 15 });
  assert.deepEqual(applied, [['Old']]);

  sync.reset();
  await sync.apply(async () => [summary('New')], { revision: 1 });
  assert.deepEqual(applied, [['Old'], ['New']]);
});

test('reconnect reset discards snapshots queued or in flight for the old connection', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('Old')], { revision: 15 });

  let resolveRead: ((plugins: unknown) => void) | undefined;
  const pendingRead = new Promise<unknown>((resolve) => {
    resolveRead = resolve;
  });
  const stale = sync.apply(() => pendingRead, { revision: 16 });
  const staleQueued = sync.apply(async () => [summary('Queued')], { revision: 17 });

  sync.reset();
  resolveRead?.([summary('Stale')]);
  await Promise.all([stale, staleQueued]);
  assert.deepEqual(applied, [['Old']], 'old-epoch snapshots must not apply after reconnect');

  await sync.apply(async () => [summary('Restarted')], { revision: 1 });
  assert.deepEqual(applied, [['Old'], ['Restarted']]);
});

test('repeated revision 0 snapshots remain applicable in static mode', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('A')], { revision: 0, force: true });
  await sync.apply(async () => [summary('A'), summary('B')], { revision: 0, force: true });
  await sync.apply(async () => [summary('B')], { revision: 0 });
  assert.deepEqual(applied, [['A'], ['A', 'B'], ['B']]);
});

test('explicit resync accepts equal revision but rejects older and non-forced equal snapshots', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('A')], { revision: 5 });
  await sync.apply(async () => [summary('A'), summary('B')], { revision: 5, force: true });
  await sync.apply(async () => [summary('C')], { revision: 5 });
  await sync.apply(async () => [summary('D')], { revision: 4, force: true });
  assert.deepEqual(applied, [['A'], ['A', 'B']]);
});

test('revisioned loader/get_plugins replies cannot overwrite a newer event', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('Event')], { revision: 7 });
  await sync.apply(async () => ({ revision: 6, plugins: [summary('StaleRefresh')] }));
  await sync.apply(async () => ({ revision: 8, plugins: [summary('FreshRefresh')] }));
  assert.deepEqual(applied, [['Event'], ['FreshRefresh']]);
});

test('legacy array inventory replies and metadata parsing remain compatible', async () => {
  const { sync, applied } = recorder();
  await sync.apply(async () => [summary('Legacy')]);
  assert.deepEqual(applied, [['Legacy']]);
  assert.equal(revisionFromMeta({ revision: 12 }), 12);
  assert.equal(revisionFromMeta({ revision: -1 }), undefined);
  assert.equal(revisionFromMeta({ revision: 1.5 }), undefined);
  assert.equal(revisionFromMeta({ revision: '3' }), undefined);
  assert.equal(revisionFromMeta(null), undefined);
  assert.equal(resyncFromMeta({ revision: 2, resync: true, skipped: 4 }), true);
  assert.equal(resyncFromMeta({ revision: 2 }), false);
  assert.equal(resyncFromMeta(undefined), false);
  assert.throws(() => parseInventoryValue({ plugins: [summary('NoRevision')] }), /revision/);
});
