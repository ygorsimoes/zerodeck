import assert from 'node:assert/strict';
import test from 'node:test';

import type { QamContext } from '../src/qam/context.ts';
import type { QamHost as QamHostInstance, QamHostOptions } from '../src/qam/host.ts';
import { createNativeQamAdapter } from '../src/qam/native/adapter.ts';
import type { QamStatus } from '../src/qam/status.ts';
import { type ComponentCandidate, installPatch, type PatchHandle } from '../src/steam/patch.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { QamHost } = await import('../src/qam/host.ts');

interface FakeElement {
  id: string;
  style: Record<string, string>;
  isConnected: boolean;
  removed: boolean;
  remove(): void;
}

function fakeElement(): FakeElement {
  const element: FakeElement = {
    id: '',
    style: {},
    isConnected: false,
    removed: false,
    remove() {
      element.removed = true;
      element.isConnected = false;
    },
  };
  return element;
}

interface HarnessContext {
  context: QamContext;
  containers: FakeElement[];
  listenerCounts: Map<string, number>;
}

function createContext(): HarnessContext {
  const containers: FakeElement[] = [];
  const listenerCounts = new Map<string, number>();
  const document = {
    title: 'Steam Big Picture Mode',
    visibilityState: 'visible',
    defaultView: undefined as unknown as Window,
    createElement: () => fakeElement(),
    body: {
      appendChild: (node: FakeElement) => {
        containers.push(node);
        node.isConnected = true;
      },
    },
  };
  const window = {
    innerWidth: 1280,
    innerHeight: 800,
    name: 'Steam Big Picture Mode',
    document,
    addEventListener: (type: string, listener: () => void) => {
      listenerCounts.set(type, (listenerCounts.get(type) ?? 0) + 1);
      void listener;
    },
    removeEventListener: (type: string) => {
      listenerCounts.set(type, Math.max(0, (listenerCounts.get(type) ?? 0) - 1));
    },
    dispatchEvent: () => true,
  };
  document.defaultView = window as unknown as Window;
  return {
    context: { window: window as unknown as Window, document: document as unknown as Document },
    containers,
    listenerCounts,
  };
}

interface FakeRenderer {
  target: Record<string, unknown>;
  key: string;
  candidate: ComponentCandidate;
  renderer: { candidate: ComponentCandidate; render: () => unknown };
  original: (value: unknown) => unknown;
  output: { props: { tabs: unknown[] } };
  render(value?: unknown): { props: { tabs: unknown[] } };
  ids(value?: unknown): string[];
}

function createRenderer(steamTabs: Array<{ id: string }> = [{ id: 'steam' }]): FakeRenderer {
  const key = 'QuickAccessMenuBrowserView';
  const original = (value: unknown) => value;
  const target: Record<string, unknown> = { [key]: original };
  const descriptor = Object.getOwnPropertyDescriptor(target, key);
  assert.ok(descriptor);
  const candidate: ComponentCandidate = {
    owner: target,
    key,
    descriptor,
    evidence: ['export:QuickAccessMenuBrowserView'],
    confidence: 'high',
  };
  const output = { props: { tabs: [...steamTabs] } };
  const render = (value: unknown = output) =>
    (target[key] as (arg: unknown) => { props: { tabs: unknown[] } })(value);
  const ids = (value?: unknown) =>
    render(value)
      .props.tabs.map((tab) =>
        tab !== null && typeof tab === 'object' && typeof (tab as { id?: unknown }).id === 'string'
          ? (tab as { id: string }).id
          : undefined,
      )
      .filter((id): id is string => id !== undefined);
  return {
    target,
    key,
    candidate,
    renderer: { candidate, render: () => null },
    original,
    output,
    render,
    ids,
  };
}

interface HostHarness {
  host: QamHostInstance;
  context: HarnessContext;
  renderer: FakeRenderer;
  statuses: QamStatus[];
}

function createHost(renderer: FakeRenderer, options: { nativeMode?: boolean } = {}): HostHarness {
  const context = createContext();
  const statuses: QamStatus[] = [];
  const host = new QamHost({
    router: {
      isConnected: () => false,
      subscribeConnection: () => () => {},
    } as never,
    loader: {} as never,
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
    resolveContext: () => context.context,
    reactDom: {
      createRoot: () => ({ render: () => {}, unmount: () => {} }),
    },
    nativeRenderer: renderer.renderer,
    nativeMode: options.nativeMode,
    onStatusChange: (status) => statuses.push(status),
  });
  return { host, context, renderer, statuses };
}

