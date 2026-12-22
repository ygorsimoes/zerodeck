import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { MessageType, type WebSocketLike, WSRouter } from '../src/wsrouter.ts';

class MockWebSocket implements WebSocketLike {
  readyState = 1;
  sent: string[] = [];
  private listeners = new Map<string, Set<(event: unknown) => void>>();

  addEventListener(type: string, listener: (event: unknown) => void): void {
    const set = this.listeners.get(type) ?? new Set();
    set.add(listener);
    this.listeners.set(type, set);
  }

  send(data: string): void {
    this.sent.push(data);
  }

  emit(type: string, event: unknown): void {
    for (const listener of this.listeners.get(type) ?? []) {
      listener(event);
    }
  }
}

async function observeScheduledCallTimeout(route: string): Promise<number> {
  const sockets: MockWebSocket[] = [];
  let scheduledTimeoutMs: number | undefined;
  const originalSetTimeout = globalThis.setTimeout;
  globalThis.setTimeout = ((fn: (...args: unknown[]) => void, delay?: number) => {
    scheduledTimeoutMs = delay;
    return originalSetTimeout(fn, delay);
  }) as typeof setTimeout;
  const router = new WSRouter({
    createSocket: () => {
      const socket = new MockWebSocket();
      sockets.push(socket);
      return socket;
    },
  });
  try {
    const connected = router.connect('tok-timeout-regression');
    sockets[0]?.emit('open', {});
    await connected;
    const pending = router.call(route);
    assert.equal(typeof scheduledTimeoutMs, 'number', `no timeout scheduled for ${route}`);
    sockets[0]?.emit('message', {
      data: JSON.stringify({ type: MessageType.Reply, id: 1, result: 'ok' }),
    });
    assert.equal(await pending, 'ok');
    return scheduledTimeoutMs ?? 0;
  } finally {
    globalThis.setTimeout = originalSetTimeout;
    router.stop();
  }
}

function serverTimeoutMs(name: 'rpc_timeout' | 'install_timeout'): number {
  const source = readFileSync(
    new URL('../../crates/zerodeck-server/src/state.rs', import.meta.url),
    'utf8',
  );
  if (name === 'rpc_timeout') {
    const match = source.match(/rpc_timeout: Duration::from_secs\((\d+)\)/);
    assert.ok(match, 'could not locate ServerConfig::default().rpc_timeout');
    return Number(match[1]) * 1000;
  }
  const match = source.match(/install_timeout: Duration::from_mins\((\d+)\)/);
  assert.ok(match, 'could not locate ServerConfig::default().install_timeout');
  return Number(match[1]) * 60_000;
}

test('frontend call deadlines do not undercut the daemon rpc and install budgets', async () => {
  const serverRpcMs = serverTimeoutMs('rpc_timeout');
  const serverInstallMs = serverTimeoutMs('install_timeout');
  const frontendRpcMs = await observeScheduledCallTimeout('loader/call_plugin_method');
  const frontendInstallMs = await observeScheduledCallTimeout('loader/install_plugin');

  const failures: string[] = [];
  if (frontendRpcMs < serverRpcMs) {
    failures.push(
      `plugin RPC: frontend aborts after ${frontendRpcMs} ms, daemon allows ${serverRpcMs} ms`,
    );
  }
  if (frontendInstallMs < serverInstallMs) {
    failures.push(
      `install/uninstall: frontend aborts after ${frontendInstallMs} ms, daemon allows ${serverInstallMs} ms`,
    );
  }
  assert.deepEqual(failures, [], failures.join('\n'));
});
