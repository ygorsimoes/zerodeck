import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

import { ProtocolValidationError } from '../src/protocol/validation.ts';
import { SystemApi } from '../src/qam/system/api.ts';
import type { AdminAction } from '../src/qam/system/types.ts';

function fixture(name: string): unknown {
  const raw = readFileSync(new URL(`./fixtures/protocol/${name}`, import.meta.url), 'utf8');
  return JSON.parse(raw);
}

function fakeRouter(responses: Record<string, unknown>) {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  const call = async <Args extends unknown[] = [], Return = void>(
    route: string,
    ...args: Args
  ): Promise<Return> => {
    calls.push({ route, args });
    if (!Object.hasOwn(responses, route)) {
      return undefined as Return;
    }
    return responses[route] as Return;
  };
  return { calls, call };
}

function apiWith(responses: Record<string, unknown>): {
  api: SystemApi;
  calls: Array<{ route: string; args: unknown[] }>;
} {
  const router = fakeRouter(responses);
  return { api: new SystemApi(router as never), calls: router.calls };
}

const ACTION: AdminAction = { kind: 'upgrade', channel: 'stable' };

test('SystemApi parses typed generated DTOs for every administration route', async () => {
  const plan = fixture('admin_plan.json') as { id: string };
  const { api, calls } = apiWith({
    'zerodeck/system/status': fixture('system_status.json'),
    'zerodeck/system/check': fixture('admin_check_result.json'),
    'zerodeck/system/plan': fixture('admin_plan.json'),
    'zerodeck/system/authorize': fixture('admin_plan.json'),
    'zerodeck/system/apply': fixture('admin_operation.json'),
    'zerodeck/system/operation': fixture('admin_operation.json'),
    'zerodeck/system/cancel': fixture('cancel_result.json'),
  });

  const status = await api.status();
  assert.equal(status.schema, 1);
  assert.equal(status.qam.phase, 'ready');

  const check = await api.check();
  assert.equal(check.update.outcome, 'available');

  const created = await api.plan(ACTION);
  assert.equal(created.id, plan.id);

  const authorized = await api.authorize(plan.id);
  assert.equal(authorized.authorization, 'cli-only');

  const operation = await api.apply(plan.id);
  assert.equal(operation.phase, 'downloading');

  const fetched = await api.operation('operation-1');
  assert.equal(fetched?.id, operation.id);

  const cancelled = await api.cancel(plan.id);
  assert.equal(cancelled.cancelled, true);

  assert.deepEqual(
    calls.map((call) => call.route),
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
  assert.deepEqual(calls[2]?.args, [ACTION]);
  assert.deepEqual(calls[3]?.args, [plan.id]);
  assert.deepEqual(calls[4]?.args, [plan.id]);
  assert.deepEqual(calls[5]?.args, ['operation-1']);
  assert.deepEqual(calls[6]?.args, [plan.id]);
});

test('SystemApi accepts a null operation reply', async () => {
  const { api } = apiWith({ 'zerodeck/system/operation': null });
  assert.equal(await api.operation('missing'), null);
});

test('SystemApi throws ProtocolValidationError for missing or malformed replies', async () => {
  const empty = apiWith({
    'zerodeck/system/status': {},
    'zerodeck/system/check': {},
    'zerodeck/system/plan': {},
    'zerodeck/system/authorize': {},
    'zerodeck/system/apply': {},
    'zerodeck/system/operation': {},
    'zerodeck/system/cancel': {},
  }).api;

  for (const call of [
    () => empty.status(),
    () => empty.check(),
    () => empty.plan(ACTION),
    () => empty.authorize('plan-1'),
    () => empty.apply('plan-1'),
    () => empty.operation('operation-1'),
    () => empty.cancel('plan-1'),
  ]) {
    await assert.rejects(call, (error: unknown) => {
      assert.ok(error instanceof ProtocolValidationError);
      assert.equal(error.name, 'ProtocolValidationError');
      assert.equal(error.code, 'ProtocolValidationError');
      return true;
    });
  }

  const missing = apiWith({}).api;
  await assert.rejects(() => missing.status(), ProtocolValidationError);
  await assert.rejects(() => missing.operation('missing'), ProtocolValidationError);
  await assert.rejects(() => missing.cancel('plan-1'), ProtocolValidationError);
});

test('SystemApi exposes the typed validation error for callers', async () => {
  const { ProtocolValidationError: ExportedError } = await import('../src/qam/system/api.ts');
  assert.equal(ExportedError, ProtocolValidationError);
});
