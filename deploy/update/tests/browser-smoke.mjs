#!/usr/bin/env node
// Browser E2E against a running daemon: loads the packaged frontend in headless Chrome, opens the
// panel, opens the `CI Echo UI` fixture and asserts that its backend call rendered.
//
//   node browser-smoke.mjs <base-url> [chrome-path]
//
// The daemon must serve the production bundle plus `harness.js` and `e2e.html` (see the
// `browser-smoke` just recipe). Exits 77 when no Chrome/Chromium is available, matching the VM
// harness convention for optional host tools.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const base = (process.argv[2] ?? '').replace(/\/$/, '');
if (!base) {
  console.error('usage: browser-smoke.mjs <base-url> [chrome-path]');
  process.exit(2);
}

const CHROME_CANDIDATES = [
  process.argv[3],
  process.env.CHROME_PATH,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/usr/bin/google-chrome',
  '/usr/bin/google-chrome-stable',
  '/usr/bin/chromium',
  '/usr/bin/chromium-browser',
].filter((value) => typeof value === 'string' && value.length > 0);

const chrome = CHROME_CANDIDATES.find((candidate) => existsSync(candidate));
if (!chrome) {
  if (process.env.ZERODECK_BROWSER_REQUIRED === '1') {
    console.error('error: no Chrome/Chromium found; the required browser gate cannot run');
    process.exit(1);
  }
  console.log('skipped: no Chrome/Chromium found (set CHROME_PATH)');
  process.exit(77);
}

const profile = mkdtempSync(join(tmpdir(), 'zerodeck-e2e-'));
const pageUrl = `${base}/frontend/e2e.html`;
const chromeProcess = spawn(
  chrome,
  [
    '--headless=new',
    '--remote-debugging-port=0',
    '--user-data-dir=' + profile,
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-gpu',
    '--disable-dev-shm-usage',
    '--disable-extensions',
    pageUrl,
  ],
  { stdio: ['ignore', 'ignore', 'pipe'] },
);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const deadline = Date.now() + 60_000;
let socket;

async function stopChrome() {
  try {
    socket?.close();
  } catch {
    // Closing a socket that never opened must not hide the test result.
  }
  chromeProcess.kill('SIGTERM');
  await Promise.race([
    new Promise((resolve) => chromeProcess.once('exit', resolve)),
    sleep(2_000),
  ]);
  try {
    rmSync(profile, { recursive: true, force: true });
  } catch {
    // Chrome may still be flushing its profile; a leftover temp directory is not a test failure.
  }
}

try {
  let stderr = '';
  const port = await new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`Chrome did not expose a debugger port:\n${stderr}`)),
      30_000,
    );
    chromeProcess.stderr.setEncoding('utf8');
    chromeProcess.stderr.on('data', (chunk) => {
      stderr += chunk;
      const match = stderr.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)\//);
      if (match) {
        clearTimeout(timer);
        resolve(Number(match[1]));
      }
    });
    chromeProcess.on('exit', (code) => {
      clearTimeout(timer);
      reject(new Error(`Chrome exited with ${code}:\n${stderr}`));
    });
  });

  let page;
  while (!page) {
    if (Date.now() > deadline) throw new Error('the E2E page never appeared in Chrome');
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      page = targets.find(
        (target) => target.type === 'page' && String(target.url).startsWith(pageUrl),
      );
    } catch {
      // The debugger endpoint may still be starting.
    }
    if (!page) await sleep(200);
  }

  socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', () => reject(new Error('CDP socket failed')), { once: true });
  });

  let nextId = 1;
  const pending = new Map();
  const consoleLines = [];
  socket.addEventListener('message', (event) => {
    const frame = JSON.parse(String(event.data));
    if (frame.method === 'Runtime.consoleAPICalled') {
      const values = (frame.params.args || [])
        .map((argument) => argument.value ?? argument.description ?? '')
        .join(' ');
      consoleLines.push(`console.${frame.params.type}: ${values}`);
      return;
    }
    if (frame.method === 'Log.entryAdded') {
      consoleLines.push(`log.${frame.params.entry.level}: ${frame.params.entry.text}`);
      return;
    }
    if (typeof frame.id !== 'number') return;
    const waiter = pending.get(frame.id);
    if (!waiter) return;
    pending.delete(frame.id);
    if (frame.error) waiter.reject(new Error(JSON.stringify(frame.error)));
    else waiter.resolve(frame.result);
  });

  function send(method, params = {}) {
    const id = nextId++;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async function evaluate(expression) {
    const outcome = await send('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (outcome.exceptionDetails) {
      throw new Error(`page evaluation failed: ${JSON.stringify(outcome.exceptionDetails)}`);
    }
    return outcome.result?.value;
  }

  async function waitFor(expression, description) {
    const stop = Date.now() + 45_000;
    while (Date.now() < stop) {
      if (await evaluate(expression)) return;
      await sleep(200);
    }
    const text = await evaluate(`document.body?.innerText?.slice(0, 3000) || ''`).catch(
      () => '',
    );
    throw new Error(
      `timed out waiting for ${description}; page text: ${text}; browser log: ${consoleLines
        .slice(-15)
        .join(' | ')}`,
    );
  }

  await send('Runtime.enable');
  await send('Log.enable');
  await waitFor(
    `document.readyState === 'complete' && !!document.querySelector('[data-testid="zerodeck-qam-toggle"]')`,
    'the ZeroDeck toggle',
  );

  await evaluate(`document.querySelector('[data-testid="zerodeck-qam-toggle"]').click()`);
  await waitFor(
    `!!document.querySelector('[data-testid="zerodeck-qam-panel"]')`,
    'the ZeroDeck panel',
  );

  await waitFor(
    `!![...document.querySelectorAll('[data-testid="zerodeck-plugin-list"] button')]
       .find((button) => (button.getAttribute('aria-label') || '').includes('CI Echo UI'))`,
    'the CI Echo UI plugin row',
  );
  await evaluate(
    `[...document.querySelectorAll('[data-testid="zerodeck-plugin-list"] button')]
       .find((button) => (button.getAttribute('aria-label') || '').includes('CI Echo UI'))?.click()`,
  );
  await waitFor(
    `(document.querySelector('[data-testid="ci-echo-result"]')?.textContent || '').includes('hello')`,
    'the fixture backend reply',
  );

  // Close and reopen: a page overlay must stay a single host and a single panel.
  await evaluate(`document.querySelector('[data-testid="zerodeck-qam-panel"] button')?.click()`);
  await waitFor(
    `!!document.querySelector('[data-testid="zerodeck-qam-toggle"]')`,
    'the toggle after closing',
  );
  await evaluate(`document.querySelector('[data-testid="zerodeck-qam-toggle"]').click()`);
  await waitFor(
    `!!document.querySelector('[data-testid="zerodeck-qam-panel"]')`,
    'the panel after reopening',
  );
  const hosts = await evaluate(`document.querySelectorAll('#zerodeck-qam-host').length`);
  const panels = await evaluate(
    `document.querySelectorAll('[data-testid="zerodeck-qam-panel"]').length`,
  );
  if (hosts !== 1 || panels !== 1) {
    throw new Error(`duplicate mount: ${hosts} hosts, ${panels} panels`);
  }

  console.log('browser smoke passed: panel rendered and the fixture backend replied over WebSocket');
} finally {
  await stopChrome();
}
