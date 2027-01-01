import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { exportSupportReport } from '../src/qam/diagnostics/export.ts';

test('support export drops tokens, auth URLs, private paths and free text', () => {
  const report = exportSupportReport({
    version: '0.1.7',
    build_id: 'dev',
    cef: 'active',
    qam: 'native/prepared',
    admin_authorization: 'cli-only',
    plugin_failures: 2,
    token: 'secret',
    url: 'http://127.0.0.1:1337/?auth=secret',
    path: '/home/deck/private',
    text: 'private chat',
  });
  const serialized = JSON.stringify(report);
  assert.equal(serialized.includes('secret'), false);
  assert.equal(serialized.includes('/home/deck/private'), false);
  assert.equal(serialized.includes('private chat'), false);
  assert.equal(report.version, '0.1.7');
  assert.equal(report.plugin_failures, 2);
  assert.deepEqual(report.redactions, ['token', 'url', 'path']);
});
