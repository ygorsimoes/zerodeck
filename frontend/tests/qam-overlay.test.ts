import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import type { QamContext } from '../src/qam/context.ts';
import { createOverlaySurface } from '../src/qam/overlay.ts';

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

function fakeContext(): { context: QamContext; appended: FakeElement[] } {
  const appended: FakeElement[] = [];
  const document = {
    createElement: () => element(),
    body: {
      appendChild: (node: FakeElement) => {
        appended.push(node);
        node.isConnected = true;
      },
    },
  };
  const window = { document };
  return {
    context: { window: window as unknown as Window, document: document as unknown as Document },
    appended,
  };
}

test('overlay mounts into the visible document and unmounts cleanly', () => {
  const { context, appended } = fakeContext();
  const surface = createOverlaySurface({
    context,
    panel: () => null,
    reactDom: { createRoot: () => ({ render: () => {}, unmount: () => {} }) },
  });
  assert.equal(surface.mount(), true);
  assert.equal(appended.length, 1);
  assert.equal(appended[0]?.id, 'zerodeck-qam-host');
  surface.unmount();
  assert.equal(appended[0]?.removed, true);
});

test('an overlay without a React root fails without touching the document', () => {
  const { context, appended } = fakeContext();
  const surface = createOverlaySurface({ context, panel: () => null, reactDom: {} });
  assert.equal(surface.mount(), false);
  assert.equal(appended.length, 0);
});

test('a failed overlay render removes the host', () => {
  const { context, appended } = fakeContext();
  const surface = createOverlaySurface({
    context,
    panel: () => null,
    reactDom: {
      createRoot: () => ({
        render: () => {
          throw new Error('render failed');
        },
        unmount: () => {},
      }),
    },
  });
  assert.equal(surface.mount(), false);
  assert.equal(appended.length, 0);
});
