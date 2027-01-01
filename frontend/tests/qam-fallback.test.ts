import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';
import { type FallbackScope, renderFallback, showFallback } from '../src/fallback.ts';
import type { QamContext } from '../src/qam/context.ts';

interface FakeElement {
  id: string;
  textContent: string;
  style: { cssText: string };
  setAttribute: (name: string, value: string) => void;
  remove: () => void;
}

function fakeContext(): { context: QamContext; appended: FakeElement[] } {
  const appended: FakeElement[] = [];
  const document = {
    createElement: (): FakeElement => {
      const node: FakeElement = {
        id: '',
        textContent: '',
        style: { cssText: '' },
        setAttribute: () => {},
        remove: () => {},
      };
      return node;
    },
    body: {
      appendChild: (node: FakeElement) => {
        appended.push(node);
      },
    },
  };
  const window = { document };
  return {
    context: { window: window as unknown as Window, document: document as unknown as Document },
    appended,
  };
}

test('fallback renders into the provided visible context', () => {
  const { context, appended } = fakeContext();
  renderFallback(context, 'loader failed');
  assert.equal(appended.length, 1);
  assert.equal(appended[0]?.id, 'zerodeck-fallback');
  assert.match(appended[0]?.textContent ?? '', /loader failed/);
});

test('fallback without a context does not throw or guess a document', () => {
  assert.doesNotThrow(() => renderFallback(null, 'loader failed'));
});

function makeFallbackScope(attempt: string): {
  scope: FallbackScope;
  appended: FakeElement[];
} {
  const appended: FakeElement[] = [];
  const document = {
    title: '',
    visibilityState: 'visible',
    createElement: (): FakeElement => ({
      id: '',
      textContent: '',
      style: { cssText: '' },
      setAttribute: () => {},
      remove: () => {},
    }),
    body: {
      appendChild: (node: FakeElement) => {
        appended.push(node);
      },
    },
    defaultView: undefined as unknown as Window,
  };
  const window = {
    document,
    innerWidth: 1280,
    innerHeight: 720,
    name: 'QuickAccess',
  };
  document.defaultView = window as unknown as Window;
  const scope = {
    document: document as unknown as Document,
    top: window as unknown as Window,
    __zerodeckCef: { instance: 'daemon-1', context: 'ctx-1', attempt },
  } as unknown as FallbackScope;
  return { scope, appended };
}

test('a delayed old fallback after a newer attempt is active renders no banner', () => {
  const { scope, appended } = makeFallbackScope('attempt-2');
  scope.__zerodeckBootstrap = {
    status: 'active',
    attempt: 'attempt-2',
    instance: 'daemon-1',
    context: 'ctx-1',
    mount: 'mount-new',
  };

  const rendered = showFallback(
    scope,
    'https://steamloopback.host/frontend/fallback.js?cef_attempt=attempt-1&cef_instance=daemon-1&cef_context=ctx-1&cef_mount=mount-old',
  );

  assert.equal(rendered, false);
  assert.equal(appended.length, 0);
});

test('an old fallback whose current attempt already changed renders no banner', () => {
  const { scope, appended } = makeFallbackScope('attempt-2');
  scope.__zerodeckBootstrap = {
    status: 'loading',
    attempt: 'attempt-2',
    instance: 'daemon-1',
    context: 'ctx-1',
  };

  assert.equal(
    showFallback(
      scope,
      'https://steamloopback.host/frontend/fallback.js?cef_attempt=attempt-1&cef_instance=daemon-1&cef_context=ctx-1',
    ),
    false,
  );
  assert.equal(appended.length, 0);
});

test('the current failed attempt still renders its fallback banner', () => {
  const { scope, appended } = makeFallbackScope('attempt-1');
  scope.__zerodeckBootstrap = {
    status: 'failed',
    attempt: 'attempt-1',
    instance: 'daemon-1',
    context: 'ctx-1',
    mount: 'mount-current',
  };

  assert.equal(
    showFallback(
      scope,
      'https://steamloopback.host/frontend/fallback.js?cef_attempt=attempt-1&cef_instance=daemon-1&cef_context=ctx-1&cef_mount=mount-current',
    ),
    true,
  );
  assert.equal(appended.length, 1);
  assert.equal(appended[0]?.id, 'zerodeck-fallback');
});