test('finding 03: host unmount restores the original native renderer reference', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'native');
  assert.notEqual(renderer.target[renderer.key], renderer.original);

  h.host.unmount();
  assert.equal(
    renderer.target[renderer.key],
    renderer.original,
    'unmount must restore the original renderer instead of the first of two stacked wrappers',
  );
});

test('finding 03: after host unmount the Steam renderer returns only its original tabs', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  h.host.unmount();

  assert.deepEqual(
    renderer.ids(),
    ['steam'],
    'a disposed native renderer must not inject the ZeroDeck tab after unmount',
  );
});

test('finding 03: host native mount installs one wrapper and unmount removes it', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  assert.deepEqual(renderer.ids(), ['steam', 'zerodeck-qam']);
  assert.equal(
    h.statuses.filter((status) => status.phase === 'prepared').length,
    1,
    'host must not call mount twice on the same native adapter',
  );

  h.host.unmount();
  assert.equal(renderer.target[renderer.key], renderer.original);
});

test('finding 03: adapter mount is idempotent', () => {
  const renderer = createRenderer();
  const transitions: string[] = [];
  const adapter = createNativeQamAdapter({
    renderer: renderer.renderer,
    panel: () => null,
    onTransition: (status) => transitions.push(status.phase),
  });

  assert.equal(adapter.mount(), true);
  assert.equal(adapter.mount(), true);
  assert.deepEqual(transitions, ['prepared'], 'a second mount must not install a second patch');
  adapter.unmount();
  assert.equal(
    renderer.target[renderer.key],
    renderer.original,
    'one unmount must restore the original renderer',
  );
});

test('finding 03: a retained wrapper is inert even after a single adapter unmount', () => {
  const renderer = createRenderer();
  const transitions: string[] = [];
  const adapter = createNativeQamAdapter({
    renderer: renderer.renderer,
    panel: () => null,
    onTransition: (status) => transitions.push(status.phase),
  });
  assert.equal(adapter.mount(), true);
  const wrapped = renderer.target[renderer.key] as (value: unknown) => unknown;
  adapter.unmount();
  assert.equal(renderer.target[renderer.key], renderer.original);
  transitions.length = 0;

  const output = wrapped(renderer.output) as { props: { tabs: Array<{ id?: string }> } };
  assert.deepEqual(
    output.props.tabs.map((tab) => tab.id),
    ['steam'],
    'calling a retained wrapper after unmount must delegate to the original without the ZeroDeck tab',
  );
  assert.equal(
    adapter.registered,
    false,
    'a retained wrapper must not re-register the disposed tab',
  );
  assert.deepEqual(transitions, [], 'a retained wrapper must not emit lifecycle transitions');
});

test('finding 03: a retained wrapper does not report failures after unmount', () => {
  const renderer = createRenderer();
  const failures: string[] = [];
  const adapter = createNativeQamAdapter({
    renderer: renderer.renderer,
    panel: () => null,
    onFailure: (reason) => failures.push(reason),
  });
  assert.equal(adapter.mount(), true);
  const wrapped = renderer.target[renderer.key] as (value: unknown) => unknown;
  adapter.unmount();

  const broken = { props: { tabs: 'broken' } };
  const output = wrapped(broken);
  assert.equal(output, broken, 'an inactive wrapper must return the original render result');
  assert.deepEqual(failures, [], 'an inactive wrapper must not invoke the failure fallback');
});

test('finding 03: no callbacks from a retired adapter generation are emitted', () => {
  const renderer = createRenderer();
  const transitions: string[] = [];
  const adapter = createNativeQamAdapter({
    renderer: renderer.renderer,
    panel: () => null,
    onTransition: (status) => transitions.push(status.phase),
  });
  assert.equal(adapter.mount(), true);
  const wrapped = renderer.target[renderer.key] as (value: unknown) => unknown;
  adapter.unmount();
  transitions.length = 0;

  wrapped({ props: { tabs: [{ id: 'steam' }] } });
  assert.deepEqual(transitions, [], 'the retired adapter must not transition after unmount');
  assert.equal(adapter.registered, false);
});

