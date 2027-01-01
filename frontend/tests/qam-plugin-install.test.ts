import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';
import { installLocalPlugin, uninstallPlugin } from '../src/qam/plugins/install.ts';
import type { WSRouter } from '../src/wsrouter.ts';

function fakeRouter() {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  return {
    calls,
    call: async (route: string, ...args: unknown[]) => {
      calls.push({ route, args });
      return true;
    },
  };
}

test('local install sends user_confirmed when the picker selected a path', async () => {
  const router = fakeRouter();
  await installLocalPlugin({
    path: '/tmp/plugin.zip',
    router: router as unknown as Pick<WSRouter, 'call'>,
  });
  assert.equal(router.calls.length, 1);
  assert.equal(router.calls[0]?.route, 'loader/install_plugin');
  assert.deepEqual(router.calls[0]?.args, [
    '/tmp/plugin.zip',
    undefined,
    undefined,
    undefined,
    undefined,
    true,
  ]);
});

test('uninstall requires explicit confirmation', async () => {
  const router = fakeRouter();
  await assert.rejects(
    uninstallPlugin('Demo', {
      router: router as unknown as Pick<WSRouter, 'call'>,
      confirmed: false,
    }),
    /confirm/,
  );
  assert.equal(router.calls.length, 0);
  await uninstallPlugin('Demo', {
    router: router as unknown as Pick<WSRouter, 'call'>,
    confirmed: true,
  });
  assert.deepEqual(router.calls[0], { route: 'loader/uninstall_plugin', args: ['Demo'] });
});
