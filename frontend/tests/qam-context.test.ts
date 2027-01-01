import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { resolveVisibleContext } from '../src/qam/context.ts';

interface FakeWindow {
  document: {
    visibilityState: 'visible' | 'hidden';
    body: object;
    defaultView?: FakeWindow;
  };
  innerWidth: number;
  innerHeight: number;
  name: string;
  documentTitle: string;
}

function fakeWindow(options: {
  width: number;
  height: number;
  title?: string;
  visibility?: 'visible' | 'hidden';
  restricted?: boolean;
}): FakeWindow {
  const win = {
    document: undefined as unknown as FakeWindow['document'],
    innerWidth: options.width,
    innerHeight: options.height,
    name: options.title ?? '',
    documentTitle: options.title ?? '',
  } as FakeWindow;
  const document = {
    visibilityState: options.visibility ?? 'visible',
    body: {},
    defaultView: win,
  };
  Object.defineProperty(win, 'document', {
    get() {
      if (options.restricted) throw new Error('cross-origin');
      return document;
    },
  });
  return win;
}

test('prefers a visible Big Picture window over the 1x1 shared document', () => {
  const shared = fakeWindow({ width: 1, height: 1, title: 'SharedJSContext' });
  const bigPicture = fakeWindow({ width: 1280, height: 800, title: 'Steam Big Picture Mode' });
  const resolved = resolveVisibleContext({
    document: shared.document as unknown as Document,
    windows: [shared as unknown as Window, bigPicture as unknown as Window],
  });
  assert.equal(resolved?.window, bigPicture);
  assert.equal(resolved?.document, bigPicture.document);
});

test('returns null when every document is hidden or 1x1', () => {
  const hidden = fakeWindow({ width: 1280, height: 800, visibility: 'hidden' });
  const tiny = fakeWindow({ width: 1, height: 1 });
  assert.equal(
    resolveVisibleContext({
      document: hidden.document as unknown as Document,
      windows: [hidden as unknown as Window, tiny as unknown as Window],
    }),
    null,
  );
});

test('a restricted document is ignored instead of breaking the surface', () => {
  const restricted = fakeWindow({ width: 1280, height: 800, restricted: true });
  const visible = fakeWindow({ width: 1280, height: 800, title: 'Steam Big Picture Mode' });
  const resolved = resolveVisibleContext({
    windows: [restricted as unknown as Window, visible as unknown as Window],
  });
  assert.equal(resolved?.window, visible);
});

test('uses the scope document when it is the only visible surface', () => {
  const visible = fakeWindow({ width: 1280, height: 800, title: 'Steam Big Picture Mode' });
  const resolved = resolveVisibleContext({ document: visible.document as unknown as Document });
  assert.equal(resolved?.window, visible);
});
