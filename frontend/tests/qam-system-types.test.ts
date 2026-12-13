import assert from 'node:assert/strict';
import test from 'node:test';

import {
  isAdminAction,
  isAdminAuthorization,
  isAdminPhase,
  isReleaseTarget,
} from '../src/qam/system/types.ts';

test('admin action types are the closed set the daemon accepts', () => {
  assert.equal(isAdminAction({ kind: 'upgrade', channel: 'stable' }), true);
  assert.equal(isAdminAction({ kind: 'exec', command: 'rm -rf /' }), false);
  assert.equal(
    isAdminAction({ kind: 'switch', target: { kind: 'preview', pr: 123, full: true } }),
    true,
  );
});

test('release targets reject unknown kinds and invalid previews', () => {
  assert.equal(isReleaseTarget({ kind: 'stable' }), true);
  assert.equal(isReleaseTarget({ kind: 'exact_version', version: 'v0.1.8' }), true);
  assert.equal(isReleaseTarget({ kind: 'preview', pr: 0, full: false }), false);
  assert.equal(isReleaseTarget({ kind: 'url', url: 'https://evil.example' }), false);
});

test('authorization and phase are closed string unions', () => {
  assert.equal(isAdminAuthorization('polkit'), true);
  assert.equal(isAdminAuthorization('cli-only'), true);
  assert.equal(isAdminAuthorization('unavailable'), true);
  assert.equal(isAdminAuthorization('sudo'), false);
  assert.equal(isAdminPhase('applying'), true);
  assert.equal(isAdminPhase('downloading'), true);
  assert.equal(isAdminPhase('running'), false);
});
