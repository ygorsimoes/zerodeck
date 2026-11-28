import assert from 'node:assert/strict';
import test from 'node:test';

import { installSteamGlobals, selectSteamGlobals } from '../src/steam-globals.ts';

class FakeComponent {}
const react = {
  Component: FakeComponent,
  PureComponent: FakeComponent,
  useLayoutEffect: () => {},
  createElement: () => ({}),
  Fragment: Symbol('fragment'),
};
const reactDom = { createRoot: () => {}, createPortal: () => {} };
const jsx = { jsx: () => ({}), jsxs: () => ({}) };

test('selects React, ReactDOM and the JSX runtime from module exports', () => {
  const selected = selectSteamGlobals([{ unrelated: true }, react, reactDom, jsx]);
  assert.equal(selected?.react, react);
  assert.equal(selected?.reactDom, reactDom);
  assert.equal(selected?.jsx, jsx);
});

test('requires React and ReactDOM', () => {
  assert.equal(selectSteamGlobals([react]), undefined);
  assert.equal(selectSteamGlobals([reactDom]), undefined);
});

test('installs JSX fallback when Steam has no JSX module', () => {
  const scope = {
    SP_REACT: react,
    SP_REACTDOM: reactDom,
    SP_JSX: undefined,
  } as unknown as Parameters<typeof installSteamGlobals>[0];
  assert.equal(installSteamGlobals(scope), true);
  assert.equal(typeof scope?.SP_JSX?.jsx, 'function');
  assert.equal(typeof scope?.SP_JSX?.jsxs, 'function');
});

test('returns false when React is unavailable', () => {
  const scope = { webpackChunksteamui: [] } as unknown as Parameters<typeof installSteamGlobals>[0];
  assert.equal(installSteamGlobals(scope), false);
});
