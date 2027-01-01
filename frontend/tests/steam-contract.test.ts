import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'vite-plus/test';

import {
  classifySteamGlobalExport,
  requiredSteamGlobalExports,
  STEAM_GLOBAL_CONTRACT,
  validateSteamGlobals,
} from '../src/steam/contract.ts';
import {
  assertNoNpmReactBundle,
  renderSteamGlobalModule,
  steamExternalsPlugin,
} from '../vite.config.ts';

const SOURCE_ROOT = new URL('../src/', import.meta.url).pathname;

function sourceFiles(directory: string): string[] {
  const files: string[] = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      files.push(...sourceFiles(path));
    } else if (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx')) {
      files.push(path);
    }
  }
  return files;
}

function runtimeNamedImports(source: string): Array<{ pkg: string; names: string[] }> {
  const imports: Array<{ pkg: string; names: string[] }> = [];
  const pattern = /\bimport\s+([\s\S]*?)\s+from\s+['"]([^'"]+)['"]/g;
  for (const match of source.matchAll(pattern)) {
    const clause = match[1] ?? '';
    const pkg = match[2] ?? '';
    if (/^\s*type\b/.test(clause)) continue;
    const namespace = clause.match(/^\s*\*\s+as\s+\w+$/);
    if (namespace) continue;
    const braces = clause.match(/\{([\s\S]*?)\}/);
    if (!braces) continue;
    const names: string[] = [];
    for (const raw of (braces[1] ?? '').split(',')) {
      const specifier = raw.trim();
      if (!specifier || /^type\s+/.test(specifier)) continue;
      const name = specifier.split(/\s+as\s+/)[0]?.trim();
      if (name && /^[A-Za-z_$][\w$]*$/.test(name)) names.push(name);
    }
    if (names.length > 0) imports.push({ pkg, names });
  }
  return imports;
}

test('every named React import in the frontend source is mapped and classified', () => {
  const reactPackages = new Set(Object.keys(STEAM_GLOBAL_CONTRACT));
  for (const file of sourceFiles(SOURCE_ROOT)) {
    const source = readFileSync(file, 'utf8');
    for (const { pkg, names } of runtimeNamedImports(source)) {
      if (!reactPackages.has(pkg)) continue;
      for (const name of names) {
        const classification = classifySteamGlobalExport(pkg, name);
        assert.ok(classification, `${file} imports unclassified React export ${pkg}#${name}`);
      }
    }
  }
});

test('the contract shims every classified export and keeps optional APIs non-required', () => {
  for (const [pkg, contract] of Object.entries(STEAM_GLOBAL_CONTRACT)) {
    const shim = renderSteamGlobalModule(pkg, contract.globalKey);
    for (const name of Object.keys(contract.exports)) {
      assert.match(shim, new RegExp(`export const ${name}\\b`), `${pkg}#${name}`);
    }
  }
  assert.equal(classifySteamGlobalExport('react-dom', 'flushSync'), 'compat');
  assert.equal(classifySteamGlobalExport('react-dom', 'hydrateRoot'), 'compat');
  assert.equal(classifySteamGlobalExport('react', 'createElement'), 'required');
  assert.equal(classifySteamGlobalExport('react', 'useState'), 'required');
  assert.equal(classifySteamGlobalExport('react-dom', 'createRoot'), 'required');
  assert.deepEqual(requiredSteamGlobalExports('react-dom'), ['createRoot']);
  const clientShim = renderSteamGlobalModule('react-dom/client', 'SP_REACTDOM');
  assert.match(clientShim, /export const createRoot\b/);
  assert.match(clientShim, /export const hydrateRoot\b/);
  const viteSource = readFileSync(new URL('../vite.config.ts', import.meta.url), 'utf8');
  assert.match(viteSource, /STEAM_GLOBAL_CONTRACT/);
});

