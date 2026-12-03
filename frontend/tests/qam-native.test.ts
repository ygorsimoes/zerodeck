import assert from 'node:assert/strict';
import test from 'node:test';

import { findNativeQamContainer } from '../src/qam/native.ts';

const container = { id: 'steam-qam' } as unknown as Element;

test('uses a container Steam offers through the global integration hook', () => {
  assert.equal(findNativeQamContainer({ __zerodeckQamContainer: container }), container);
});

test('finds a container marked for the loader in the page', () => {
  const document = {
    querySelector: (selector: string) =>
      selector === '[data-zerodeck-qam-container]' ? container : null,
  };
  assert.equal(findNativeQamContainer({ document }), container);
});

test('falls back to the overlay when no native container exists', () => {
  assert.equal(findNativeQamContainer({ document: { querySelector: () => null } }), null);
  assert.equal(findNativeQamContainer({}), null);
});

test('a restricted document does not throw', () => {
  const document = {
    querySelector: () => {
      throw new Error('denied');
    },
  };
  assert.equal(findNativeQamContainer({ document }), null);
});
