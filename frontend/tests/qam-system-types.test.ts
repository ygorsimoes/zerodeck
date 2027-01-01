import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  isAdminAction,
  isAdminAuthorization,
  isAdminPhase,
  isReleaseTarget,
} from '../src/qam/system/types.ts';
import {
  parseAuthResponse,
  QAM_ADMIN_V1,
  QAM_STATUS_V2,
  supportsCapability,
} from '../src/wsrouter.ts';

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

test('QAM capabilities are negotiated from the auth header', () => {
  const info = parseAuthResponse('token', 'full-sync-at-most-once,qam-status-v2,qam-admin-v1');
  assert.equal(supportsCapability(info, QAM_STATUS_V2), true);
  assert.equal(supportsCapability(info, QAM_ADMIN_V1), true);
  assert.equal(supportsCapability(info, 'qam-unknown'), false);
});
