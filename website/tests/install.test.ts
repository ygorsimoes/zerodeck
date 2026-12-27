import assert from 'node:assert/strict';
import { existsSync, statSync } from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { BUILD_FROM_MAIN_COMMAND, DEV_SCRIPT_URL, REPO_URL } from '../src/lib/install.ts';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

test('build-from-main command clones main and runs the checked-in dev script', () => {
  assert.match(BUILD_FROM_MAIN_COMMAND, new RegExp(`^git clone ${REPO_URL}$`, 'm'));
  assert.match(BUILD_FROM_MAIN_COMMAND, /^cd zerodeck$/m);
  assert.match(BUILD_FROM_MAIN_COMMAND, /^\.\/scripts\/dev\.sh$/m);
  assert.equal(BUILD_FROM_MAIN_COMMAND.includes('releases/'), false);
  assert.equal(DEV_SCRIPT_URL, 'https://github.com/ygorsimoes/zerodeck/blob/main/scripts/dev.sh');

  const script = path.join(repoRoot, 'scripts/dev.sh');
  assert.ok(existsSync(script), 'scripts/dev.sh must exist');
  assert.ok((statSync(script).mode & 0o111) !== 0, 'scripts/dev.sh must be executable');
});
