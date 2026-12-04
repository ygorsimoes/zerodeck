import assert from 'node:assert/strict';
import test from 'node:test';

import { chooseQamSurface, findNativeQamContainer } from '../src/qam/native.ts';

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

const createRoot = { createPortal: () => null };

test('a container without portal support keeps the visible overlay', () => {
  assert.deepEqual(
    chooseQamSurface({}, () => container),
    { surface: 'overlay', target: null },
  );
});

test('a detached container keeps the visible overlay', () => {
  const detached = { isConnected: false } as unknown as Element;
  assert.deepEqual(
    chooseQamSurface(createRoot, () => detached),
    { surface: 'overlay', target: null },
  );
});

test('a connected container with portal support uses the native surface', () => {
  const connected = { isConnected: true } as unknown as Element;
  assert.deepEqual(
    chooseQamSurface(createRoot, () => connected),
    { surface: 'native', target: connected },
  );
});

test('a missing container keeps the visible overlay', () => {
  assert.deepEqual(
    chooseQamSurface(createRoot, () => null),
    { surface: 'overlay', target: null },
  );
});