test('finding 03: 100 mount/render/unmount cycles restore the original renderer and leave no tab', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  for (let cycle = 0; cycle < 100; cycle += 1) {
    assert.equal(h.host.mount(), true);
    assert.equal(h.host.surface, 'native');
    assert.deepEqual(renderer.ids(), ['steam', 'zerodeck-qam']);
    h.host.unmount();
    assert.equal(
      renderer.target[renderer.key],
      renderer.original,
      `cycle ${cycle}: renderer must be restored after unmount`,
    );
    assert.deepEqual(
      renderer.ids(),
      ['steam'],
      `cycle ${cycle}: renderer must not inject a tab after unmount`,
    );
    assert.equal(
      h.context.listenerCounts.get('keydown') ?? 0,
      0,
      `cycle ${cycle}: listener must be released on unmount`,
    );
  }
});

test('finding 03: remounting the host creates a new native tab identity', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  const firstTab = renderer
    .render()
    .props.tabs.find((tab) => (tab as { id?: string }).id === 'zerodeck-qam');
  assert.ok(firstTab);
  h.host.unmount();

  assert.equal(h.host.mount(), true);
  const secondTab = renderer
    .render()
    .props.tabs.find((tab) => (tab as { id?: string }).id === 'zerodeck-qam');
  assert.ok(secondTab);
  assert.notEqual(
    secondTab,
    firstTab,
    'remount must append a new tab, not reuse the leaked previous wrapper tab object',
  );
  h.host.unmount();
});

test('finding 03: remounting is not stuck prepared behind a stale deduplicated tab', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  renderer.render();
  h.host.unmount();

  assert.equal(h.host.mount(), true);
  renderer.render();
  assert.equal(h.host.status().registered, true);
  assert.equal(h.host.status().phase, 'ready');
  h.host.unmount();
});

test('finding 03: a late structural failure falls back to the overlay once', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'native');

  renderer.render({ props: { tabs: 'broken' } });
  assert.equal(h.host.surface, 'overlay');
  assert.equal(h.context.containers.length, 1);

  renderer.render({ props: { tabs: 'broken' } });
  assert.equal(h.host.surface, 'overlay');
  assert.equal(
    h.context.containers.length,
    1,
    'the late failure must mount the fallback only once',
  );
  h.host.unmount();
});

test('finding 03: after a late fallback the native renderer no longer injects a tab', () => {
  const renderer = createRenderer();
  const h = createHost(renderer);
  assert.equal(h.host.mount(), true);
  renderer.render({ props: { tabs: 'broken' } });
  assert.equal(h.host.surface, 'overlay');

  assert.deepEqual(
    renderer.ids(),
    ['steam'],
    'switching to the overlay must dispose the native patch instead of leaving a leaked wrapper',
  );
  h.host.unmount();
});

test('finding 03: a third-party wrapper survives unmount and the old ZeroDeck wrapper is inert', () => {
  const renderer = createRenderer();
  const adapter = createNativeQamAdapter({
    renderer: renderer.renderer,
    panel: () => null,
  });
  assert.equal(adapter.mount(), true);
  const zeroDeckWrapper = renderer.target[renderer.key] as (value: unknown) => unknown;
  const thirdParty = (value: unknown) => zeroDeckWrapper(value);
  renderer.target[renderer.key] = thirdParty;

  adapter.unmount();
  assert.equal(
    renderer.target[renderer.key],
    thirdParty,
    'unmount must preserve a third-party replacement',
  );
  const output = thirdParty(renderer.output) as { props: { tabs: Array<{ id?: string }> } };
  assert.deepEqual(
    output.props.tabs.map((tab) => tab.id),
    ['steam'],
    'the retained ZeroDeck generation must delegate to the original without injecting',
  );
});

test('finding 03: installPatch returns a wrapper that is inert after restore', () => {
  const key = 'panel';
  const original = (value: unknown) => value;
  const target: Record<string, unknown> = { [key]: original };
  const descriptor = Object.getOwnPropertyDescriptor(target, key);
  assert.ok(descriptor);
  const handle: PatchHandle = installPatch(
    {
      owner: target,
      key,
      descriptor,
      evidence: [],
      confidence: 'high',
    },
    (inner) => (value: unknown) => ({ wrapped: (inner as (v: unknown) => unknown)(value) }),
  );
  const retained = handle.wrapper as (value: unknown) => unknown;
  handle.restore();

  assert.deepEqual(
    retained('input'),
    'input',
    'a restored patch wrapper must call the original directly without running the wrapper body',
  );
});

// Keep the import shape in one place for documentation: QamHost options carry production defaults.
export type Finding03Options = QamHostOptions;
