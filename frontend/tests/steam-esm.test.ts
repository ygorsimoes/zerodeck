import assert from 'node:assert/strict';
import test from 'node:test';

import { installSteamGlobalsFromEsm, installSteamGlobalsWithEsm } from '../src/steam-globals.ts';

class FakeComponent {}
const react = {
  Component: FakeComponent,
  PureComponent: FakeComponent,
  useLayoutEffect: () => {},
  createElement: () => ({}),
  Fragment: Symbol('fragment'),
};
const reactDom = { createRoot: () => {}, createPortal: () => {} };
const jsx = { jsx: () => ({}), jsxs: () => ({}), Fragment: Symbol('fragment') };

interface Script {
  getAttribute(name: string): string | null;
}

function script(src: string): Script {
  return {
    getAttribute: (name: string) => (name === 'src' ? src : null),
  };
}

function page(sources: string[], hasEsmLibrary = true) {
  return {
    location: { href: 'https://steamloopback.host/' },
    document: {
      querySelector: () => (hasEsmLibrary ? script('https://steamloopback.host/library.js') : null),
      querySelectorAll: () => sources.map(script),
    },
  } as unknown as NonNullable<Parameters<typeof installSteamGlobalsFromEsm>[0]>;
}

test('resolves React from Steam module scripts without touching the page', async () => {
  const scope = page(['/library.js', '/react.js', '/react-dom.js', '/jsx-runtime.js']);
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      if (url.endsWith('/react.js')) return react;
      if (url.endsWith('/react-dom.js')) return reactDom;
      if (url.endsWith('/jsx-runtime.js')) return jsx;
      return {};
    },
  });

  assert.equal(result.ok, true);
  assert.equal(result.strategy, 'esm');
  assert.deepEqual(imported, [
    'https://steamloopback.host/library.js',
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
    'https://steamloopback.host/jsx-runtime.js',
  ]);
  assert.equal(scope.SP_REACT, react);
  assert.equal(scope.SP_REACTDOM, reactDom);
  assert.equal(scope.SP_JSX, jsx);
});

test('imports each module once even when the page lists it twice', async () => {
  const scope = page(['/react.js', '/react.js', '/react-dom.js']);
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.equal(imported.length, 2);
});

test('a module that fails to import does not stop the next one', async () => {
  const scope = page(['/broken.js', '/react.js', '/react-dom.js']);
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      if (url.endsWith('/broken.js')) throw new Error('not a module');
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.equal(scope.SP_REACT, react);
});

test('reports a bounded reason when no module exposes React', async () => {
  const scope = page(['/a.js', '/b.js']);
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async () => ({ helper: () => {} }),
  });

  assert.equal(result.ok, false);
  assert.equal(result.strategy, 'esm');
  assert.match(result.reason ?? '', /without a React runtime/);
  assert.equal(scope.SP_REACT, undefined);
});

test('bounds how many Steam modules one probe imports', async () => {
  const scope = page(['/a.js', '/b.js', '/c.js'], true);
  const imported: string[] = [];
  await installSteamGlobalsFromEsm(scope, {
    limit: 2,
    importModule: async (url) => {
      imported.push(url);
      return {};
    },
  });

  assert.deepEqual(imported, [
    'https://steamloopback.host/a.js',
    'https://steamloopback.host/b.js',
  ]);
});

test('a page without module scripts fails closed instead of guessing', async () => {
  const scope = page([], false);
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async () => react,
  });

  assert.equal(result.ok, false);
  assert.equal(result.strategy, 'esm');
});

test('abandons a stalled Steam module import when the budget runs out', async () => {
  const scope = page(['/stalled.js']);
  const started = Date.now();
  const result = await installSteamGlobalsFromEsm(scope, {
    budgetMs: 20,
    importModule: () => new Promise(() => {}),
  });

  assert.equal(result.ok, false);
  assert.equal(result.strategy, 'esm');
  assert.ok(Date.now() - started < 2_000, 'the bridge must not wait on a stalled import forever');
});

test('the resolver prefers preinstalled globals over the module bridge', async () => {
  const scope = page(['/react.js']) as unknown as Record<string, unknown>;
  scope.SP_REACT = react;
  scope.SP_REACTDOM = reactDom;
  let imported = 0;
  const result = await installSteamGlobalsWithEsm(
    scope as NonNullable<Parameters<typeof installSteamGlobalsWithEsm>[0]>,
    {
      importModule: async () => {
        imported += 1;
        return {};
      },
    },
  );

  assert.equal(result.ok, true);
  assert.equal(result.strategy, 'globals');
  assert.equal(imported, 0);
});

test('the resolver uses the module bridge for an ES module client', async () => {
  const scope = page(['/react.js', '/react-dom.js']);
  const result = await installSteamGlobalsWithEsm(scope, {
    importModule: async (url) => (url.endsWith('/react.js') ? react : reactDom),
  });

  assert.equal(result.ok, true);
  assert.equal(result.strategy, 'esm');
  assert.equal(scope.SP_REACT, react);
});
