import assert from 'node:assert/strict';
import { existsSync, statSync } from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { BUILD_FROM_MAIN_COMMAND, DEV_RUN_URL, REPO_URL } from '../src/lib/install.ts';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

test('build-from-main command clones main and runs the checked-in dev-run script', () => {
  assert.match(BUILD_FROM_MAIN_COMMAND, new RegExp(`^git clone ${REPO_URL}$`, 'm'));
  assert.match(BUILD_FROM_MAIN_COMMAND, /^cd zerodeck$/m);
  assert.match(BUILD_FROM_MAIN_COMMAND, /^\.\/scripts\/dev-run\.sh$/m);
  assert.equal(BUILD_FROM_MAIN_COMMAND.includes('releases/'), false);
  assert.equal(DEV_RUN_URL, 'https://github.com/ygorsimoes/zerodeck/blob/main/scripts/dev-run.sh');

  const script = path.join(repoRoot, 'scripts/dev-run.sh');
  assert.ok(existsSync(script), 'scripts/dev-run.sh must exist');
  assert.ok((statSync(script).mode & 0o111) !== 0, 'scripts/dev-run.sh must be executable');
});
