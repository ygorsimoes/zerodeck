#!/usr/bin/env node
// Exercise the packaged runtime image end to end against a fixture plugin.
//
//   node runtime-smoke.mjs <base-url> <expected-build-id> [ok|fail]
//
// Requires the compose `zerodeckd` service to be running with a fixture plugin already installed in
// its home (the daemon discovers plugins at startup). `ok` expects the fixture plugin's `echo`
// method to answer over the authenticated WebSocket route the frontend uses; `fail` expects the
// plugin's intentional exception to reach the caller, proving the check is not vacuous.
import { randomUUID } from 'node:crypto';

const [baseArg, expectedBuild, mode = 'ok'] = process.argv.slice(2);
if (!baseArg || !expectedBuild) {
  console.error('usage: runtime-smoke.mjs <base-url> <build-id> [ok|fail]');
  process.exit(2);
}
if (mode !== 'ok' && mode !== 'fail') {
  console.error('mode must be ok or fail');
  process.exit(2);
}

const base = baseArg.replace(/\/$/, '');
const deadline = Date.now() + 60_000;

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function json(path, headers = {}) {
  const response = await fetch(`${base}${path}`, {
    headers,
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) {
    throw new Error(`${path} answered HTTP ${response.status}`);
  }
  return response;
}

while (true) {
  try {
    const response = await fetch(`${base}/healthz`, { signal: AbortSignal.timeout(2_000) });
    if (response.ok) break;
  } catch {
    // The container may still be starting.
  }
  if (Date.now() > deadline) {
    throw new Error(`${base}/healthz did not answer`);
  }
  await sleep(500);
}

const token = (await (await json('/auth/token')).text()).trim();
if (!token) throw new Error('/auth/token returned an empty token');
const auth = { 'X-Decky-Auth': token };

const ready = await (await json('/readyz', auth)).json();
if (ready.build_id !== expectedBuild) {
  throw new Error(`/readyz reports build '${ready.build_id}', expected '${expectedBuild}'`);
}
if (ready.python_host_ready !== true) {
  throw new Error('the packaged Python host is not importable');
}

for (const asset of ['index.js', 'bootstrap.js', 'fallback.js']) {
  const body = await (await json(`/frontend/${asset}`)).text();
  if (body.length < 100) {
    throw new Error(`packaged frontend/${asset} is empty (${body.length} bytes)`);
  }
}

/** One CALL over a fresh `/ws` connection, retried until the daemon has a worker ready. */
async function callPlugin() {
  const socketUrl =
    `${base.replace(/^http/, 'ws')}/ws?auth=${encodeURIComponent(token)}` +
    `&session=${encodeURIComponent(`smoke-${randomUUID()}`)}`;

  return new Promise((resolve, reject) => {
    const ws = new WebSocket(socketUrl);
    let settled = false;
    const timeout = setTimeout(() => finish(new Error('the plugin RPC never answered')), 15_000);

    function finish(error, value) {
      if (settled) return;
      settled = true;
      clearTimeout(timeout);
      try {
        ws.close();
      } catch {
        // Closing a socket that already failed must not hide the result.
      }
      if (error) reject(error);
      else resolve(value);
    }

    ws.addEventListener('open', () => {
      ws.send(JSON.stringify({ type: 4, messages: [] }));
      ws.send(
        JSON.stringify({
          type: 0,
          id: 1,
          route: 'loader/call_plugin_method',
          args: ['CI Echo', 'echo', 'hello'],
        }),
      );
    });
    ws.addEventListener('message', (event) => {
      if (typeof event.data !== 'string') return;
      const frame = JSON.parse(event.data);
      if (frame.type === 1 && frame.id === 1) finish(undefined, { ok: true, value: frame.result });
      else if (frame.type === 2 && frame.id === 1) finish(new Error('the daemon discarded the call'));
      // An ERROR frame is the expected answer for the failing fixture, so resolve it and let the
      // caller decide; only transport problems reject and retry.
      else if (frame.type === -1 && frame.id === 1) {
        finish(undefined, { ok: false, error: frame.error ?? {} });
      }
    });
    ws.addEventListener('error', () => finish(new Error('the WebSocket connection failed')));
    ws.addEventListener('close', () => finish(new Error('the WebSocket closed before the reply')));
  });
}

let result;
while (true) {
  try {
    result = await callPlugin();
    break;
  } catch (error) {
    if (Date.now() > deadline) throw error;
    await sleep(500);
  }
}

if (mode === 'ok') {
  if (!result.ok || result.value?.value !== 'hello') {
    throw new Error(`healthy fixture RPC failed: ${JSON.stringify(result)}`);
  }
  console.log('runtime smoke passed: packaged daemon served the frontend and called the Python worker over WebSocket');
} else {
  // A dead or unstarted worker is discarded and retried above, so reaching here means the worker
  // answered. Require its own exception, not just any failure.
  const detail = `${result.error?.name}: ${result.error?.error}`;
  if (result.ok || !String(result.error?.error ?? '').includes('intentional failure')) {
    throw new Error(`the failing fixture did not report its intentional error: ${detail}`);
  }
  console.log(`runtime smoke rejected the failing fixture with its intentional error (${detail})`);
}
