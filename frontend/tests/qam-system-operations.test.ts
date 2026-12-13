import assert from 'node:assert/strict';
import test from 'node:test';

import { SystemApi } from '../src/qam/system/api.ts';

function fakeRouter() {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  const call = async <Args extends unknown[] = [], Return = void>(
    route: string,
    ...args: Args
  ): Promise<Return> => {
    calls.push({ route, args });
    return {} as Return;
  };
  return { calls, call };
}

test('system API uses the typed administration route names', async () => {
  const router = fakeRouter();
  const api = new SystemApi(router as never);
  await api.status();
  await api.check();
  await api.plan({ kind: 'upgrade' });
  await api.authorize('plan-id');
  await api.apply('plan-id');
  await api.operation('operation-id');
  await api.cancel('plan-id');
  await api.uninstall('plan-id');
  assert.deepEqual(
    router.calls.map((call) => call.route),
    [
      'zerodeck/system/status',
      'zerodeck/system/check',
      'zerodeck/system/plan',
      'zerodeck/system/authorize',
      'zerodeck/system/apply',
      'zerodeck/system/operation',
      'zerodeck/system/cancel',
      'zerodeck/system/uninstall',
    ],
  );
});
