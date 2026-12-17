import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { SystemApi } from '../src/qam/system/api.ts';

function fixture(name: string): unknown {
  const raw = readFileSync(new URL(`./fixtures/protocol/${name}`, import.meta.url), 'utf8');
  return JSON.parse(raw);
}

function fakeRouter() {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  const responses: Record<string, unknown> = {
    'zerodeck/system/status': fixture('system_status.json'),
    'zerodeck/system/check': fixture('admin_check_result.json'),
    'zerodeck/system/plan': fixture('admin_plan.json'),
    'zerodeck/system/authorize': fixture('admin_plan.json'),
    'zerodeck/system/apply': fixture('admin_operation.json'),
    'zerodeck/system/operation': fixture('admin_operation.json'),
    'zerodeck/system/cancel': fixture('cancel_result.json'),
  };
  const call = async <Args extends unknown[] = [], Return = void>(
    route: string,
    ...args: Args
  ): Promise<Return> => {
    calls.push({ route, args });
    return responses[route] as Return;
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
    ],
  );
});
