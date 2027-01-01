import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import {
  absoluteOrigin,
  type CefInjectionInfo,
  reportBootstrap,
  resetReportState,
} from '../src/cef-report.ts';

const injection: CefInjectionInfo = {
  instance: 'instance-a',
  context: 'ctx-1',
  attempt: 'attempt-1',
};

interface Call {
  url: string;
  init?: RequestInit;
}

function fakeFetch(token = 'token-1', status = 200) {
  const calls: Call[] = [];
  const fetchImpl = (async (url: string, init?: RequestInit) => {
    calls.push({ url, init });
    if (url.endsWith('/auth/token')) {
      return new Response(token, { status: 200 });
    }
    return new Response('{"accepted":true}', { status });
  }) as unknown as typeof fetch;
  return { calls, fetchImpl };
}

test('derives the daemon origin only from an absolute base', () => {
  assert.equal(absoluteOrigin('http://127.0.0.1:1337/frontend/'), 'http://127.0.0.1:1337');
  assert.equal(absoluteOrigin('/frontend/'), null);
  assert.equal(absoluteOrigin('file:///frontend/'), null);
});

test('reports the runtime bound to the current injection attempt', async () => {
  resetReportState();
  const { calls, fetchImpl } = fakeFetch();

  const accepted = await reportBootstrap(
    'http://127.0.0.1:1337/frontend/',
    injection,
    { outcome: 'incompatible', strategy: 'esm', reason: 'no React' },
    { fetch: fetchImpl },
  );

  assert.equal(accepted, true);
  assert.equal(calls.length, 2);
  assert.equal(calls[0]?.url, 'http://127.0.0.1:1337/auth/token');
  const report = calls[1];
  assert.equal(report?.url, 'http://127.0.0.1:1337/cef/bootstrap');
  assert.equal(report?.init?.method, 'POST');
  assert.deepEqual(report?.init?.headers, {
    'content-type': 'application/json',
    'X-Decky-Auth': 'token-1',
  });
  assert.deepEqual(JSON.parse(String(report?.init?.body)), {
    instance: 'instance-a',
    context: 'ctx-1',
    attempt: 'attempt-1',
    outcome: 'incompatible',
    strategy: 'esm',
    reason: 'no React',
  });
});

test('a duplicate report for the same attempt is sent once', async () => {
  resetReportState();
  const { calls, fetchImpl } = fakeFetch();
  const send = () =>
    reportBootstrap(
      'http://127.0.0.1:1337/frontend/',
      injection,
      { outcome: 'ready', strategy: 'globals' },
      { fetch: fetchImpl },
    );

  assert.equal(await send(), true);
  assert.equal(await send(), false);
  assert.equal(calls.length, 2);
});

test('a failed report is retried on the next call', async () => {
  resetReportState();
  const first = fakeFetch('token', 500);
  const second = fakeFetch();
  const args = [
    'http://127.0.0.1:1337/frontend/',
    injection,
    { outcome: 'ready', strategy: 'webpack' },
  ] as const;

  assert.equal(await reportBootstrap(...args, { fetch: first.fetchImpl }), false);
  assert.equal(await reportBootstrap(...args, { fetch: second.fetchImpl }), true);
  assert.equal(second.calls.length, 2);
});

test('a page without a daemon attempt never reports', async () => {
  resetReportState();
  const { calls, fetchImpl } = fakeFetch();
  const accepted = await reportBootstrap(
    'http://127.0.0.1:1337/frontend/',
    { instance: 'instance-a' },
    { outcome: 'ready', strategy: 'globals' },
    { fetch: fetchImpl },
  );

  assert.equal(accepted, false);
  assert.equal(calls.length, 0);
});

test('a relative base never guesses the daemon origin', async () => {
  resetReportState();
  const { calls, fetchImpl } = fakeFetch();
  const accepted = await reportBootstrap(
    '/frontend/',
    injection,
    { outcome: 'ready', strategy: 'globals' },
    { fetch: fetchImpl },
  );

  assert.equal(accepted, false);
  assert.equal(calls.length, 0);
});

test('a transport failure returns false and is reported once', async () => {
  resetReportState();
  const errors: unknown[] = [];
  const fetchImpl = (async () => {
    throw new Error('offline');
  }) as unknown as typeof fetch;

  const accepted = await reportBootstrap(
    'http://127.0.0.1:1337/frontend/',
    injection,
    { outcome: 'failed', strategy: 'unknown', reason: 'no runtime' },
    { fetch: fetchImpl, onError: (error) => errors.push(error) },
  );

  assert.equal(accepted, false);
  assert.equal(errors.length, 1);
});
