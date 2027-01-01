import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { discoverNativeQamRenderer } from '../src/qam/native/discovery.ts';
import { createEsmRegistry, createWebpackRegistry } from '../src/steam/registry.ts';

const LIMIT = 5_000;

test('the Webpack registry stops after the module cap, not after the export cap', () => {
  const cache: Record<string, { exports?: unknown }> = {};
  for (let index = 0; index < LIMIT; index += 1) cache[`empty-${index}`] = {};
  cache['late-export'] = { exports: { renderer: () => null } };
  const chunks: unknown[] = [];
  chunks.push = ((entry: unknown[]) => {
    const callback = entry[2] as (require: { c: Record<string, { exports?: unknown }> }) => void;
    callback({ c: cache });
    return chunks.length;
  }) as typeof chunks.push;
  const registry = createWebpackRegistry({ webpackChunksteamui: chunks });
  assert.ok(registry);
  assert.deepEqual(registry.modules(), []);
});

test('the ESM registry stops after the module cap', () => {
  const modules: Array<{ id: string; exports?: unknown }> = Array.from(
    { length: LIMIT },
    (_, index) => ({ id: `empty-${index}` }),
  );
  modules.push({ id: 'late-export', exports: { renderer: () => null } });
  const registry = createEsmRegistry({ __steamEsm: { modules } });
  assert.ok(registry);
  assert.deepEqual(registry.modules(), []);
});

test('hidden cache resolves one memoized browser view without assuming export names', () => {
  const view = { $$typeof: Symbol.for('react.memo'), type: () => 'QuickAccessMenuBrowserView' };
  const exports = Object.defineProperty({}, 'minified', { enumerable: true, get: () => view });
  const require = Object.assign(
    (id: string) => {
      assert.equal(id, 'qam');
      return exports;
    },
    { m: { qam: () => 'QuickAccessMenuBrowserView', other: () => 'QuickAccessMenu' } },
  );
  const chunks: unknown[] = [];
  chunks.push = (chunk) => {
    (chunk as [unknown, unknown, (r: unknown) => void])[2](require);
    return 1;
  };
  const registry = createWebpackRegistry({ webpackChunksteamui: chunks });
  assert.ok(registry);
  const renderer = discoverNativeQamRenderer(registry);
  assert.equal(renderer?.candidate.owner, view);
  assert.equal(renderer?.candidate.key, 'type');
});
