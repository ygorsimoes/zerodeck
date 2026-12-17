import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { SystemController } from '../src/qam/system/controller.ts';
import { SystemPanel } from '../src/qam/system/panel.ts';
import { projectSystemView, snapshotOf, systemAccess } from '../src/qam/system/state.ts';
import type {
  AdminAction,
  AdminCheckResult,
  AdminOperation,
  AdminPlan,
  SystemStatus,
} from '../src/qam/system/types.ts';

const NOW_MS = 1_700_000_000_000;

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function baseStatus(overrides: Partial<SystemStatus> = {}): SystemStatus {
  return {
    schema: 1,
    installed: { version: '0.1.7', build_id: 'build-a', digest: 'a'.repeat(64) },
    selected_channel: 'stable',
    available: { version: '0.1.8', channel: 'stable' },
    rollback_available: true,
    pinned: false,
    preview: null,
    operation: null,
    pending_plan: null,
    qam: {
      surface: 'native',
      phase: 'ready',
      registered: true,
      mounted: true,
      visible: true,
    },
    admin_authorization: 'cli-only',
    capabilities: ['qam-status-v2', 'qam-admin-v1'],
    ...overrides,
  };
}

function makePlan(overrides: Partial<AdminPlan> = {}): AdminPlan {
  return {
    schema: 1,
    id: 'plan-1',
    operation_id: 'op-1',
    action: { kind: 'upgrade' },
    from: { version: '0.1.7', build_id: 'build-a', digest: 'a'.repeat(64) },
    target: { version: '0.1.8', channel: 'stable' },
    source_generation: null,
    source_anchor: null,
    authorization: 'cli-only',
    created_at: 1_700_000_000,
    expires_at: 2_000_000_000,
    authorized_at: null,
    consumed: false,
    ...overrides,
  };
}

function makeOperation(overrides: Partial<AdminOperation> = {}): AdminOperation {
  return {
    schema: 1,
    id: 'op-1',
    plan_id: 'plan-1',
    action: { kind: 'upgrade' },
    phase: 'succeeded',
    started_at: 1_700_000_000,
    finished_at: 1_700_000_100,
    ...overrides,
  };
}

function authorizationRequiredError(planId: string): Error {
  const error = new Error(
    `Backend AdminAuthorizationRequired: administrative authorization is required: sudo zerodeckctl admin authorize --plan ${planId}`,
  );
  error.name = 'Backend AdminAuthorizationRequired';
  return error;
}

function indeterminateError(): Error {
  const error = new Error(
    'Call zerodeck/system/apply (#4) was sent before the connection dropped and the daemon cannot confirm its outcome; it may already have been applied. Refresh state before retrying.',
  );
  error.name = 'IndeterminateOutcomeError';
  (error as Error & { code?: string }).code = 'IndeterminateCallOutcome';
  return error;
}

type FakeApi = {
  calls: string[];
  statusImpl: () => Promise<SystemStatus>;
  checkImpl: () => Promise<AdminCheckResult>;
  planImpl: (action: AdminAction) => Promise<AdminPlan>;
  authorizeImpl: (planId: string) => Promise<AdminPlan>;
  applyImpl: (planId: string) => Promise<AdminOperation>;
  operationImpl: (id: string) => Promise<AdminOperation | null>;
  cancelImpl: (planId: string) => Promise<{ cancelled: boolean }>;
  status: () => Promise<SystemStatus>;
  check: () => Promise<AdminCheckResult>;
  plan: (action: AdminAction) => Promise<AdminPlan>;
  authorize: (planId: string) => Promise<AdminPlan>;
  apply: (planId: string) => Promise<AdminOperation>;
  operation: (id: string) => Promise<AdminOperation | null>;
  cancel: (planId: string) => Promise<{ cancelled: boolean }>;
};

