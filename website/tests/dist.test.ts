import assert from 'node:assert/strict';
import { test } from 'node:test';
import { collectDistIssues } from '../scripts/check-dist.mjs';

test('exported HTML internal links and assets resolve under /zerodeck', () => {
  const issues = collectDistIssues();
  assert.deepEqual(issues, []);
});
