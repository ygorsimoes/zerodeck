import assert from 'node:assert/strict';
import test from 'node:test';

import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { extractAuthorizationCommand } = await import('../src/qam/app.ts');

test('extracts the executable command from the daemon authorization error', () => {
  const error = new Error(
    'Backend AdminAuthorizationRequired: administrative authorization is required: sudo /home/.zerodeck/bin/zerodeckctl admin authorize --plan 11111111-1111-1111-1111-111111111111 --root /home/.zerodeck',
  );
  assert.equal(
    extractAuthorizationCommand(error),
    'sudo /home/.zerodeck/bin/zerodeckctl admin authorize --plan 11111111-1111-1111-1111-111111111111 --root /home/.zerodeck',
  );
});

test('ignores errors without the authorization marker', () => {
  assert.equal(extractAuthorizationCommand(new Error('something else')), null);
  assert.equal(extractAuthorizationCommand('not an error'), null);
});
