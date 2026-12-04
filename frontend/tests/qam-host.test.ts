import assert from 'node:assert/strict';
import test from 'node:test';

import { QamHost } from '../src/qam/host.ts';

interface FakeElement {
  id: string;
  style: { display: string };
  isConnected: boolean;
  removed: boolean;
  ownerDocument?: { documentElement?: object; body?: object };
  remove(): void;
}

class FakeObserver {
  static instances: FakeObserver[] = [];
  disconnected = false;
  readonly callback: () => void;
  constructor(callback: () => void) {
    this.callback = callback;
    FakeObserver.instances.push(this);
  }
  observe(): void {}
  disconnect(): void {
    this.disconnected = true;
  }
}

function element(isConnected = true): FakeElement {
  const node: FakeElement = {
    id: '',
    style: { display: '' },
    isConnected,
    removed: false,
    remove: () => {
      node.removed = true;
      node.isConnected = false;
    },
  };
  return node;
}

interface Harness {
  host: QamHost;
  appended: FakeElement[];
  listeners: Map<string, () => void>;
  renders: unknown[];
  container: () => FakeElement | undefined;
  restore(): void;
}

function harness(options: {
  createRootThrows?: boolean;
  renderThrows?: boolean;
  target?: FakeElement;
  portal?: boolean;
}): Harness {
  const appended: FakeElement[] = [];
  const listeners = new Map<string, () => void>();
  const renders: unknown[] = [];
  const target = options.target ?? element(true);
  target.ownerDocument = { documentElement: {}, body: {} };
  const container = element(false);

  const documentFake = {
    createElement: () => container,
    body: {
      appendChild: (node: FakeElement) => {
        appended.push(node);
        node.isConnected = true;
      },
    },
  };
  const windowFake = {
    addEventListener: (name: string, listener: () => void) => listeners.set(name, listener),
    removeEventListener: (name: string) => listeners.delete(name),
    dispatchEvent: () => true,
  };
  const reactDom = {
    createPortal: options.portal === false ? undefined : (node: unknown) => node,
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

  const globals = globalThis as unknown as Record<string, unknown>;
  const previous = {
    document: globals.document,
    window: globals.window,
    react: globals.SP_REACTDOM,
    observer: globals.MutationObserver,
  };
  globals.document = documentFake;
  globals.window = windowFake;
  globals.SP_REACTDOM = reactDom;
  globals.MutationObserver = FakeObserver;
  globals.__zerodeckQamContainer = target;
  FakeObserver.instances = [];

  const host = new QamHost({
    router: {} as never,
    loader: {} as never,
    origin: 'http://127.0.0.1:1337',
    getToken: () => undefined,
  });
  return {
    host,
    appended,
    listeners,
    renders,
    container: () => (appended.length > 0 ? appended[0] : undefined),
    restore: () => {
      globals.document = previous.document;
      globals.window = previous.window;
      globals.SP_REACTDOM = previous.react;
      globals.MutationObserver = previous.observer;
      delete globals.__zerodeckQamContainer;
    },
  };
}

test('a root that cannot be created leaves no host or listener behind', () => {
  const h = harness({ createRootThrows: true });
  try {
    assert.equal(h.host.mount(), false);
    assert.equal(h.appended.length, 0);
    assert.equal(h.listeners.size, 0);
  } finally {
    h.restore();
  }
});

test('a failed portal render unmounts the root and removes the host', () => {
  const h = harness({ renderThrows: true });
  try {
    assert.equal(h.host.mount(), false);
    assert.equal(h.appended.length, 0);
    assert.equal(h.listeners.size, 0);
    assert.equal(h.host.surface, null);
  } finally {
    h.restore();
  }
});

test('a detached native target recovers the visible overlay', () => {
  const target = element(true);
  const h = harness({ target });
  try {
    assert.equal(h.host.mount(), true);
    assert.equal(h.host.surface, 'native');
    assert.equal(h.container()?.style.display, 'none');
    const observer = FakeObserver.instances[0];
    assert.ok(observer, 'a native target must be observed');

    target.isConnected = false;
    observer.callback();

    assert.equal(h.host.surface, 'overlay');
    assert.equal(h.container()?.style.display, '');
    assert.equal(h.container()?.removed, false);
    assert.equal(h.renders.length, 2);
    assert.equal(observer.disconnected, true);
  } finally {
    h.restore();
  }
});

test('unmount releases the observer, listener and host', () => {
  const h = harness({});
  try {
    assert.equal(h.host.mount(), true);
    assert.equal(h.listeners.size, 1);
    h.host.unmount();
    assert.equal(h.listeners.size, 0);
    assert.equal(h.container()?.removed, true);
    assert.equal(h.host.surface, null);
  } finally {
    h.restore();
  }
});