function fakeApi(): FakeApi {
  const api: FakeApi = {
    calls: [],
    statusImpl: async () => baseStatus(),
    checkImpl: async () => ({
      update: { outcome: 'up_to_date' },
      operation: null,
    }),
    planImpl: async () => makePlan(),
    authorizeImpl: async () => makePlan({ authorized_at: 1_700_000_050 }),
    applyImpl: async () => makeOperation({ phase: 'applying', finished_at: null }),
    operationImpl: async () => makeOperation(),
    cancelImpl: async () => ({ cancelled: true }),
    status: () => {
      api.calls.push('status');
      return api.statusImpl();
    },
    check: () => {
      api.calls.push('check');
      return api.checkImpl();
    },
    plan: (action) => {
      api.calls.push(`plan:${action.kind}`);
      return api.planImpl(action);
    },
    authorize: (planId) => {
      api.calls.push(`authorize:${planId}`);
      return api.authorizeImpl(planId);
    },
    apply: (planId) => {
      api.calls.push(`apply:${planId}`);
      return api.applyImpl(planId);
    },
    operation: (id) => {
      api.calls.push(`operation:${id}`);
      return api.operationImpl(id);
    },
    cancel: (planId) => {
      api.calls.push(`cancel:${planId}`);
      return api.cancelImpl(planId);
    },
  };
  return api;
}

test('a stale poll cannot overwrite a newer plan or its authorization command', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  const delayed = deferred<SystemStatus>();
  api.statusImpl = () => delayed.promise;
  const stalePoll = controller.refresh();

  const plan = makePlan();
  api.planImpl = async () => plan;
  api.authorizeImpl = async () => {
    throw authorizationRequiredError(plan.id);
  };
  await controller.plan({ kind: 'upgrade' });

  const planned = snapshotOf(controller.getState().remote);
  assert.equal(planned?.plan?.id, plan.id);
  assert.match(planned?.authorizationCommand ?? '', /--plan plan-1/);

  delayed.resolve(baseStatus({ pending_plan: null, operation: null }));
  await stalePoll;

  const after = snapshotOf(controller.getState().remote);
  assert.equal(controller.getState().remote.kind, 'fresh');
  assert.equal(after?.plan?.id, plan.id, 'the stale poll must not clear the newer plan');
  assert.match(after?.authorizationCommand ?? '', /--plan plan-1/);
});

test('a stale poll cannot overwrite a newer operation', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  const delayed = deferred<SystemStatus>();
  api.statusImpl = () => delayed.promise;
  const stalePoll = controller.refresh();

  const operation = makeOperation({ phase: 'downloading', progress: 42, finished_at: null });
  api.applyImpl = async () => operation;
  await controller.apply();

  assert.equal(snapshotOf(controller.getState().remote)?.operation?.id, operation.id);

  delayed.resolve(baseStatus({ operation: null, pending_plan: null }));
  await stalePoll;

  const after = snapshotOf(controller.getState().remote);
  assert.equal(after?.operation?.id, operation.id);
  assert.equal(after?.operation?.phase, 'downloading');
});

test('a transient failure preserves the last snapshot as stale and disables actions', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  let state = controller.getState();
  let access = systemAccess(state.remote, state.busy, NOW_MS);
  assert.equal(access.canCheck, true);
  assert.equal(access.canPlan, false, 'a pending single-slot plan locks plan creation');
  assert.equal(access.canStartApply, true);

  api.statusImpl = async () => {
    throw new Error('temporary RPC failure');
  };
  await controller.refresh();

  state = controller.getState();
  assert.equal(state.remote.kind, 'stale');
  assert.equal(snapshotOf(state.remote)?.status.installed?.version, '0.1.7');
  assert.equal(snapshotOf(state.remote)?.plan?.id, plan.id);
  access = systemAccess(state.remote, state.busy, NOW_MS);
  assert.equal(access.fresh, false);
  assert.equal(access.canCheck, false);
  assert.equal(access.canPlan, false);
  assert.equal(access.canApply, false);
  assert.equal(access.canStartApply, false);
  assert.equal(access.canCancel, false);

  const html = renderToStaticMarkup(createElement(SystemPanel, { state: state.remote }));
  assert.match(html, /data-state="stale"/);
  assert.match(html, /desatualizado/);
  assert.match(html, /<button[^>]*disabled[^>]*>Verificar atualizações<\/button>/);
  assert.match(html, /<button[^>]*disabled[^>]*>Aplicar plano<\/button>/);
  assert.match(html, /<button[^>]*disabled[^>]*>Cancelar plano<\/button>/);

  // A later successful poll restores freshness instead of staying latched stale.
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');
});

