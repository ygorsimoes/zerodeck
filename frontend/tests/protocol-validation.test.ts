import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

import {
  ProtocolValidationError,
  parseAdminAction,
  parseAdminCancelResult,
  parseAdminCheckResult,
  parseAdminOperation,
  parseAdminPlan,
  parseCefMarkerState,
  parseCefStatus,
  parseCefStatusReply,
  parsePluginHealthEntries,
  parsePluginHealthEntry,
  parsePluginState,
  parsePluginSummaries,
  parsePluginSummary,
  parseQamPhase,
  parseQamStatus,
  parseReleaseTarget,
  parseSystemStatus,
  parseUpdateCheckReport,
  parseUpdateStatus,
  parseUpdateStatusReply,
} from '../src/protocol/validation.ts';

function fixture(name: string): unknown {
  const raw = readFileSync(new URL(`./fixtures/protocol/${name}`, import.meta.url), 'utf8');
  return JSON.parse(raw);
}

function cloneFixture<T>(name: string): T {
  return structuredClone(fixture(name)) as T;
}

function rejects(parser: () => unknown, message?: string): ProtocolValidationError {
  let caught: unknown;
  try {
    parser();
  } catch (error: unknown) {
    caught = error;
  }
  assert.ok(
    caught instanceof ProtocolValidationError,
    `expected ProtocolValidationError${message ? `: ${message}` : ''}`,
  );
  assert.equal(caught.name, 'ProtocolValidationError');
  assert.equal(caught.code, 'ProtocolValidationError');
  return caught;
}

test('serialized administration fixtures validate and reject empty objects', () => {
  const plan = parseAdminPlan(fixture('admin_plan.json'));
  assert.equal(plan.schema, 1);
  assert.equal(plan.action.kind, 'switch');
  assert.equal(plan.target?.preview?.scope, 'full');
  assert.equal(plan.authorized_at, 1_700_000_010);

  const minimal = parseAdminPlan(fixture('admin_plan_minimal.json'));
  assert.equal(minimal.action.kind, 'check_updates');
  assert.equal(minimal.from, null);
  assert.equal(minimal.target, null);

  const missing = parseAdminPlan(fixture('admin_plan_missing_options.json'));
  assert.equal(missing.action.kind, 'check_updates');
  assert.equal(missing.from, undefined);
  assert.equal(missing.target, undefined);
  assert.equal(missing.authorized_at, undefined);
  assert.equal(missing.consumed, false);

  const operation = parseAdminOperation(fixture('admin_operation.json'));
  assert.equal(operation.phase, 'downloading');
  assert.equal(operation.progress, 42);
  assert.equal(operation.finished_at, null);

  const check = parseAdminCheckResult(fixture('admin_check_result.json'));
  assert.equal(check.update.outcome, 'available');
  assert.equal(check.operation?.phase, 'succeeded');

  const cancel = parseAdminCancelResult(fixture('cancel_result.json'));
  assert.equal(cancel.cancelled, true);

  for (const parser of [
    parseAdminPlan,
    parseAdminOperation,
    parseAdminCheckResult,
    parseAdminCancelResult,
  ]) {
    rejects(() => parser({}), '{} must be rejected');
  }
  rejects(() => parseAdminCheckResult({ update: {} }));
  rejects(() => parseAdminCancelResult({}));
  rejects(() => parseAdminCancelResult({ cancelled: 'yes' }));
});

test('SystemStatus validates full shape, optional nulls and rejects unknown schemas/enums', () => {
  const status = parseSystemStatus(fixture('system_status.json'));
  assert.equal(status.schema, 1);
  assert.equal(status.qam.phase, 'ready');
  assert.equal(status.pending_plan?.id, '7a2c9f15-3b62-4f1e-9f3a-45c2b6d8a1e4');
  assert.equal(status.capabilities.includes('qam-admin-v1'), true);

  const nulls = parseSystemStatus(fixture('system_status_null_options.json'));
  assert.equal(nulls.installed, null);
  assert.equal(nulls.operation, null);
  assert.equal(nulls.qam.surface, 'none');

  rejects(() => parseSystemStatus({}), '{} must be rejected');
  rejects(() => parseSystemStatus({ ...cloneFixture<object>('system_status.json'), schema: 2 }));
  rejects(() =>
    parseSystemStatus({
      ...cloneFixture<object>('system_status.json'),
      admin_authorization: 'sudo',
    }),
  );
  rejects(() =>
    parseSystemStatus({
      ...cloneFixture<object>('system_status.json'),
      qam: {
        surface: 'native',
        phase: 'mystery',
        registered: true,
        mounted: true,
        visible: true,
      },
    }),
  );
  rejects(() =>
    parseSystemStatus({
      ...cloneFixture<object>('system_status.json'),
      qam: { surface: 'native' },
    }),
  );

  const missingField = cloneFixture<Record<string, unknown>>('system_status.json');
  delete missingField.qam;
  rejects(() => parseSystemStatus(missingField));
});

