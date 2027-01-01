import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

import { SystemApi } from '../src/qam/system/api.ts';
import { SystemController } from '../src/qam/system/controller.ts';

const NOW_MS = 1_700_000_000_000;

function fixture(name: string): unknown {
  const raw = readFileSync(new URL(`./fixtures/protocol/${name}`, import.meta.url), 'utf8');
  return JSON.parse(raw);
}

function transportRouter(responses: Record<string, unknown>) {
  const calls: Array<{ route: string; args: unknown[] }> = [];
  const call = async <Args extends unknown[] = [], Return = void>(
    route: string,
    ...args: Args
  ): Promise<Return> => {
    calls.push({ route, args });
    return responses[route] as Return;
  };
  return { calls, call, responses };
}

function rawStatus(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    ...(fixture('system_status.json') as Record<string, unknown>),
    operation: null,
    pending_plan: null,
    admin_authorization: 'cli-only',
    capabilities: ['qam-status-v2', 'qam-admin-v1'],
    ...overrides,
  };
}

function rawPlan(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    ...(fixture('admin_plan.json') as Record<string, unknown>),
    ...overrides,
  };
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

test('real SystemApi marks invalid status reads incompatible, never fresh', async () => {
  const invalidRouter = transportRouter({ 'zerodeck/system/status': { schema: 1 } });
  const invalid = new SystemController({
    api: new SystemApi(invalidRouter as never),
    now: () => NOW_MS,
  });
  await invalid.refresh();
  assert.equal(invalid.getState().remote.kind, 'incompatible');

  const router = transportRouter({ 'zerodeck/system/status': rawStatus() });
  const controller = new SystemController({
    api: new SystemApi(router as never),
    now: () => NOW_MS,
  });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');

  router.responses['zerodeck/system/status'] = {};
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'incompatible');
});

test('real SystemApi marks invalid mutation replies indeterminate with original intent', async () => {
  const now = () => NOW_MS;

  {
    const router = transportRouter({
      'zerodeck/system/status': rawStatus(),
      'zerodeck/system/check': {},
    });
    const controller = new SystemController({ api: new SystemApi(router as never), now });
    await controller.refresh();
    await controller.check();
    const remote = controller.getState().remote;
    assert.equal(remote.kind, 'indeterminate');
    assert.equal(remote.kind === 'indeterminate' && remote.intent?.mutation, 'check');
    assert.equal(controller.getState().operationId, null);

    await controller.refresh();
    assert.equal(controller.getState().remote.kind, 'fresh');
    assert.equal(
      router.calls.some((call) => call.route === 'zerodeck/system/operation'),
      false,
    );
  }

  {
    const router = transportRouter({
      'zerodeck/system/status': rawStatus(),
      'zerodeck/system/plan': { schema: 1, id: '' },
    });
    const controller = new SystemController({ api: new SystemApi(router as never), now });
    await controller.refresh();
    await controller.plan({ kind: 'upgrade' });
    const remote = controller.getState().remote;
    assert.equal(remote.kind, 'indeterminate');
    if (remote.kind !== 'indeterminate') return;
    assert.equal(remote.intent?.mutation, 'plan');
    assert.equal(remote.intent?.action?.kind, 'upgrade');
  }

  {
    const plan = rawPlan({ authorized_at: null });
    const router = transportRouter({
      'zerodeck/system/status': rawStatus({ pending_plan: plan }),
      'zerodeck/system/authorize': {},
    });
    const controller = new SystemController({ api: new SystemApi(router as never), now });
    await controller.refresh();
    await controller.authorize();
    const remote = controller.getState().remote;
    assert.equal(remote.kind, 'indeterminate');
    if (remote.kind !== 'indeterminate') return;
    assert.equal(remote.intent?.mutation, 'authorize');
    assert.equal(remote.intent?.planId, plan.id);
    assert.equal(remote.intent?.operationId, plan.operation_id);
  }

  {
    const plan = rawPlan();
    const router = transportRouter({
      'zerodeck/system/status': rawStatus({ pending_plan: plan }),
      'zerodeck/system/apply': {},
    });
    const controller = new SystemController({ api: new SystemApi(router as never), now });
    await controller.refresh();
    await controller.apply();
    const remote = controller.getState().remote;
    assert.equal(remote.kind, 'indeterminate');
    if (remote.kind !== 'indeterminate') return;
    assert.equal(remote.intent?.mutation, 'apply');
    assert.equal(remote.intent?.planId, plan.id);
    assert.equal(remote.intent?.operationId, plan.operation_id);
  }

  {
    const plan = rawPlan();
    const router = transportRouter({
      'zerodeck/system/status': rawStatus({ pending_plan: plan }),
      'zerodeck/system/cancel': {},
    });
    const controller = new SystemController({ api: new SystemApi(router as never), now });
    await controller.refresh();
    await controller.cancel();
    const remote = controller.getState().remote;
    assert.equal(remote.kind, 'indeterminate');
    if (remote.kind !== 'indeterminate') return;
    assert.equal(remote.intent?.mutation, 'cancel');
    assert.equal(remote.intent?.planId, plan.id);
    assert.equal(remote.intent?.operationId, plan.operation_id);
  }
});
