import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { ProtocolValidationError } from '../src/protocol/validation.ts';
import { SystemController } from '../src/qam/system/controller.ts';
import {
  isIndeterminateOperationError,
  projectSystemView,
  snapshotOf,
  systemAccess,
} from '../src/qam/system/state.ts';
import type {
  AdminAction,
  AdminCheckResult,
  AdminOperation,
  AdminPlan,
  SystemStatus,
} from '../src/qam/system/types.ts';
import { IndeterminateOutcomeError, LocalCallTimeoutError } from '../src/wsrouter.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { SystemPanel } = await import('../src/qam/system/panel.ts');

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

function baseCheckResult(): AdminCheckResult {
  return {
    update: {
      schema: 1,
      checked_at: 1_700_000_000,
      channel: 'stable',
      outcome: 'up_to_date',
      available: null,
      valid_until: 1_700_086_400,
      failure: null,
    },
    operation: null,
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
      update: {
        schema: 1,
        checked_at: 1_700_000_000,
        channel: 'stable',
        outcome: 'up_to_date',
        available: null,
        valid_until: 1_700_086_400,
        failure: null,
      },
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
  assert.match(html, /stale/);
  assert.match(html, /<button[^>]*disabled[^>]*>Check for updates<\/button>/);
  assert.match(html, /<button[^>]*disabled[^>]*>Apply plan<\/button>/);
  assert.match(html, /<button[^>]*disabled[^>]*>Cancel plan<\/button>/);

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
  assert.doesNotMatch(html, /Plan details/);
  assert.doesNotMatch(html, /Apply plan/);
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
  assert.doesNotMatch(html, /Plan details/);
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

test('indeterminate classification relies on typed errors instead of message substrings', () => {
  assert.equal(isIndeterminateOperationError(new IndeterminateOutcomeError('unknown')), true);
  assert.equal(
    isIndeterminateOperationError(new LocalCallTimeoutError('Call x timed out after 10ms')),
    false,
  );
  const lookalike = new Error(
    'Call x timed out after 10ms; connection dropped; cannot confirm its outcome',
  );
  assert.equal(isIndeterminateOperationError(lookalike), false);
});

test('a null operation lookup without matching status evidence keeps the state indeterminate', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: null });
  api.operationImpl = async () => null;
  await controller.refresh();

  const state = controller.getState();
  assert.equal(state.remote.kind, 'indeterminate');
  const access = systemAccess(state.remote, state.busy, NOW_MS);
  assert.equal(access.canCheck, false);
  assert.equal(access.canPlan, false);
  assert.equal(access.canApply, false);
  assert.equal(access.canCancel, false);
});

test('a different operation or plan identity cannot resolve an indeterminate state', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();

  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: null });
  api.operationImpl = async () => makeOperation({ id: 'op-other', plan_id: plan.id });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  api.operationImpl = async () => makeOperation({ id: plan.operation_id, plan_id: 'plan-other' });
  await controller.refresh();
  assert.equal(
    controller.getState().remote.kind,
    'indeterminate',
    'a matching operation id with the wrong plan id must not resolve',
  );

  api.operationImpl = async () => makeOperation({ id: plan.operation_id, plan_id: plan.id });
  await controller.refresh();
  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(snapshotOf(state.remote)?.operation?.id, plan.operation_id);
});

test('a null operation lookup resolves only with matching status evidence', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();

  api.operationImpl = async () => null;
  api.statusImpl = async () =>
    baseStatus({ pending_plan: null, operation: makeOperation({ phase: 'applying' }) });
  await controller.refresh();

  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(snapshotOf(state.remote)?.operation?.id, plan.operation_id);
});

test('invalid mutation responses are treated as potentially indeterminate and reconciled', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.planImpl = async () => ({ id: '' }) as unknown as AdminPlan;
  await controller.plan({ kind: 'upgrade' });
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  api.statusImpl = async () => baseStatus();
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');
});

test('authorization reconciliation recovers the command or expiry from a valid status', async () => {
  const api = fakeApi();
  const plan = makePlan();
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.authorizeImpl = async () => makePlan({ id: 'other-plan', operation_id: plan.operation_id });
  await controller.authorize();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  // The authorize route only returns the external command when approval is still absent.
  // Releasing the intent lets a fresh panel request that command again.
  api.operationImpl = async () => null;
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');
  assert.equal(controller.getState().pendingIntent, null);
  assert.equal(snapshotOf(controller.getState().remote)?.plan?.id, plan.id);
  assert.equal(snapshotOf(controller.getState().remote)?.plan?.authorized_at, null);

  // A subsequent intent also resolves when the plan expires or disappears while disconnected.
  api.authorizeImpl = async () => {
    throw indeterminateError();
  };
  await controller.authorize();
  assert.equal(controller.getState().pendingIntent?.mutation, 'authorize');
  api.statusImpl = async () => baseStatus({ pending_plan: null });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');
  assert.equal(controller.getState().pendingIntent, null);
});

