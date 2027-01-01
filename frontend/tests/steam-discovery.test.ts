import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { findComponent } from '../src/steam/discovery.ts';
import type { ModuleRegistry } from '../src/steam/registry.ts';

function registry(modules: Array<{ id: string; exports: unknown }>): ModuleRegistry {
  return { modules: () => modules };
}

test('finds one QAM renderer by exact export name', () => {
  const renderer = () => null;
  const candidate = findComponent(
    registry([{ id: '1', exports: { QuickAccessMenuBrowserView: renderer } }]),
    {
      exports: ['QuickAccessMenuBrowserView'],
    },
  );
  assert.equal(candidate?.key, 'QuickAccessMenuBrowserView');
  assert.equal(candidate?.confidence, 'high');
  assert.equal(candidate?.descriptor.writable, true);
});

test('an ambiguous match is rejected instead of guessing', () => {
  const first = () => null;
  const second = () => null;
  const candidate = findComponent(
    registry([
      { id: '1', exports: { QuickAccessMenuBrowserView: first } },
      { id: '2', exports: { QuickAccessMenuBrowserView: second } },
    ]),
    { exports: ['QuickAccessMenuBrowserView'] },
  );
  assert.equal(candidate, undefined);
});

test('a missing renderer is reported as no candidate', () => {
  assert.equal(
    findComponent(registry([{ id: '1', exports: { other: () => null } }]), {
      exports: ['QuickAccessMenuBrowserView'],
    }),
    undefined,
  );
});
