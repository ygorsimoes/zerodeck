import assert from 'node:assert/strict';
import test from 'node:test';

import type { QamContext } from '../src/qam/context.ts';
import type { QamHost as QamHostInstance } from '../src/qam/host.ts';
import type { QamStatus } from '../src/qam/status.ts';
import type { ComponentCandidate } from '../src/steam/patch.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { QamHost } = await import('../src/qam/host.ts');

interface FakeElement {
  id: string;
  style: { display: string };
  isConnected: boolean;
  removed: boolean;
  remove(): void;
}

function element(): FakeElement {
  const node: FakeElement = {
    id: '',
    style: { display: '' },
    isConnected: false,
    removed: false,
    remove: () => {
      node.removed = true;
      node.isConnected = false;
    },
  };
  return node;
}

interface Harness {
  host: QamHostInstance;
  router: unknown;
  appended: FakeElement[];
  listeners: Map<string, () => void>;
  renders: unknown[];
  container: () => FakeElement | undefined;
  restored: boolean;
}

function harness(options: {
  createRootThrows?: boolean;
  renderThrows?: boolean;
  context?: QamContext | null;
  nativeRenderer?: { candidate: ComponentCandidate; render: () => unknown };
  onReady?: () => void;
  onStatusChange?: (status: QamStatus) => void;
}): Harness {
  const appended: FakeElement[] = [];
  const listeners = new Map<string, () => void>();
  const renders: unknown[] = [];
  const container = element();
  const documentFake = {
    title: 'Steam Big Picture Mode',
    visibilityState: 'visible' as const,
    defaultView: undefined as unknown as Window,
    createElement: () => container,
    body: {
      appendChild: (node: FakeElement) => {
        appended.push(node);
        node.isConnected = true;
      },
    },
  };
  const windowFake = {
    innerWidth: 1280,
    innerHeight: 800,
    name: 'Steam Big Picture Mode',
    document: documentFake,
    addEventListener: (name: string, listener: () => void) => listeners.set(name, listener),
    removeEventListener: (name: string) => listeners.delete(name),
    dispatchEvent: () => true,
  };
  documentFake.defaultView = windowFake as unknown as Window;
  const context =
    options.context === undefined
      ? ({ window: windowFake, document: documentFake } as unknown as QamContext)
      : options.context;
  const reactDom = {
    createRoot: () => {
      if (options.createRootThrows) throw new Error('no root');
      return {
        render: (node: unknown) => {
          renders.push(node);
          if (options.renderThrows) throw new Error('render failed');
        },
        unmount: () => {},
      };
    },
  };

  const router = {
    isConnected: () => false,
    subscribeConnection: () => () => {},
  };
  const host = new QamHost({
    router: router as never,
    loader: {} as never,
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
    resolveContext: () => context,
    reactDom,
    nativeRenderer: options.nativeRenderer,
    onReady: options.onReady,
    onStatusChange: options.onStatusChange,
  });
  return {
    host,
    router,
    appended,
    listeners,
    renders,
    container: () => (appended.length > 0 ? appended[0] : undefined),
    restored: true,
  };
}

test('a root that cannot be created leaves no host or listener behind', () => {
  const h = harness({ createRootThrows: true });
  assert.equal(h.host.mount(), false);
  assert.equal(h.appended.length, 0);
  assert.equal(h.listeners.size, 0);
  assert.equal(h.host.surface, null);
});

test('a failed render unmounts the root and removes the host', () => {
  const h = harness({ renderThrows: true });
  assert.equal(h.host.mount(), false);
  assert.equal(h.appended.length, 0);
  assert.equal(h.listeners.size, 0);
  assert.equal(h.host.surface, null);
});

test('without a visible context the host never reports ready or appends a container', () => {
  const h = harness({ context: null });
  let ready = false;
  h.host.unmount();
  const router = {
    isConnected: () => false,
    subscribeConnection: () => () => {},
  };
  const host = new QamHost({
    router: router as never,
    loader: {} as never,
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
    resolveContext: () => null,
    reactDom: { createRoot: () => ({ render: () => {}, unmount: () => {} }) },
    onReady: () => {
      ready = true;
    },
  });
  assert.equal(host.mount(), false);
  assert.equal(host.surface, null);
  assert.equal(ready, false);
  assert.equal(h.host.mount(), false);
  assert.equal(h.appended.length, 0);
  assert.equal(h.listeners.size, 0);
});

test('mount appends the host to the resolved document and adds one key listener', () => {
  const h = harness({});
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'overlay');
  assert.equal(h.appended.length, 1);
  assert.equal(h.appended[0]?.id, 'zerodeck-qam-host');
  assert.equal(h.listeners.size, 1);
  assert.equal(h.renders.length, 1);
});

test('mount passes the router connection monitor to the panel', () => {
  const h = harness({});
  assert.equal(h.host.mount(), true);
  assert.equal(panelProps(h.renders[0]).connection, h.router);
  h.host.unmount();
});