test('AdminAction and ReleaseTarget reject unknown variants, missing channels and invalid previews', () => {
  const missing = parseAdminAction(fixture('admin_action_check_updates_missing_channel.json'));
  assert.deepEqual(missing, { kind: 'check_updates' });

  const exact = parseAdminAction(fixture('admin_action_switch_exact.json'));
  assert.deepEqual(exact, { kind: 'switch', target: { kind: 'exact_version', version: 'v0.1.8' } });

  assert.deepEqual(parseReleaseTarget({ kind: 'stable' }), { kind: 'stable' });
  assert.deepEqual(parseReleaseTarget({ kind: 'preview', pr: 123, full: true }), {
    kind: 'preview',
    pr: 123,
    full: true,
  });

  rejects(() => parseAdminAction({ kind: 'exec', command: 'rm -rf /' }));
  rejects(() => parseAdminAction({ kind: 'upgrade', channel: 'nightly' }));
  rejects(() => parseAdminAction({ kind: 'switch' }));
  rejects(() => parseReleaseTarget({ kind: 'url', url: 'https://evil.example' }));
  rejects(() => parseReleaseTarget({ kind: 'preview', pr: 0, full: false }));
  rejects(() => parseReleaseTarget({ kind: 'exact_version', version: '../main' }));
  rejects(() => parseAdminAction({}));
});

test('UpdateStatus and update_status replies validate installed identity, outcomes and schemas', () => {
  const available = parseUpdateStatus(fixture('update_status_available.json'));
  assert.equal(available.outcome, 'available');
  assert.equal(available.available?.version, '0.2.0');
  const failed = parseUpdateStatus(fixture('update_status_failed.json'));
  assert.equal(failed.outcome, 'failed');
  assert.equal(failed.failure, 'unreachable');

  const reply = parseUpdateStatusReply(fixture('update_status_reply.json'));
  assert.equal(reply.installed.safe_mode, true);
  assert.equal(reply.update.outcome, 'available');

  const never = parseUpdateStatusReply(fixture('update_status_reply_never.json'));
  assert.deepEqual(never.update, { outcome: 'never' });
  const unreadable = parseUpdateStatusReply(fixture('update_status_reply_unreadable.json'));
  assert.deepEqual(unreadable.update, { outcome: 'unreadable' });
  assert.deepEqual(parseUpdateCheckReport({ outcome: 'never' }), { outcome: 'never' });

  rejects(() => parseUpdateStatus({}));
  rejects(() => parseUpdateStatusReply({}));
  rejects(() => parseUpdateCheckReport({}));
  rejects(() =>
    parseUpdateStatus({ ...cloneFixture<object>('update_status_available.json'), schema: 2 }),
  );
  rejects(() =>
    parseUpdateStatus({
      ...cloneFixture<object>('update_status_available.json'),
      outcome: 'never',
    }),
  );
  rejects(() =>
    parseUpdateStatus({
      ...cloneFixture<object>('update_status_available.json'),
      outcome: 'mystery',
    }),
  );
  rejects(() =>
    parseUpdateStatus({
      ...cloneFixture<object>('update_status_available.json'),
      failure: 'bogus',
    }),
  );
  rejects(() => parseUpdateStatusReply({ installed: {}, update: { outcome: 'never' } }));
});

test('plugin summaries validate states, static compatibility and reject unknown states', () => {
  const running = parsePluginSummary(fixture('plugin_summary_running.json'));
  assert.equal(running.state, 'Running');
  assert.equal(running.load_type, 1);

  const staticSummary = parsePluginSummary(fixture('plugin_summary_static.json'));
  assert.equal(staticSummary.state, 'Stopped');
  assert.notEqual(staticSummary.state, 'Running');
  assert.equal(staticSummary.passive, false);
  assert.equal(Object.hasOwn(staticSummary, 'failure_reason'), true);

  const summaries = parsePluginSummaries(fixture('plugin_summaries_all_states.json'));
  assert.deepEqual(
    summaries.map((summary) => summary.state),
    ['Stopped', 'Starting', 'Running', 'BackingOff', 'Failed', 'Stopping'],
  );

  const entries = parsePluginHealthEntries(fixture('plugin_health_entries.json'));
  assert.equal(entries[0]?.state, 'Running');
  assert.equal(entries[0]?.pid, 4321);
  assert.equal(entries[1]?.cpu_seconds, null);
  parsePluginHealthEntry(entries[1]);

  rejects(() => parsePluginSummary({}));
  rejects(() => parsePluginState('Mystery'));
  rejects(() =>
    parsePluginSummary({
      ...cloneFixture<object>('plugin_summary_running.json'),
      state: 'Mystery',
    }),
  );
  rejects(() => parsePluginSummary({ name: 'Legacy', load_type: 0, disabled: false }));
  rejects(() =>
    parsePluginSummary({
      ...cloneFixture<object>('plugin_summary_running.json'),
      load_type: 2,
    }),
  );
  rejects(() =>
    parsePluginHealthEntry({
      ...cloneFixture<object>('plugin_health_entries.json'),
      state: 'Mystery',
    }),
  );
  const unknownHealth = [
    { name: 'Broken', state: 'Mystery', pid: null, rss_bytes: null, cpu_seconds: null },
  ];
  rejects(() => parsePluginHealthEntries(unknownHealth));
});

