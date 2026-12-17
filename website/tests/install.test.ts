import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildInstallCommand } from '../src/lib/install.ts';

test('builds stable and beta commands', () => {
  assert.match(buildInstallCommand('stable', '', '', false) ?? '', /\| bash$/);
  assert.match(buildInstallCommand('beta', '', '', false) ?? '', /--beta$/);
});

test('validates PR numbers and versions', () => {
  assert.equal(buildInstallCommand('preview', '0', '', false), null);
  assert.equal(buildInstallCommand('preview', '12x', '', false), null);
  assert.match(buildInstallCommand('preview', '123', '', true) ?? '', /--pr 123 --full$/);
  assert.equal(buildInstallCommand('version', '', 'main', false), null);
  assert.match(buildInstallCommand('version', '', 'v0.1.9', false) ?? '', /--version v0\.1\.9$/);
});
