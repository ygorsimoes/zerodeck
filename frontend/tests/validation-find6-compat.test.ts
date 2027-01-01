import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

import {
  createLoaderApi,
  type RouterHook,
  type RouterLike,
  UnsupportedFeatureError,
} from '../src/decky/api.ts';
import { DFL, isKnownDflExport } from '../src/decky/dfl.ts';

class FakeRouter implements RouterLike {
  async call<Args extends unknown[] = [], Return = unknown>(
    _route: string,
    ..._args: Args
  ): Promise<Return> {
    return undefined as Return;
  }

  addEventListener(): unknown {
    return undefined;
  }

  removeEventListener(): void {}
}

const options = {
  origin: 'http://127.0.0.1:1337',
  getToken: () => 'tok',
};

function createHook(): RouterHook {
  return createLoaderApi(new FakeRouter(), 'ValidationPlugin', options).api.routerHook;
}

test('DFL stubs are not classified as implemented known exports', () => {
  const stubs = [
    'findModule',
    'findModuleByExport',
    'findModuleExport',
    'findModuleChild',
    'findAllModules',
    'findScope',
    'findVar',
    'createModuleMapping',
    'createScopeMapping',
    'createVarMapping',
  ];
  const misclassified = stubs.filter((name) => isKnownDflExport(name));
  assert.deepEqual(
    misclassified,
    [],
    `stub finders classified as implemented DFL exports: ${misclassified.join(', ')}`,
  );
  assert.equal(typeof DFL.findModuleByExport, 'function');
  const findModuleByExport = DFL.findModuleByExport as (name: string) => unknown;
  const findAllModules = DFL.findAllModules as () => unknown[];
  assert.equal(findModuleByExport('AnySteamModule'), undefined);
  assert.deepEqual(findAllModules(), []);
});

test('unimplemented DFL module and scope finders do not return Steam symbols', () => {
  const finders = [
    ['findModuleByExport', ['Router']],
    ['findScope', ['Router']],
    ['findModuleChild', [() => true]],
    ['findModuleExport', [() => true]],
    ['findVar', ['foo']],
  ] as const;
  const empty: string[] = [];
  for (const [name, args] of finders) {
    const fn = DFL[name] as (...values: unknown[]) => unknown;
    const value = fn(...args);
    if (value === undefined) empty.push(name);
  }
  assert.deepEqual(
    empty,
    [],
    `DFL finders returned undefined for Steam symbols: ${empty.join(', ')}`,
  );
});

test('routerHook registrations are applied or rejected instead of silently discarded', () => {
  const hook = createHook();
  const untouched = new Proxy(
    {},
    {
      get(_target, property) {
        throw new Error(`routerHook touched unexpected global property ${String(property)}`);
      },
    },
  );
  const scope = globalThis as Record<string, unknown>;
  scope.__zeroDeckRouterProbe = untouched;
  const before = Object.getOwnPropertyNames(globalThis).sort().join('\n');
  let rejected = false;
  try {
    hook.addRoute('/zerodeck-validation', (() => null) as never);
    hook.addPatch('/zerodeck-validation', { probe: true });
    hook.addGlobalComponent('ZeroDeckValidation', (() => null) as never);
  } catch (error: unknown) {
    if (error instanceof UnsupportedFeatureError) {
      rejected = true;
    } else {
      throw error;
    }
  }
  const after = Object.getOwnPropertyNames(globalThis).sort().join('\n');
  try {
    assert.ok(
      rejected || before !== after,
      'addRoute/addPatch/addGlobalComponent returned normally without throwing ' +
        'UnsupportedFeatureError or installing an observable router integration',
    );
  } finally {
    delete scope.__zeroDeckRouterProbe;
  }
  assert.equal(scope.__zeroDeckRouterProbe, undefined);
});

test('documentation matches the CI configuration for the packaged Playwright suite', () => {
  const qaDoc = readFileSync(new URL('../../docs/architecture/qam-qa.md', import.meta.url), 'utf8');
  const ci = readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8');
  const justfile = readFileSync(new URL('../../justfile', import.meta.url), 'utf8');
  const specDir = new URL('../e2e/specs/', import.meta.url);
  const specs = readdirSync(specDir).filter((name) => name.endsWith('.spec.ts'));
  const testCount = specs.reduce((count, name) => {
    const source = readFileSync(new URL(name, specDir), 'utf8');
    return count + (source.match(/\btest\(/g)?.length ?? 0);
  }, 0);

  assert.equal(
    testCount,
    13,
    `expected the packaged Playwright suite to contain 13 tests in 4 files`,
  );
  const docsSayManualAndNotRequiredCi =
    /Run the packaged Playwright suite manually/.test(qaDoc) &&
    /not part of the required CI checks/.test(qaDoc);
  const ciRunsPlaywright =
    /ZERODECK_RUNTIME_BROWSER:\s*"1"/.test(ci) &&
    /ZERODECK_RUNTIME_PLAYWRIGHT:\s*"1"/.test(ci) &&
    /just check-runtime/.test(ci) &&
    /ZERODECK_RUNTIME_PLAYWRIGHT:-0\}" == "1"/.test(justfile) &&
    /playwright test/.test(justfile);
  assert.ok(
    !(docsSayManualAndNotRequiredCi && ciRunsPlaywright),
    `qam-qa.md says the Playwright suite is manual and not part of required CI, but the ` +
      `required docker job sets ZERODECK_RUNTIME_PLAYWRIGHT=1 and justfile runs playwright ` +
      `test (${testCount} tests in ${specs.length} spec files)`,
  );
});