test('the Vite plugin rejects unmapped React imports during build', () => {
  const plugin = steamExternalsPlugin();
  const resolveId = plugin.resolveId as unknown as (source: string) => unknown;
  for (const source of [
    'react/jsx-dev-runtime',
    'react/compiler-runtime',
    'react-dom/server',
    'react-dom/test-utils',
  ]) {
    assert.throws(
      () => resolveId.call({}, source),
      /is not mapped in STEAM_GLOBAL_CONTRACT/,
      source,
    );
  }
});

test('the Vite plugin maps every contract React package and nothing else is bundled', () => {
  const plugin = steamExternalsPlugin();
  const resolveId = plugin.resolveId as unknown as (source: string) => unknown;
  const load = plugin.load as unknown as (id: string) => unknown;
  for (const pkg of Object.keys(STEAM_GLOBAL_CONTRACT)) {
    const id = resolveId.call({}, pkg);
    assert.equal(id, `\0steam-global:${pkg}`);
    const shim = load.call({}, id);
    assert.equal(typeof shim, 'string');
    for (const name of Object.keys(STEAM_GLOBAL_CONTRACT[pkg]?.exports ?? {})) {
      assert.match(shim as string, new RegExp(`export const ${name}\\b`), `${pkg}#${name}`);
    }
  }
  assert.equal(resolveId.call({}, 'react-is'), null);
  assert.equal(resolveId.call({}, './local.ts'), null);
});

test('the production bundle assertion rejects npm React runtime modules and code markers', () => {
  assert.throws(
    () =>
      assertNoNpmReactBundle(['/repo/node_modules/react/cjs/react.production.js'], {
        'index.js': { type: 'chunk', code: 'export {};', modules: {} },
      }),
    /must externalize Steam React/,
  );
  assert.throws(
    () =>
      assertNoNpmReactBundle([], {
        'chunk.js': {
          type: 'chunk',
          modules: {
            '/repo/node_modules/.pnpm/react@19.3.1/node_modules/react-dom/index.js': {},
          },
          code: 'export {};',
        },
      }),
    /must externalize Steam React/,
  );
  assert.throws(
    () =>
      assertNoNpmReactBundle([], {
        'bootstrap.js': {
          type: 'chunk',
          modules: {},
          code: 'var x="__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE";',
        },
      }),
    /contains npm React runtime code/,
  );
  assert.doesNotThrow(() =>
    assertNoNpmReactBundle(['/repo/src/index.ts', '/repo/node_modules/react-is/index.js'], {
      'index.js': {
        type: 'chunk',
        modules: { '/repo/src/index.ts': {} },
        code: 'export const x = 1;',
      },
    }),
  );
});

test('validation fails closed on incomplete React, DOM or incoherent JSX globals', () => {
  const fragment = Symbol('fragment');
  const react = {
    Component: class {},
    createElement: () => ({}),
    useCallback: () => {},
    useEffect: () => {},
    useMemo: () => {},
    useRef: () => {},
    useState: () => {},
    Fragment: fragment,
  };
  const reactDom = { createRoot: () => {} };
  const jsx = { jsx: () => ({}), jsxs: () => ({}), Fragment: fragment };
  assert.equal(validateSteamGlobals({ react, reactDom, jsx }).ok, true);
  assert.equal(validateSteamGlobals({ react: {}, reactDom, jsx }).ok, false);
  assert.equal(validateSteamGlobals({ react, reactDom: {}, jsx }).ok, false);
  assert.equal(validateSteamGlobals({ react, reactDom, jsx: {} }).ok, false);
  assert.equal(
    validateSteamGlobals({ react, reactDom, jsx: { ...jsx, Fragment: Symbol('stale') } }).ok,
    false,
  );
  const hostile = {};
  Object.defineProperty(hostile, 'createElement', {
    get() {
      throw new Error('lazy');
    },
  });
  assert.equal(validateSteamGlobals({ react: hostile, reactDom, jsx }).ok, false);
});
