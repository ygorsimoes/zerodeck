import assert from 'node:assert/strict';
import test from 'node:test';

import {
  classifyTarget,
  PROBE_SCHEMA_VERSION,
  sanitizeProbeReport,
} from '../src/qam/probe/schema.ts';

test('classifyTarget marks GamepadUI, QuickAccess and other targets', () => {
  assert.equal(
    classifyTarget({ title: 'SharedJSContext', url: 'https://steamloopback.host/index.html' }),
    'gamepadui',
  );
  assert.equal(
    classifyTarget({ title: 'QuickAccess_uid2', url: 'about:blank?browserviewpopup=1' }),
    'quick_access',
  );
  assert.equal(
    classifyTarget({ title: 'Steam Big Picture Mode', url: 'about:blank?createflags=1' }),
    'big_picture',
  );
  assert.equal(classifyTarget({ title: 'Store', url: 'https://store.steampowered.com/' }), 'other');
});

test('sanitizeProbeReport keeps only allowlisted fields and drops free text', () => {
  const report = sanitizeProbeReport({
    schema: PROBE_SCHEMA_VERSION,
    mode: 'passive',
    steam: { build: '1791918634', channel: 'stable', react: '19.3.1' },
    targets: [
      {
        title: 'x',
        url: 'https://steamloopback.host/index.html?auth=secret',
        kind: 'gamepadui',
      },
    ],
    globals: { token: 'secret', DeckyPluginLoader: true, SP_REACT: true },
    qam: { text: 'private chat text', classes: ['Panel'] },
    injected: { anything: 'not allowlisted' },
  });
  assert.equal(JSON.stringify(report).includes('secret'), false);
  assert.equal(JSON.stringify(report).includes('private chat text'), false);
  assert.equal(JSON.stringify(report).includes('not allowlisted'), false);
  assert.equal(report.targets[0]?.url, 'https://steamloopback.host/index.html');
  assert.equal(report.steam.react, '19.3.1');
  assert.equal(report.globals.DeckyPluginLoader, true);
  assert.equal(report.globals.SP_REACT, true);
});

test('sanitizeProbeReport enforces a global output budget', () => {
  const report = sanitizeProbeReport({
    schema: PROBE_SCHEMA_VERSION,
    mode: 'passive',
    targets: Array.from({ length: 10_000 }, () => ({
      title: 'x'.repeat(10_000),
      url: 'x',
      kind: 'other',
    })),
  });
  assert.ok(JSON.stringify(report).length <= 256 * 1024);
  assert.equal(report.truncated, true);
});

test('sanitizeProbeReport rejects an unknown schema', () => {
  assert.throws(() => sanitizeProbeReport({ schema: 2 }), /schema/);
});