test('reconnect preserves the last snapshot while disconnected and reconciles exactly once', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  controller.disconnect('offline');
  let state = controller.getState();
  assert.equal(state.remote.kind, 'disconnected');
  assert.equal(snapshotOf(state.remote)?.status.installed?.version, '0.1.7');
  const offlineAccess = systemAccess(state.remote, state.busy, NOW_MS);
  assert.equal(offlineAccess.canCheck, false);
  assert.equal(offlineAccess.canReconcile, true);

  const delayed = deferred<SystemStatus>();
  const callsBefore = api.calls.filter((call) => call === 'status').length;
  api.statusImpl = () => delayed.promise;
  const first = controller.reconnect();
  const second = controller.reconnect();
  assert.equal(first, second, 'concurrent reconnect notifications share one reconciliation');
  assert.equal(api.calls.filter((call) => call === 'status').length - callsBefore, 1);

  delayed.resolve(
    baseStatus({
      installed: { version: '0.1.8', build_id: 'build-b', digest: 'b'.repeat(64) },
    }),
  );
  await first;

  state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(snapshotOf(state.remote)?.status.installed?.version, '0.1.8');
  assert.equal(systemAccess(state.remote, state.busy, NOW_MS).canCheck, true);
});

test('an indeterminate operation is not erased by the next poll and must be reconciled', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();

  let state = controller.getState();
  assert.equal(state.remote.kind, 'indeterminate');
  assert.equal(state.operationId, plan.operation_id);
  assert.equal(systemAccess(state.remote, state.busy, NOW_MS).fresh, false);

  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: null });
  api.operationImpl = async () => {
    throw new Error('daemon still unreachable');
  };
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  const deferredOperation = deferred<AdminOperation | null>();
  api.operationImpl = async (id) => {
    assert.equal(id, plan.operation_id);
    return deferredOperation.promise;
  };
  const poll = controller.refresh();
  await new Promise((resolve) => setImmediate(resolve));
  assert.ok(api.calls.includes(`operation:${plan.operation_id}`));
  assert.equal(
    controller.getState().remote.kind,
    'indeterminate',
    'a valid status reply must wait for the operation reconciliation',
  );
  deferredOperation.resolve(makeOperation({ phase: 'succeeded' }));
  await poll;

  state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(snapshotOf(state.remote)?.operation?.id, plan.operation_id);
  assert.equal(snapshotOf(state.remote)?.plan, null);
  const access = systemAccess(state.remote, state.busy, NOW_MS);
  assert.equal(access.canPlan, true);
});

test('authorization gates enforce connection, contract, expiry and external authorization', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });

  // No status yet: check and plan require a fresh snapshot.
  await controller.check();
  await controller.plan({ kind: 'upgrade' });
  assert.equal(api.calls.length, 0);

  await controller.refresh();
  assert.equal(api.calls.length, 1);
  assert.equal(api.calls[0], 'status');

  // Disconnected disables check updates even with a preserved snapshot.
  controller.disconnect('offline');
  await controller.check();
  assert.equal(api.calls.length, 1);

  // Incompatible contract (no admin capability) disables privileged actions.
  api.statusImpl = async () =>
    baseStatus({
      capabilities: ['qam-status-v2'],
    });
  await controller.reconnect();
  let state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  const beforeInvalidCalls = api.calls.length;
  await controller.check();
  await controller.plan({ kind: 'upgrade' });
  await controller.apply();
  await controller.cancel();
  assert.equal(api.calls.length, beforeInvalidCalls);

  // A schema mismatch becomes incompatible rather than fresh.
  api.statusImpl = async () => baseStatus({ schema: 2 });
  await controller.refresh();
  state = controller.getState();
  assert.equal(state.remote.kind, 'incompatible');
  assert.equal(systemAccess(state.remote, state.busy, NOW_MS).canCheck, false);

  // Expired plan cannot be authorized.
  const expired = makePlan({
    id: 'plan-expired',
    operation_id: 'op-expired',
    expires_at: 1_000_000_000,
  });
  api.statusImpl = async () => baseStatus({ pending_plan: expired });
  await controller.refresh();
  state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  const callsBeforeAuthorize = api.calls.length;
  await controller.authorize();
  assert.equal(api.calls.length, callsBeforeAuthorize, 'expired plan must not call authorize');

  // Apply without external authorization surfaces the command and never calls apply.
  const plan = makePlan();
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  await controller.refresh();
  api.authorizeImpl = async () => {
    throw authorizationRequiredError(plan.id);
  };
  const callsBeforeApply = api.calls.length;
  await controller.apply();
  const afterApply = controller.getState();
  assert.equal(afterApply.remote.kind, 'fresh');
  assert.match(snapshotOf(afterApply.remote)?.authorizationCommand ?? '', /--plan plan-1/);
  assert.equal(
    api.calls.slice(callsBeforeApply).some((call) => call.startsWith('apply:')),
    false,
  );

  // After external authorization is recorded, apply runs and clears the plan.
  const authorizedPlan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: authorizedPlan });
  await controller.refresh();
  const operation = makeOperation({ phase: 'applying', finished_at: null });
  api.applyImpl = async () => operation;
  await controller.apply();
  const applied = controller.getState();
  assert.equal(applied.remote.kind, 'fresh');
  assert.equal(snapshotOf(applied.remote)?.plan, null);
  assert.equal(snapshotOf(applied.remote)?.operation?.id, operation.id);
  assert.ok(api.calls.includes(`apply:${authorizedPlan.id}`));

  // Cancel requires a fresh, reconciled plan identity and clears it on success.
  const cancelPlan = makePlan({ id: 'plan-cancel', operation_id: 'op-cancel' });
  api.statusImpl = async () => baseStatus({ pending_plan: cancelPlan });
  await controller.refresh();
  api.cancelImpl = async () => ({ cancelled: true });
  await controller.cancel();
  const cancelled = controller.getState();
  assert.equal(cancelled.remote.kind, 'fresh');
  assert.equal(snapshotOf(cancelled.remote)?.plan, null);
  assert.ok(api.calls.includes(`cancel:${cancelPlan.id}`));
});