test('indeterminate intent survives incompatible status and invalid lookup until matching evidence', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();
  assert.equal(controller.getState().pendingIntent?.mutation, 'apply');

  api.statusImpl = async () => {
    throw new ProtocolValidationError('invalid status', '$.schema');
  };
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'incompatible');
  assert.equal(controller.getState().pendingIntent?.mutation, 'apply');
  assert.equal(systemAccess(controller.getState().remote).canApply, false);

  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: null });
  api.operationImpl = async () => {
    throw new ProtocolValidationError('invalid operation', '$.phase');
  };
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'incompatible');
  assert.equal(controller.getState().pendingIntent?.mutation, 'apply');

  api.operationImpl = async () => null;
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'indeterminate');
  assert.equal(controller.getState().pendingIntent?.mutation, 'apply');

  api.operationImpl = async () => makeOperation({ id: plan.operation_id, plan_id: plan.id });
  await controller.refresh();
  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(state.pendingIntent, null);
  assert.equal(snapshotOf(state.remote)?.operation?.id, plan.operation_id);
});

test('apply reconciliation does not infer success from a generation change and preserves active work', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();

  const otherOperation = makeOperation({
    id: 'op-other',
    plan_id: 'plan-other',
    phase: 'applying',
    finished_at: null,
  });
  api.operationImpl = async () => null;
  api.statusImpl = async () =>
    baseStatus({
      installed: { version: '0.2.0', build_id: 'build-b', digest: 'b'.repeat(64) },
      pending_plan: null,
      operation: otherOperation,
    });
  await controller.refresh();

  const state = controller.getState();
  assert.equal(state.remote.kind, 'indeterminate');
  assert.equal(state.pendingIntent?.mutation, 'apply');
  const snapshot = snapshotOf(state.remote);
  assert.equal(
    snapshot?.operation?.id,
    otherOperation.id,
    'different active operation stays visible',
  );
  assert.equal(snapshot?.status.installed?.version, '0.2.0');
  assert.equal(systemAccess(state.remote).canApply, false);
});

test('cancel reconciliation presents a terminal operation for the plan as evidence', async () => {
  const api = fakeApi();
  const plan = makePlan();
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  api.cancelImpl = async () => {
    throw indeterminateError();
  };
  await controller.cancel();
  assert.equal(controller.getState().pendingIntent?.mutation, 'cancel');

  const terminal = makeOperation({
    id: plan.operation_id,
    plan_id: plan.id,
    phase: 'succeeded',
    finished_at: 1_700_000_050,
  });
  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: terminal });
  await controller.refresh();
  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(state.pendingIntent, null);
  assert.equal(snapshotOf(state.remote)?.operation?.phase, 'succeeded');
});

test('invalid apply result identity is rejected and marked indeterminate', async () => {
  for (const invalid of [
    makeOperation({ id: 'op-other', plan_id: 'plan-1' }),
    makeOperation({ id: 'op-1', plan_id: 'plan-other' }),
  ]) {
    const api = fakeApi();
    const plan = makePlan({ authorized_at: 1_700_000_050 });
    api.statusImpl = async () => baseStatus({ pending_plan: plan });
    const controller = new SystemController({ api, now: () => NOW_MS });
    await controller.refresh();
    api.applyImpl = async () => invalid;

    await controller.apply();
    const state = controller.getState();
    assert.equal(state.remote.kind, 'indeterminate');
    assert.equal(snapshotOf(state.remote)?.plan?.id, plan.id);
    assert.equal(state.operationId, plan.operation_id);
  }
});

test('a successful cancel reconciles without requiring an operation lookup', async () => {
  const api = fakeApi();
  const plan = makePlan();
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.cancelImpl = async () => {
    throw indeterminateError();
  };
  await controller.cancel();
  const indeterminate = controller.getState().remote;
  assert.equal(indeterminate.kind, 'indeterminate');
  assert.equal(indeterminate.kind === 'indeterminate' && indeterminate.intent?.mutation, 'cancel');

  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: null });
  api.operationImpl = async () => {
    throw new Error('operation lookup must not run for cancel');
  };
  await controller.refresh();

  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(snapshotOf(state.remote)?.plan, null);
  assert.equal(
    api.calls.some((call) => call.startsWith('operation:')),
    false,
    'cancel reconciliation must not depend on an operation lookup',
  );
});

test('a cancel whose plan is still present or conflicted stays indeterminate', async () => {
  const api = fakeApi();
  const plan = makePlan();
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.cancelImpl = async () => {
    throw indeterminateError();
  };
  await controller.cancel();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  await controller.refresh();
  assert.equal(
    controller.getState().remote.kind,
    'indeterminate',
    'a still-pending plan must not resolve an indeterminate cancel',
  );

  api.statusImpl = async () =>
    baseStatus({
      pending_plan: null,
      operation: makeOperation({ phase: 'applying', finished_at: null }),
    });
  await controller.refresh();
  assert.equal(
    controller.getState().remote.kind,
    'indeterminate',
    'a conflicting operation for the canceled plan must not resolve',
  );

  api.statusImpl = async () =>
    baseStatus({
      pending_plan: null,
      operation: makeOperation({ id: 'op-other', plan_id: 'plan-other' }),
    });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'fresh');
});

