import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { boundedLogLines } from '../src/qam/diagnostics/logs.ts';

test('boundedLogLines keeps only the requested recent lines', () => {
  const input = ['one', 'two', 'three', 'four'].join('\n');
  assert.deepEqual(boundedLogLines(input, 2), ['three', 'four']);
  assert.deepEqual(boundedLogLines(input, 0), []);
});
