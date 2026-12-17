import assert from 'node:assert/strict';
import test from 'node:test';
import { validateSteamGlobals } from '../src/steam/contract.ts';
import {
  installSteamGlobals,
  installSteamGlobalsDetailed,
  installSteamGlobalsWithEsm,
  selectSteamGlobals,
} from '../src/steam-globals.ts';

class FakeComponent {}
const fragment = Symbol('fragment');
const react = {
  Component: FakeComponent,
  PureComponent: FakeComponent,
  Fragment: fragment,
  createElement: () => ({}),
  useCallback: () => {},
  useEffect: () => {},
  useLayoutEffect: () => {},
  useMemo: () => {},
  useRef: () => {},
  useState: () => {},
};
const reactDom = { createRoot: () => {}, createPortal: () => {} };
const jsx = { jsx: () => ({}), jsxs: () => ({}), Fragment: fragment };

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

test('Steam hidden cache merges every react-dom/client export without touching factories', () => {
  const loaded: string[] = [];
  const hydrateRoot = () => {};
  const version = '19.1.1';
  const modules: Record<string, unknown> = {
    react: { default: react },
    dom: { createPortal: reactDom.createPortal },
    client: { createRoot: reactDom.createRoot, hydrateRoot, version },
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
  // Without a readable cache, discovery must not execute Webpack factories as a fallback.
  const noCache = installSteamGlobalsDetailed(scope);
  assert.equal(noCache.ok, false);
  assert.equal(noCache.reason, 'webpack_cache_unavailable');
  assert.deepEqual(loaded, []);

  // Reading an existing cache preserves all client exports, not just createRoot.
  const cache = {
    react: { exports: { default: react } },
    dom: { exports: { createPortal: reactDom.createPortal } },
    client: { exports: { createRoot: reactDom.createRoot, hydrateRoot, version } },
  };
  const chunksWithCache: unknown[] = [];
  chunksWithCache.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2]({ c: cache });
    return 1;
  };
  const cachedScope = {
    webpackChunksteamui: chunksWithCache,
  } as Parameters<typeof installSteamGlobals>[0];
  assert.equal(installSteamGlobals(cachedScope), true);
  assert.deepEqual(loaded, []);
  assert.equal(cachedScope?.SP_REACTDOM?.createRoot, reactDom.createRoot);
  assert.equal(cachedScope?.SP_REACTDOM?.createPortal, reactDom.createPortal);
  assert.equal(cachedScope?.SP_REACTDOM?.hydrateRoot, hydrateRoot);
  assert.equal(cachedScope?.SP_REACTDOM?.version, version);
});

test('the React contract requires used hooks but not optional hydrateRoot/flushSync', () => {
  assert.deepEqual(validateSteamGlobals({ react, reactDom, jsx }).ok, true);
  const { useState: _useState, ...withoutHook } = react;
  assert.equal(validateSteamGlobals({ react: withoutHook, reactDom, jsx }).ok, false);
  const { jsx: _jsx, ...withoutJsx } = jsx;
  assert.equal(validateSteamGlobals({ react, reactDom, jsx: withoutJsx }).ok, false);
  const incoherent = { ...jsx, Fragment: Symbol('other') };
  assert.equal(validateSteamGlobals({ react, reactDom, jsx: incoherent }).ok, false);
});

test('select and cache discovery protect property getters', () => {
  const hostile = {};
  Object.defineProperty(hostile, 'default', {
    get() {
      throw new Error('lazy export');
    },
  });
  assert.equal(selectSteamGlobals([hostile]), undefined);
  const selected = selectSteamGlobals([hostile, react, reactDom, jsx]);
  assert.equal(selected?.react, react);

  const throwingExports = {};
  Object.defineProperty(throwingExports, 'exports', {
    get() {
      throw new Error('uninitialized');
    },
  });
  const cache = {
    broken: throwingExports,
    react: { exports: react },
    dom: { exports: reactDom },
  };
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2]({ c: cache });
    return 1;
  };
  const scope = {
    webpackChunksteamui: chunks,
  } as Parameters<typeof installSteamGlobals>[0];
  assert.equal(installSteamGlobals(scope), true);
  assert.equal(scope?.SP_REACT, react);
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