test('historical unrelated operations cannot resolve an indeterminate apply', async () => {
  const api = fakeApi();
  const plan = makePlan({ authorized_at: 1_700_000_050 });
  api.statusImpl = async () => baseStatus({ pending_plan: plan });
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  api.applyImpl = async () => {
    throw indeterminateError();
  };
  await controller.apply();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  const historical = makeOperation({ id: 'op-history', plan_id: 'plan-history' });
  api.operationImpl = async () => historical;
  api.statusImpl = async () => baseStatus({ pending_plan: null, operation: historical });
  await controller.refresh();
  assert.equal(controller.getState().remote.kind, 'indeterminate');

  api.operationImpl = async () => null;
  await controller.refresh();
  assert.equal(
    controller.getState().remote.kind,
    'indeterminate',
    'a historical status operation with the same generation must not resolve',
  );
});

test('reconnect during a mutation reconciles once after the mutation ends', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();
  const statusCallsBefore = api.calls.filter((call) => call === 'status').length;

  const gate = deferred<AdminCheckResult>();
  api.checkImpl = () => gate.promise;
  const mutation = controller.check();
  controller.disconnect('offline during mutation');
  const first = controller.reconnect();
  const second = controller.reconnect();
  assert.equal(first, second, 'reconnect notifications during a mutation share one reconcile');
  assert.equal(
    api.calls.filter((call) => call === 'status').length,
    statusCallsBefore,
    'reconnect must not overlap the in-flight mutation',
  );

  api.statusImpl = async () => baseStatus();
  gate.resolve(baseCheckResult());
  await mutation;
  await Promise.all([first, second]);

  const state = controller.getState();
  assert.equal(state.remote.kind, 'fresh');
  assert.equal(
    api.calls.filter((call) => call === 'status').length - statusCallsBefore,
    1,
    'exactly one reconciliation runs after the mutation ends',
  );
});

test('a queued read is revalidated and cannot run during a mutation', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  await controller.refresh();

  const pollDeferred = deferred<SystemStatus>();
  api.statusImpl = () => pollDeferred.promise;
  const poll = controller.refresh();
  const queued = controller.reconcile();
  assert.equal(api.calls.filter((call) => call === 'status').length, 2);

  const checkGate = deferred<AdminCheckResult>();
  api.checkImpl = () => checkGate.promise;
  const mutation = controller.check();

  pollDeferred.resolve(baseStatus({ installed: { version: '0.1.6', build_id: 'stale-build' } }));
  await poll;
  await queued;
  assert.equal(
    api.calls.filter((call) => call === 'status').length,
    2,
    'the queued read must abort instead of running during the mutation',
  );
  assert.equal(snapshotOf(controller.getState().remote)?.status.installed?.version, '0.1.7');

  api.statusImpl = async () => baseStatus();
  checkGate.resolve(baseCheckResult());
  await mutation;
  assert.equal(controller.getState().remote.kind, 'fresh');
  assert.equal(api.calls.filter((call) => call === 'status').length, 3);
});

test('refresh reuses an in-flight reconciliation and reconcile waits for an in-flight poll', async () => {
  const api = fakeApi();
  const controller = new SystemController({ api, now: () => NOW_MS });
  const reconcileDeferred = deferred<SystemStatus>();
  api.statusImpl = () => reconcileDeferred.promise;
  const reconcile = controller.reconcile();
  const refresh = controller.refresh();
  assert.equal(refresh, reconcile, 'polling refresh must reuse the in-flight reconciliation');
  assert.equal(api.calls.filter((call) => call === 'status').length, 1);
  reconcileDeferred.resolve(baseStatus());
  await Promise.all([reconcile, refresh]);
  assert.equal(api.calls.filter((call) => call === 'status').length, 1);
  assert.equal(controller.getState().remote.kind, 'fresh');

  const secondApi = fakeApi();
  const second = new SystemController({ api: secondApi, now: () => NOW_MS });
  const pollDeferred = deferred<SystemStatus>();
  secondApi.statusImpl = () => pollDeferred.promise;
  const poll = second.refresh();
  assert.equal(secondApi.calls.filter((call) => call === 'status').length, 1);

  const reconcileDeferred2 = deferred<SystemStatus>();
  let secondStatusStarted = false;
  secondApi.statusImpl = () => {
    secondStatusStarted = true;
    return reconcileDeferred2.promise;
  };
  const inReconcile = second.reconcile();
  assert.equal(secondStatusStarted, false, 'reconcile must not overlap the in-flight poll');

  pollDeferred.resolve(baseStatus({ installed: { version: '0.1.6', build_id: 'stale-build' } }));
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(secondStatusStarted, true);
  assert.equal(
    snapshotOf(second.getState().remote)?.status.installed?.version,
    undefined,
    'the stale poll reply must be discarded',
  );

  reconcileDeferred2.resolve(
    baseStatus({ installed: { version: '0.1.8', build_id: 'fresh-build' } }),
  );
  await inReconcile;
  await poll;
  assert.equal(snapshotOf(second.getState().remote)?.status.installed?.version, '0.1.8');
});
