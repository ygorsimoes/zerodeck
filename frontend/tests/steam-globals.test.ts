import assert from 'node:assert/strict';
import test from 'node:test';

import {
  installSteamGlobals,
  installSteamGlobalsWithEsm,
  selectSteamGlobals,
} from '../src/steam-globals.ts';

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

test('Steam 19.1.1 hidden cache loads only identified runtimes and joins client exports', () => {
  const loaded: string[] = [];
  const modules: Record<string, unknown> = {
    react: { default: react },
    dom: { createPortal: reactDom.createPortal },
    client: { createRoot: reactDom.createRoot },
  };
  const require = Object.assign(
    (id: string) => {
      loaded.push(id);
      return modules[id];
    },
    {
      m: {
        react: () => 'react.transitional.element PureComponent useLayoutEffect createElement',
        dom: () => 'react.portal flushSync createPortal',
        client: () => 'react.transitional.element react.portal createRoot useLayoutEffect',
        unrelated: () => 'createRoot createPortal',
      },
    },
  );
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2](require);
    return 1;
  };
  const scope = { webpackChunksteamui: chunks } as Parameters<typeof installSteamGlobals>[0];
  assert.equal(installSteamGlobals(scope), true);
  assert.deepEqual(loaded, ['react', 'dom', 'client']);
  assert.equal(scope?.SP_REACTDOM?.createRoot, reactDom.createRoot);
  assert.equal(scope?.SP_REACTDOM?.createPortal, reactDom.createPortal);
});

test('a delayed cache can become ready without executing factories', async () => {
  const cache: Record<string, { exports: unknown }> = {};
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2]({ c: cache });
    return 1;
  };
  const scope = { webpackChunksteamui: chunks } as Parameters<typeof installSteamGlobals>[0];
  const pending = installSteamGlobalsWithEsm(scope);
  cache.react = { exports: react };
  cache.dom = { exports: reactDom };
  assert.equal((await pending).ok, true);
  assert.equal(scope?.SP_REACT, react);
});
