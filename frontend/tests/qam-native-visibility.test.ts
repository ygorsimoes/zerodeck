import assert from 'node:assert/strict';
import test from 'node:test';

import { createZeroDeckTab } from '../src/qam/native/tab.ts';
import { reportVisibility } from '../src/qam/native/visibility.ts';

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
