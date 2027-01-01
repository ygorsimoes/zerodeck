import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { ActionTracker, selectPluginBusy, selectPluginError } from '../src/qam/actions.ts';

function deferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test('two plugins keep independent busy and error state', async () => {
  const tracker = new ActionTracker();
  const first = deferred();
  const failed = deferred();

  const firstRun = tracker.run({
    key: 'toggle:Alpha',
    pluginName: 'Alpha',
    kind: 'toggle',
    task: () => first.promise,
  });
  const secondRun = tracker.run({
    key: 'reload:Beta',
    pluginName: 'Beta',
    kind: 'reload',
    task: () => failed.promise,
  });

  const busyState = tracker.store.get();
  assert.equal(selectPluginBusy(busyState, 'Alpha'), true);
  assert.equal(selectPluginBusy(busyState, 'Beta'), true);
  assert.equal(tracker.isBusy('Alpha'), true);
  assert.equal(tracker.errorFor('Alpha'), null);

  failed.reject(new Error('reload boom'));
  await secondRun;
  assert.equal(tracker.isBusy('Beta'), false);
  assert.equal(tracker.isBusy('Alpha'), true, 'one plugin failure must not clear another busy');
  assert.equal(tracker.errorFor('Beta'), 'Error: reload boom');
  assert.equal(selectPluginError(tracker.store.get(), 'Beta'), 'Error: reload boom');
  assert.equal(tracker.errorFor('Alpha'), null);

  first.resolve();
  await firstRun;
  assert.equal(tracker.isBusy('Alpha'), false);
  assert.equal(tracker.errorFor('Alpha'), null);
  assert.equal(tracker.errorFor('Beta'), 'Error: reload boom');

  tracker.clearError('Beta');
  assert.equal(tracker.errorFor('Beta'), null);
});

test('clearError clears one plugin or every plugin error', async () => {
  const tracker = new ActionTracker();
  for (const name of ['Alpha', 'Beta']) {
    await tracker.run({
      key: `reload:${name}`,
      pluginName: name,
      kind: 'reload',
      task: () => Promise.reject(new Error(`${name} failed`)),
    });
  }
  assert.equal(tracker.errorFor('Alpha'), 'Error: Alpha failed');
  assert.equal(tracker.errorFor('Beta'), 'Error: Beta failed');
  tracker.clearError('Alpha');
  assert.equal(tracker.errorFor('Alpha'), null);
  assert.equal(tracker.errorFor('Beta'), 'Error: Beta failed');
  tracker.clearError();
  assert.equal(tracker.errorFor('Beta'), null);
});

test('duplicate keys single-flight and return the existing promise', async () => {
  const tracker = new ActionTracker();
  const task = deferred();
  let calls = 0;
  const request = {
    key: 'install:local',
    pluginName: '__install__',
    kind: 'install' as const,
    task: () => {
      calls += 1;
      return task.promise;
    },
  };

  const first = tracker.run(request);
  const duplicate = tracker.run(request);
  assert.equal(first, duplicate, 'duplicate key returns the existing promise');
  assert.equal(calls, 1);
  assert.equal(tracker.isBusy('__install__'), true);

  task.resolve();
  await Promise.all([first, duplicate]);
  assert.equal(tracker.isBusy('__install__'), false);
  assert.equal(calls, 1);

  const again = tracker.run(request);
  assert.equal(calls, 2, 'a new run after completion starts a fresh request');
  task.resolve();
  await again;
});

test('concurrent requests for one plugin stay busy until every request settles', async () => {
  const tracker = new ActionTracker();
  const first = deferred();
  const second = deferred();
  const firstRun = tracker.run({
    key: 'toggle:Demo',
    pluginName: 'Demo',
    kind: 'toggle',
    task: () => first.promise,
  });
  const secondRun = tracker.run({
    key: 'move:Demo',
    pluginName: 'Demo',
    kind: 'move',
    task: () => second.promise,
  });
  assert.equal(tracker.isBusy('Demo'), true);
  first.resolve();
  await firstRun;
  assert.equal(tracker.isBusy('Demo'), true);
  second.resolve();
  await secondRun;
  assert.equal(tracker.isBusy('Demo'), false);
});

test('late completions are ignored after unmount and after reset', async () => {
  let mounted = true;
  const tracker = new ActionTracker({ isMounted: () => mounted });
  const success = deferred();
  const failure = deferred();
  const successRun = tracker.run({
    key: 'toggle:Alpha',
    pluginName: 'Alpha',
    kind: 'toggle',
    task: () => success.promise,
  });
  const failureRun = tracker.run({
    key: 'reload:Beta',
    pluginName: 'Beta',
    kind: 'reload',
    task: () => failure.promise,
  });
  mounted = false;
  success.resolve();
  failure.reject(new Error('late failure'));
  await Promise.all([successRun, failureRun]);
  assert.equal(tracker.errorFor('Beta'), null, 'late error after unmount is ignored');
  assert.equal(tracker.errorFor('Alpha'), null);
  assert.equal(tracker.isBusy('Alpha'), true, 'unmounted completion does not mutate state');

  mounted = true;
  tracker.reset();
  assert.equal(tracker.isBusy('Alpha'), false);
  assert.equal(tracker.isBusy('Beta'), false);

  const stale = deferred();
  const staleRun = tracker.run({
    key: 'toggle:Gamma',
    pluginName: 'Gamma',
    kind: 'toggle',
    task: () => stale.promise,
  });
  tracker.reset();
  stale.reject(new Error('stale failure'));
  await staleRun;
  assert.equal(tracker.errorFor('Gamma'), null, 'request from an old epoch cannot write state');
  assert.equal(tracker.isBusy('Gamma'), false);
  assert.deepEqual(tracker.store.get(), { requests: {}, errors: {} });
});