test('a resolved native renderer is mounted as the native surface', () => {
  const target: Record<string, unknown> = { quickAccess: () => null };
  const descriptor = Object.getOwnPropertyDescriptor(target, 'quickAccess');
  assert.ok(descriptor);
  const h = harness({
    nativeRenderer: {
      candidate: {
        owner: target,
        key: 'quickAccess',
        descriptor,
        evidence: [],
        confidence: 'high',
      },
      render: () => null,
    },
  });
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'native');
  assert.equal(h.appended.length, 0);
  h.host.unmount();
});

test('a late native structural failure switches to the visible overlay', () => {
  const target: Record<string, unknown> = { quickAccess: () => null };
  const descriptor = Object.getOwnPropertyDescriptor(target, 'quickAccess');
  assert.ok(descriptor);
  const h = harness({
    nativeRenderer: {
      candidate: {
        owner: target,
        key: 'quickAccess',
        descriptor,
        evidence: [],
        confidence: 'high',
      },
      render: () => null,
    },
  });
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'native');
  (target.quickAccess as (value: unknown) => unknown)({ props: { tabs: 'broken' } });
  assert.equal(h.host.surface, 'overlay');
  assert.equal(h.appended.length, 1);
  h.host.unmount();
});

test('unmount releases the listener and the host', () => {
  const h = harness({});
  assert.equal(h.host.mount(), true);
  h.host.unmount();
  assert.equal(h.listeners.size, 0);
  assert.equal(h.container()?.removed, true);
  assert.equal(h.host.surface, null);
});

interface PanelProps {
  connection?: unknown;
  onReady?: () => void;
  onUnmounted?: () => void;
  onVisibilityChange?: (open: boolean) => void;
}

function panelProps(element: unknown): PanelProps {
  return ((element as { props?: PanelProps } | undefined)?.props ?? {}) as PanelProps;
}

test('late callbacks from a retired overlay surface cannot affect the current mount', () => {
  let ready = 0;
  const statuses: QamStatus[] = [];
  const h = harness({
    onReady: () => {
      ready += 1;
    },
    onStatusChange: (status) => statuses.push(status),
  });
  assert.equal(h.host.mount(), true);
  const first = panelProps(h.renders[0]);
  first.onReady?.();
  assert.equal(ready, 1);
  assert.equal(h.host.status().mounted, true);

  h.host.unmount();
  assert.equal(h.host.mount(), true);
  const second = panelProps(h.renders.at(-1));
  assert.equal(h.host.status().mounted, false);

  // A late callback from the retired Surface A must not mark Surface B ready.
  first.onReady?.();
  first.onUnmounted?.();
  assert.equal(ready, 1);
  assert.equal(h.host.status().mounted, false);

  second.onReady?.();
  assert.equal(ready, 2);
  assert.equal(h.host.status().mounted, true);
  assert.equal(h.host.status().phase, 'ready');

  // Retired A cannot unmount current B.
  first.onUnmounted?.();
  assert.equal(h.host.status().mounted, true);
  second.onUnmounted?.();
  assert.equal(h.host.status().mounted, false);
});

test('a fallback overlay stays degraded after commit and ignores retired native callbacks', () => {
  const target: Record<string, unknown> = { quickAccess: (value: unknown) => value };
  const descriptor = Object.getOwnPropertyDescriptor(target, 'quickAccess');
  assert.ok(descriptor);
  let ready = 0;
  const h = harness({
    nativeRenderer: {
      candidate: {
        owner: target,
        key: 'quickAccess',
        descriptor,
        evidence: [],
        confidence: 'high',
      },
      render: () => null,
    },
    onReady: () => {
      ready += 1;
    },
  });
  assert.equal(h.host.mount(), true);
  assert.equal(h.host.surface, 'native');

  const rendered = (target.quickAccess as (value: unknown) => unknown)({
    props: { tabs: [] },
  }) as { props: { tabs: Array<{ id: string; content?: unknown }> } };
  const nativeTab = rendered.props.tabs.find((tab) => tab.id === 'zerodeck-qam');
  const nativeProps = panelProps(nativeTab?.content);
  nativeProps.onReady?.();
  assert.equal(ready, 1);
  assert.equal(h.host.status().phase, 'ready');

  // A late structural failure falls back to the overlay.
  (target.quickAccess as (value: unknown) => unknown)({ props: { tabs: 'broken' } });
  assert.equal(h.host.surface, 'overlay');
  const overlay = panelProps(h.renders.at(-1));
  overlay.onReady?.();
  assert.equal(ready, 2);
  assert.equal(h.host.status().surface, 'overlay');
  assert.equal(h.host.status().phase, 'degraded');
  assert.equal(h.host.status().mounted, true);

  overlay.onVisibilityChange?.(true);
  assert.equal(h.host.status().phase, 'degraded');
  assert.equal(h.host.status().visible, true);

  // Retired native callbacks cannot change the overlay's readiness.
  nativeProps.onReady?.();
  nativeProps.onUnmounted?.();
  nativeProps.onVisibilityChange?.(false);
  assert.equal(ready, 2);
  assert.equal(h.host.status().surface, 'overlay');
  assert.equal(h.host.status().phase, 'degraded');
  assert.equal(h.host.status().mounted, true);
  assert.equal(h.host.status().visible, true);
  h.host.unmount();
});
