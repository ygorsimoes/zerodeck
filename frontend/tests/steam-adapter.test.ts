import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  type AdapterScope,
  detectSteamEnvironment,
  selectBootstrapStrategy,
} from '../src/steam/adapter.ts';
import { installSteamGlobalsDetailed } from '../src/steam-globals.ts';

class FakeComponent {}
const react = {
  Component: FakeComponent,
  PureComponent: FakeComponent,
  Fragment: Symbol('fragment'),
  createElement: () => ({}),
  useCallback: () => {},
  useEffect: () => {},
  useLayoutEffect: () => {},
  useMemo: () => {},
  useRef: () => {},
  useState: () => {},
};
const reactDom = { createRoot: () => {}, createPortal: () => {} };

function scopeWith(documentMatch: boolean, webpack: boolean): AdapterScope {
  return {
    webpackChunksteamui: webpack ? [] : undefined,
    document: { querySelector: () => (documentMatch ? ({} as Element) : null) },
  };
}

test('detects a Webpack Steam client', () => {
  const environment = detectSteamEnvironment(scopeWith(false, true));
  assert.equal(environment.mode, 'webpack');
  assert.equal(selectBootstrapStrategy(environment), 'webpack');
});

test('detects an ES module Steam client without pretending it is Webpack', () => {
  const environment = detectSteamEnvironment(scopeWith(true, false));
  assert.equal(environment.mode, 'esm');
  assert.equal(environment.hasEsmLibrary, true);
  assert.equal(selectBootstrapStrategy(environment), 'esm');
});

test('prefers preinstalled React globals over client detection', () => {
  const environment = detectSteamEnvironment({
    ...scopeWith(true, true),
    SP_REACT: react,
    SP_REACTDOM: reactDom,
  });
  assert.equal(selectBootstrapStrategy(environment), 'globals');
});

test('reports a bounded reason for an ES module client instead of a Webpack-only failure', () => {
  const result = installSteamGlobalsDetailed(
    scopeWith(true, false) as Parameters<typeof installSteamGlobalsDetailed>[0],
  );
  assert.equal(result.ok, false);
  assert.equal(result.strategy, 'esm');
  assert.match(result.reason ?? '', /ES module/);
  assert.doesNotMatch(result.reason ?? '', /webpackChunksteamui/);
});

test('uses globals without touching Webpack when Steam already provides them', () => {
  const scope = {
    SP_REACT: react,
    SP_REACTDOM: reactDom,
  } as Record<string, unknown>;
  const result = installSteamGlobalsDetailed(
    scope as Parameters<typeof installSteamGlobalsDetailed>[0],
  );
  assert.equal(result.ok, true);
  assert.equal(result.strategy, 'globals');
  assert.equal(typeof (scope.SP_JSX as { jsx?: unknown }).jsx, 'function');
});
