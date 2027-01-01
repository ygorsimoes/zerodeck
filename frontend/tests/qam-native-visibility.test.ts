import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { createZeroDeckTab } from '../src/qam/native/tab.ts';
import { reportVisibility } from '../src/qam/native/visibility.ts';
import { createQamVisibilityStore } from '../src/qam/native/visibility-store.ts';

test('reportVisibility calls the tab setter and the callback once', () => {
  const seen: boolean[] = [];
  const tab = createZeroDeckTab({ onVisibility: (visible) => seen.push(visible) });
  reportVisibility(tab, true);
  reportVisibility(tab, false);
  assert.deepEqual(seen, [true, false]);
});

test('a tab without a setter is harmless', () => {
  const tab = createZeroDeckTab({});
  assert.doesNotThrow(() => reportVisibility(tab, true));
});

test('the visibility store publishes only real changes', () => {
  const store = createQamVisibilityStore();
  const seen: boolean[] = [];
  const unsubscribe = store.subscribe((visible) => seen.push(visible));
  assert.equal(store.get(), null);
  store.set(true);
  store.set(false);
  store.set(false);
  assert.deepEqual(seen, [true, false]);
  assert.equal(store.get(), false);
  unsubscribe();
  store.set(true);
  assert.deepEqual(seen, [true, false]);
});
