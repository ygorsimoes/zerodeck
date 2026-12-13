import assert from 'node:assert/strict';
import test from 'node:test';
import { renderFallback } from '../src/fallback.ts';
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
