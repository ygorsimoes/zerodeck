import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { buildCdpRequest, type ProbeSocket, runProbe } from '../scripts/qam-probe.ts';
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

test('buildCdpRequest uses Runtime.evaluate with returnByValue', () => {
  const request = buildCdpRequest('1 + 1');
  assert.equal(request.method, 'Runtime.evaluate');
  assert.equal(request.params.expression, '1 + 1');
  assert.equal(request.params.returnByValue, true);
  assert.equal(request.params.awaitPromise, true);
});

test('runProbe skips targets without a websocket debugger url', async () => {
  const sockets: ProbeSocket[] = [];
  const report = await runProbe({
    host: '127.0.0.1',
    port: 8080,
    mode: 'passive',
    fetch: (async () =>
      ({
        ok: true,
        status: 200,
        json: async () => [
          {
            id: '1',
            title: 'SharedJSContext',
            url: 'https://steamloopback.host/index.html',
            webSocketDebuggerUrl: 'ws://127.0.0.1:8080/devtools/page/1',
          },
          {
            id: '2',
            title: 'Store',
            url: 'https://store.steampowered.com/',
          },
        ],
      }) as Response) as typeof fetch,
    connect: (url) => {
      assert.equal(url, 'ws://127.0.0.1:8080/devtools/page/1');
      const socket: ProbeSocket = {
        sent: [],
        onmessage: null,
        onerror: null,
        close: () => {},
        send(data) {
          socket.sent?.push(data);
          const request = JSON.parse(data) as { id: number };
          queueMicrotask(() => {
            socket.onmessage?.({
              data: JSON.stringify({
                id: request.id,
                result: {
                  result: {
                    value: {
                      title: 'SharedJSContext',
                      steam: { react: '19.3.1' },
                      globals: { SP_REACT: true },
                      scripts: [],
                      qam: { classes: ['Panel'], ids: [], tabs: { keys: [] } },
                      react: { roots: [], fibers: [] },
                      modules: { candidates: [] },
                    },
                  },
                },
              }),
            });
          });
        },
      };
      sockets.push(socket);
      return socket;
    },
  });

  assert.deepEqual(
    report.targets.map((target) => target.kind),
    ['gamepadui'],
  );
  assert.equal(report.steam.react, '19.3.1');
  assert.equal(sockets.length, 1);
});

test('runProbe rejects a non-loopback host before any request', async () => {
  let called = false;
  await assert.rejects(
    runProbe({
      host: '10.0.0.5',
      port: 8080,
      mode: 'passive',
      fetch: (async () => {
        called = true;
        return {} as Response;
      }) as typeof fetch,
    }),
    /loopback/,
  );
  assert.equal(called, false);
});