test('CEF status replies validate nested maps, enums, environment and null options', () => {
  const full = parseCefStatusReply(fixture('cef_status.json'));
  assert.equal(full.state, 'active');
  assert.equal(full.qam.phase, 'ready');
  assert.equal(full.client.runtime, 'ready');
  assert.equal(full.last_failure?.code, 'bootstrap_failed');
  assert.equal(full.environment?.cef_marker, 'present');
  assert.equal(full.environment?.os?.version_id, '3.9.5');
  parseCefStatus(fixture('cef_status.json'));

  const minimal = parseCefStatusReply(fixture('cef_status_minimal.json'));
  assert.equal(minimal.state, 'waiting_for_steam');
  assert.equal(minimal.qam.phase, 'waiting');
  assert.equal(minimal.environment, undefined);
  assert.equal(minimal.retry_in_ms, null);

  rejects(() => parseCefStatus({}));
  rejects(() =>
    parseCefStatusReply({ ...cloneFixture<object>('cef_status.json'), state: 'bogus' }),
  );
  rejects(() =>
    parseCefStatusReply({
      ...cloneFixture<object>('cef_status.json'),
      qam: {
        ...(cloneFixture<Record<string, unknown>>('cef_status.json').qam as object),
        phase: 'bogus',
      },
    }),
  );
  rejects(() =>
    parseCefStatusReply({
      ...cloneFixture<object>('cef_status.json'),
      environment: { client_running: true, cef_marker: 'bogus' },
    }),
  );
  rejects(() => parseCefMarkerState('bogus'));
  rejects(() => parseQamPhase('running'));
  rejects(() =>
    parseQamStatus({
      surface: 'native',
      phase: 'ready',
      registered: true,
      mounted: true,
      visible: true,
      reason: 5,
    }),
  );
});

test('unsafe u64 numbers are rejected while safe integers pass', () => {
  const maxFixture = fixture('admin_plan_u64_max.json') as { created_at: number };
  assert.equal(Number.isSafeInteger(maxFixture.created_at), false);
  rejects(() => parseAdminPlan(maxFixture), 'u64::MAX cannot be represented safely in JS');

  const safe = cloneFixture<Record<string, unknown>>('admin_plan_minimal.json');
  safe.created_at = Number.MAX_SAFE_INTEGER;
  safe.expires_at = Number.MAX_SAFE_INTEGER;
  assert.equal(parseAdminPlan(safe).created_at, Number.MAX_SAFE_INTEGER);

  const unsafe = cloneFixture<Record<string, unknown>>('admin_plan_minimal.json');
  unsafe.created_at = Number.MAX_SAFE_INTEGER + 1;
  rejects(() => parseAdminPlan(unsafe));
});

test('missing required fields and wrong nested shapes are rejected', () => {
  const plan = cloneFixture<Record<string, unknown>>('admin_plan_minimal.json');
  delete plan.id;
  rejects(() => parseAdminPlan(plan));

  const planMissingConsumed = cloneFixture<Record<string, unknown>>('admin_plan_minimal.json');
  delete planMissingConsumed.consumed;
  rejects(() => parseAdminPlan(planMissingConsumed));

  const check = cloneFixture<Record<string, unknown>>('admin_check_result.json');
  delete check.update;
  rejects(() => parseAdminCheckResult(check));

  const operation = cloneFixture<Record<string, unknown>>('admin_operation.json');
  operation.progress = 300;
  rejects(() => parseAdminOperation(operation));

  const summary = cloneFixture<Record<string, unknown>>('plugin_summary_running.json');
  delete summary.passive;
  rejects(() => parsePluginSummary(summary));

  const missingLoadable = cloneFixture<Record<string, unknown>>('plugin_summary_running.json');
  delete missingLoadable.loadable;
  rejects(() => parsePluginSummary(missingLoadable));

  const reply = cloneFixture<Record<string, unknown>>('update_status_reply.json');
  delete (reply.installed as Record<string, unknown>).build_id;
  rejects(() => parseUpdateStatusReply(reply));
});
