import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { createNativeQamAdapter } from '../src/qam/native/adapter.ts';
import type { ComponentCandidate } from '../src/steam/patch.ts';

function fakeRenderer(initialTabs: unknown[]) {
  const target: Record<string, unknown> = {
    quickAccessMenuBrowserView: (output: unknown) => output,
  };
  const descriptor = Object.getOwnPropertyDescriptor(target, 'quickAccessMenuBrowserView');
  assert.ok(descriptor);
  const candidate: ComponentCandidate = {
    owner: target,
    key: 'quickAccessMenuBrowserView',
    descriptor,
    evidence: ['export:quickAccessMenuBrowserView'],
    confidence: 'high',
  };
  let output: unknown = { props: { tabs: initialTabs } };
  return {
    candidate,
    render(): unknown {
      return (target.quickAccessMenuBrowserView as (value: unknown) => unknown)(output);
    },
    renderWith(value: unknown): unknown {
      return (target.quickAccessMenuBrowserView as (value: unknown) => unknown)(value);
    },
    setOutput(value: unknown): void {
      output = value;
    },
  };
}

test('mount installs the patch and stays prepared until a render observes the tab', () => {
  const transitions: string[] = [];
  const failures: string[] = [];
  const fake = fakeRenderer([{ id: 'perf' }]);
  const adapter = createNativeQamAdapter({
    renderer: fake,
    panel: () => null,
    onFailure: (reason) => failures.push(reason),
    onTransition: (status) => transitions.push(status.phase),
  });
  assert.equal(adapter.mount(), true);
  assert.deepEqual(transitions, ['prepared']);
  assert.deepEqual(failures, []);

  const output = fake.render() as { props: { tabs: Array<{ id: string }> } };
  assert.deepEqual(
    output.props.tabs.map((tab) => tab.id),
    ['perf', 'zerodeck-qam'],
  );
  assert.deepEqual(transitions, ['prepared', 'ready']);
});

test('a late structural failure disposes the patch and falls back', () => {
  const failures: string[] = [];
  const fake = fakeRenderer([{ id: 'perf' }]);
  const adapter = createNativeQamAdapter({
    renderer: fake,
    panel: () => null,
    onFailure: (reason) => failures.push(reason),
  });
  assert.equal(adapter.mount(), true);
  fake.renderWith({ props: { tabs: 'not-an-array' } });
  assert.deepEqual(failures, ['shape_unknown']);
});

test('a missing renderer reports renderer_missing and does not mount', () => {
  const failures: string[] = [];
  const adapter = createNativeQamAdapter({
    renderer: undefined,
    panel: () => null,
    onFailure: (reason) => failures.push(reason),
  });
  assert.equal(adapter.mount(), false);
  assert.deepEqual(failures, ['renderer_missing']);
});

test('the patched renderer preserves the caller receiver', () => {
  const receiver = { marker: 'steam-renderer' };
  let observed: unknown;
  const target: Record<string, unknown> = {
    renderer: function (this: unknown, value: unknown): unknown {
      observed = this;
      return value;
    },
  };
  const descriptor = Object.getOwnPropertyDescriptor(target, 'renderer');
  assert.ok(descriptor);
  const candidate: ComponentCandidate = {
    owner: target,
    key: 'renderer',
    descriptor,
    evidence: [],
    confidence: 'high',
  };
  const adapter = createNativeQamAdapter({
    renderer: { candidate, render: () => null },
    panel: () => null,
  });
  assert.equal(adapter.mount(), true);
  const patched = target.renderer as (this: unknown, value: unknown) => unknown;
  const output = patched.call(receiver, { props: { tabs: [] } }) as {
    props: { tabs: Array<{ id: string }> };
  };
  assert.deepEqual(
    output.props.tabs.map((tab) => tab.id),
    ['zerodeck-qam'],
  );
  assert.equal(observed, receiver);
});

test('a non-function renderer property fails before installing a patch', () => {
  const failures: string[] = [];
  let writes = 0;
  let value: unknown = 'not-a-function';
  const target: Record<string, unknown> = {};
  Object.defineProperty(target, 'renderer', {
    configurable: true,
    enumerable: true,
    get: () => value,
    set: (next: unknown) => {
      writes += 1;
      value = next;
    },
  });
  const descriptor = Object.getOwnPropertyDescriptor(target, 'renderer');
  assert.ok(descriptor);
  const candidate: ComponentCandidate = {
    owner: target,
    key: 'renderer',
    descriptor,
    evidence: [],
    confidence: 'high',
  };
  const adapter = createNativeQamAdapter({
    renderer: { candidate, render: () => null },
    panel: () => null,
    onFailure: (reason) => failures.push(reason),
  });
  assert.equal(adapter.mount(), false);
  assert.deepEqual(failures, ['renderer_invalid']);
  assert.equal(writes, 0, 'validation must fail before installPatch writes the property');
});
