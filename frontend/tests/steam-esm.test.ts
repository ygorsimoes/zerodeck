import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { installSteamGlobalsFromEsm, installSteamGlobalsWithEsm } from '../src/steam-globals.ts';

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

test('normalizes and deduplicates relative and absolute module script URLs', async () => {
  const scope = page([
    '/react.js',
    'https://steamloopback.host/react.js',
    '/react-dom.js',
    'https://steamloopback.host/react-dom.js',
  ]);
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.deepEqual(imported, [
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
  ]);
});

test('rejects unexpected origins and schemes before any dynamic import', async () => {
  const scope = page([
    'https://evil.example/react.js',
    'data:text/javascript,export default 1',
    'javascript:alert(1)',
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
  ]);
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.deepEqual(imported, [
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
  ]);
});

test('trust policy is derived from the page context, not a fixed host allowlist', async () => {
  const scope = page(['/react.js', '/react-dom.js']);
  (scope as unknown as { location: { href: string } }).location = {
    href: 'https://steam.example/custom/ui/',
  };
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.deepEqual(imported, [
    'https://steam.example/react.js',
    'https://steam.example/react-dom.js',
  ]);
});

test('distinguishes cancellation from timeout and never publishes a cancelled attempt', async () => {
  const scope = page(['/react.js']);
  const controller = new AbortController();
  const cancelledPromise = installSteamGlobalsFromEsm(scope, {
    budgetMs: 1_000,
    signal: controller.signal,
    importModule: () => new Promise(() => {}),
  });
  setTimeout(() => controller.abort(), 10);
  const cancelled = await cancelledPromise;
  assert.equal(cancelled.ok, false);
  assert.match(cancelled.reason ?? '', /cancelled/i);
  assert.doesNotMatch(cancelled.reason ?? '', /timed out/i);
  assert.equal(scope.SP_REACT, undefined);

  const timed = await installSteamGlobalsFromEsm(page(['/react.js']), {
    budgetMs: 10,
    importModule: () => new Promise(() => {}),
  });
  assert.equal(timed.ok, false);
  assert.match(timed.reason ?? '', /timed out/i);
});

test('a stale attempt after an await cannot publish globals', async () => {
  const scope = page(['/react.js', '/react-dom.js']);
  let current = true;
  const result = await installSteamGlobalsFromEsm(scope, {
    isCurrent: () => current,
    importModule: async (url) => {
      if (url.endsWith('/react.js')) {
        current = false;
        return react;
      }
      return reactDom;
    },
  });

  assert.equal(result.ok, false);
  assert.match(result.reason ?? '', /cancelled/i);
  assert.equal(scope.SP_REACT, undefined);
  assert.equal(scope.SP_REACTDOM, undefined);
});

test('cross-origin document.baseURI resolves relative scripts but never expands trust', async () => {
  const scope = page([
    '/react.js',
    '/react-dom.js',
    '/jsx-runtime.js',
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
    'https://steamloopback.host/jsx-runtime.js',
  ]);
  const document = (scope as unknown as { document: Record<string, unknown> }).document;
  document.baseURI = 'https://evil.example/assets/';
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      if (url.endsWith('/jsx-runtime.js')) return jsx;
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.deepEqual(imported, [
    'https://steamloopback.host/react.js',
    'https://steamloopback.host/react-dom.js',
    'https://steamloopback.host/jsx-runtime.js',
  ]);
  assert.equal(scope.SP_REACT, react);
});

test('same-origin document.baseURI resolves relative module scripts correctly', async () => {
  const scope = page(['react.js', 'react-dom.js', 'jsx-runtime.js']);
  const document = (scope as unknown as { document: Record<string, unknown> }).document;
  document.baseURI = 'https://steamloopback.host/assets/';
  const imported: string[] = [];
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async (url) => {
      imported.push(url);
      if (url.endsWith('/jsx-runtime.js')) return jsx;
      return url.endsWith('/react.js') ? react : reactDom;
    },
  });

  assert.equal(result.ok, true);
  assert.deepEqual(imported, [
    'https://steamloopback.host/assets/react.js',
    'https://steamloopback.host/assets/react-dom.js',
    'https://steamloopback.host/assets/jsx-runtime.js',
  ]);
});

test('document.baseURI alone never establishes a trusted origin', async () => {
  const scope = page(['/react.js', '/react-dom.js', '/jsx-runtime.js']);
  (scope as unknown as { location?: unknown }).location = undefined;
  const document = (scope as unknown as { document: Record<string, unknown> }).document;
  document.baseURI = 'https://steamloopback.host/';
  let imported = 0;
  const result = await installSteamGlobalsFromEsm(scope, {
    importModule: async () => {
      imported += 1;
      return react;
    },
  });

  assert.equal(result.ok, false);
  assert.equal(imported, 0);
  assert.match(result.reason ?? '', /trusted origin/);
});

test('a complete valid preexisting globals set is preserved instead of mixed with imports', async () => {
  const existingReact = { ...react };
  const existingDom = { ...reactDom };
  const existingJsx = { ...jsx };
  const scope = page(['/react.js', '/react-dom.js', '/jsx-runtime.js']) as unknown as Record<
    string,
    unknown
  >;
  scope.SP_REACT = existingReact;
  scope.SP_REACTDOM = existingDom;
  scope.SP_JSX = existingJsx;
  const importedReact = { ...react };
  const importedDom = { ...reactDom };
  const importedJsx = { ...jsx };
  const result = await installSteamGlobalsFromEsm(
    scope as unknown as NonNullable<Parameters<typeof installSteamGlobalsFromEsm>[0]>,
    {
      importModule: async (url) => {
        if (url.endsWith('/jsx-runtime.js')) return importedJsx;
        return url.endsWith('/react.js') ? importedReact : importedDom;
      },
    },
  );

  assert.equal(result.ok, true);
  assert.equal(scope.SP_REACT, existingReact);
  assert.equal(scope.SP_REACTDOM, existingDom);
  assert.equal(scope.SP_JSX, existingJsx);
});