test('installed generation changes reject stale plans from the previous generation', async () => {
  const api = fakeApi();
  const stalePlan = makePlan({
    id: 'plan-old-generation',
    from: { version: '0.1.6', build_id: 'build-old' },
  });
  api.statusImpl = async () =>
    baseStatus({
      installed: { version: '0.1.7', build_id: 'build-a', digest: 'a'.repeat(64) },
      pending_plan: stalePlan,
    });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  assert.equal(snapshotOf(controller.getState().remote)?.plan, null);
  assert.equal(controller.getState().installedGeneration?.includes('0.1.7'), true);
});

test('panel derives operation and plan solely from the consolidated state', () => {
  const staleOperation = makeOperation({ id: 'old-op', phase: 'applying', finished_at: null });
  const stalePlan = makePlan({ id: 'old-plan' });
  const status = baseStatus({ operation: staleOperation, pending_plan: stalePlan });
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      state: {
        kind: 'fresh',
        snapshot: {
          status,
          operation: null,
          plan: null,
          authorizationCommand: null,
        },
      },
    }),
  );
  assert.doesNotMatch(html, /zerodeck-operation/);
  assert.doesNotMatch(html, /Detalhes do plano/);
  assert.doesNotMatch(html, /Aplicar plano/);
});

test('projected view keeps explicit nulls instead of reviving status fields', () => {
  const staleOperation = makeOperation({ id: 'old-op', phase: 'applying', finished_at: null });
  const stalePlan = makePlan({ id: 'old-plan' });
  const controller = new SystemController({ api: fakeApi(), now: () => NOW_MS });
  const view = projectSystemView(controller.getState());
  assert.equal(view.status, null);
  assert.equal(view.operation, null);
  assert.equal(view.plan, null);
  const staleState = {
    kind: 'stale' as const,
    snapshot: {
      status: baseStatus({ operation: staleOperation, pending_plan: stalePlan }),
      operation: null,
      plan: null,
      authorizationCommand: null,
    },
    reason: 'transient',
  };
  const projected = projectSystemView({
    ...controller.getState(),
    remote: staleState,
  });
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: projected.status,
      operation: projected.operation,
      plan: projected.plan,
      planId: projected.planId,
      authorizationCommand: projected.authorizationCommand,
    }),
  );
  assert.doesNotMatch(html, /zerodeck-operation/);
  assert.doesNotMatch(html, /Detalhes do plano/);
  assert.match(html, /data-state="stale"/);
});

test('preparing a plan authorizes externally and applies in one serialized flow', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  const plan = makePlan();
  const authorized = makePlan({ authorized_at: 1_700_000_050 });
  api.planImpl = async () => plan;
  api.authorizeImpl = async () => authorized;
  const operation = makeOperation({ phase: 'applying', finished_at: null });
  api.applyImpl = async () => operation;

  await controller.plan({ kind: 'upgrade' });

  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(state.busy, false);
  assert.equal(snapshotOf(state.remote)?.plan, null);
  assert.equal(snapshotOf(state.remote)?.operation?.id, operation.id);
  assert.deepEqual(api.calls, ['status', 'plan:upgrade', 'authorize:plan-1', 'apply:plan-1']);
});
