import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { discoverNativeQamRenderer } from '../src/qam/native/discovery.ts';
import type { ModuleRegistry } from '../src/steam/registry.ts';

function registry(exports: unknown): ModuleRegistry {
  return { modules: () => [{ id: '1', exports }] };
}

test('discovers one QAM renderer without calling it', () => {
  let called = false;
  const renderer = () => {
    called = true;
    return null;
  };
  const found = discoverNativeQamRenderer(registry({ QuickAccessMenuBrowserView: renderer }));
  assert.equal(found?.candidate.key, 'QuickAccessMenuBrowserView');
  assert.equal(called, false);
});

test('returns undefined when the renderer is absent', () => {
  assert.equal(discoverNativeQamRenderer(registry({ other: () => null })), undefined);
});
