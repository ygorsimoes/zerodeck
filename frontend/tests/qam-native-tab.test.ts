import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  appendTab,
  createZeroDeckTab,
  hasTab,
  type NativeQamTab,
  removeTab,
} from '../src/qam/native/tab.ts';

function tab(): NativeQamTab {
  return createZeroDeckTab({});
}

test('appends exactly one tab and never duplicates by id', () => {
  const once = appendTab([{ id: 'perf' }], tab());
  const twice = appendTab(once, tab());
  assert.equal(twice.length, 2);
  assert.equal(twice.filter((item) => (item as { id?: string }).id === 'zerodeck-qam').length, 1);
  assert.equal(hasTab(twice, 'zerodeck-qam'), true);
});

test('removes only the ZeroDeck tab', () => {
  const tabs = [{ id: 'perf' }, { id: 'zerodeck-qam' }, { id: 'friends' }];
  assert.deepEqual(
    removeTab(tabs, 'zerodeck-qam').map((item) => (item as { id?: string }).id),
    ['perf', 'friends'],
  );
});

test('the native visibility setter drives useQuickAccessVisible', () => {
  const seen: boolean[] = [];
  const created = createZeroDeckTab({ onVisibility: (visible) => seen.push(visible) });
  created.qAMVisibilitySetter?.(true);
  created.qAMVisibilitySetter?.(false);
  assert.deepEqual(seen, [true, false]);
});

test('content is stable across renders', () => {
  const content = () => null;
  const first = createZeroDeckTab({ content });
  const second = createZeroDeckTab({ content });
  assert.equal(first.content, second.content);
});
