import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';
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

test('Steam 19.1.1 hidden cache loads only identified runtimes and joins client exports', () => {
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
  assert.equal(installSteamGlobals(scope), true);
  assert.deepEqual(loaded, ['react', 'dom', 'client']);
  assert.equal(scope?.SP_REACTDOM?.createRoot, reactDom.createRoot);
  assert.equal(scope?.SP_REACTDOM?.createPortal, reactDom.createPortal);
  assert.equal(scope?.SP_REACTDOM?.hydrateRoot, hydrateRoot);
  assert.equal(scope?.SP_REACTDOM?.version, version);
});

test('hidden cache never executes ambiguous or unrelated factories', () => {
  const loaded: string[] = [];
  const modules: Record<string, unknown> = {
    reactA: { default: react },
    reactB: { default: react },
    dom: { createPortal: reactDom.createPortal },
    client: { createRoot: reactDom.createRoot },
    unrelated: {},
  };
  const require = Object.assign(
    (id: string) => {
      loaded.push(id);
      return modules[id];
    },
    {
      m: {
        reactA: () => 'react.transitional.element PureComponent useLayoutEffect createElement',
        reactB: () => 'react.transitional.element PureComponent useLayoutEffect createElement',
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
  const result = installSteamGlobalsDetailed(scope);
  assert.equal(result.ok, false);
  // The ambiguous react signature is skipped; only the unique dom/client candidates run.
  assert.deepEqual(loaded, ['dom', 'client']);
  assert.equal(scope?.SP_REACT, undefined);
});

test('hidden cache isolates incomplete runtime chunks that throw while loading', () => {
  const loaded: string[] = [];
  const require = Object.assign(
    (id: string) => {
      loaded.push(id);
      if (id === 'react') throw new Error('incomplete chunk');
      return id === 'dom'
        ? { createPortal: reactDom.createPortal }
        : { createRoot: reactDom.createRoot };
    },
    {
      m: {
        react: () => 'react.transitional.element PureComponent useLayoutEffect createElement',
        dom: () => 'react.portal flushSync createPortal',
        client: () => 'react.transitional.element react.portal createRoot useLayoutEffect',
      },
    },
  );
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2](require);
    return 1;
  };
  const scope = { webpackChunksteamui: chunks } as Parameters<typeof installSteamGlobals>[0];
  const result = installSteamGlobalsDetailed(scope);
  assert.equal(result.ok, false);
  assert.deepEqual(loaded, ['react', 'dom', 'client']);
  assert.equal(scope?.SP_REACT, undefined);
});

test('a readable hidden cache preserves every react-dom/client export without executing factories', () => {
  const loaded: string[] = [];
  const hydrateRoot = () => {};
  const version = '19.1.1';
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

test('mixed module candidates never combine first React, DOM/client or JSX pieces', () => {
  const reactAlt = { ...react };
  const domAlt = { ...reactDom };
  const jsxAlt = { ...jsx };
  assert.equal(selectSteamGlobals([react, reactAlt, domAlt, jsx]), undefined);
  assert.equal(selectSteamGlobals([react, domAlt, { ...reactDom }, jsx]), undefined);
  assert.equal(selectSteamGlobals([react, domAlt, jsx, jsxAlt]), undefined);
  const portalA = { createPortal: () => {} };
  const portalB = { createPortal: () => {} };
  const client = { createRoot: () => {} };
  assert.equal(selectSteamGlobals([react, portalA, portalB, client]), undefined);
  const clientA = { createRoot: () => {} };
  const clientB = { createRoot: () => {} };
  assert.equal(selectSteamGlobals([react, portalA, clientA, clientB]), undefined);
});

test('a coherent complete module/source set wins over unrelated historical candidates', () => {
  const bundled = {
    ...react,
    createPortal: reactDom.createPortal,
    createRoot: reactDom.createRoot,
    jsx: jsx.jsx,
    jsxs: jsx.jsxs,
    Fragment: fragment,
  };
  const selected = selectSteamGlobals([
    { ...react },
    { ...reactDom },
    { ...jsx },
    { default: bundled },
  ]);
  assert.equal(selected?.react, bundled);
  assert.equal(selected?.reactDom, bundled);
  assert.equal(selected?.jsx, bundled);
});

test('a single-source ReactDOM bundle keeps an explicit coherent JSX runtime', () => {
  const bundle = {
    ...react,
    createPortal: reactDom.createPortal,
    createRoot: reactDom.createRoot,
  };
  const selected = selectSteamGlobals([bundle, jsx]);
  assert.equal(selected?.react, bundle);
  assert.equal(selected?.reactDom, bundle);
  assert.equal(selected?.jsx, jsx);
});

test('multiple standalone coherent complete sets are rejected as ambiguous', () => {
  const bundle = (marker: string) => ({
    ...react,
    createPortal: () => ({ marker }),
    createRoot: () => ({ marker }),
    jsx: () => ({ marker }),
    jsxs: () => ({ marker }),
    Fragment: fragment,
  });
  assert.equal(selectSteamGlobals([bundle('a'), bundle('b')]), undefined);
});

test('historical partial globals are not mixed with a coherent module set', () => {
  const historicalReact = { ...react };
  const historicalJsx = { ...jsx };
  const newReact = { ...react };
  const newReactDom = {
    createPortal: reactDom.createPortal,
    createRoot: reactDom.createRoot,
  };
  const newJsx = { ...jsx };
  const cache = {
    react: { exports: newReact },
    dom: { exports: newReactDom },
    jsx: { exports: newJsx },
  };
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: { c: unknown }) => void])[2]({ c: cache });
    return 1;
  };
  const scope = {
    SP_REACT: historicalReact,
    SP_JSX: historicalJsx,
    webpackChunksteamui: chunks,
  } as unknown as NonNullable<Parameters<typeof installSteamGlobalsDetailed>[0]> &
    Record<string, unknown>;
  const result = installSteamGlobalsDetailed(scope);
  assert.equal(result.ok, true);
  assert.equal(result.strategy, 'webpack');
  assert.equal(scope.SP_REACT, newReact);
  assert.equal(scope.SP_REACTDOM, newReactDom);
  assert.equal(scope.SP_JSX, newJsx);
});
