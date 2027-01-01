import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import type { SystemRemoteState } from '../src/qam/system/types.ts';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { SystemPanel } = await import('../src/qam/system/panel.ts');

const baseStatus = {
  schema: 1,
  installed: { version: '0.1.7', build_id: 'build' },
  selected_channel: 'stable',
  available: { version: '0.1.8', channel: 'stable' },
  rollback_available: true,
  pinned: false,
  capabilities: ['qam-status-v2', 'qam-admin-v1'],
  qam: {
    surface: 'native' as const,
    phase: 'ready' as const,
    registered: true,
    mounted: true,
    visible: false,
  },
};

const plan = {
  schema: 1,
  id: 'plan-123',
  operation_id: 'operation-123',
  action: { kind: 'switch' as const, target: { kind: 'beta' as const } },
  from: { version: '0.1.7', build_id: 'build-a', digest: 'a'.repeat(64) },
  target: {
    version: '0.1.8',
    channel: 'beta',
    digest: 'b'.repeat(64),
    host_digest: 'c'.repeat(64),
  },
  source_generation: null,
  source_anchor: null,
  authorization: 'cli-only' as const,
  created_at: 1,
  expires_at: 2,
  authorized_at: null,
  consumed: false,
};

test('cli-only exposes channel controls and the exact external approval surface', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
      plan,
      planId: plan.id,
      authorizationCommand: 'sudo zerodeckctl admin authorize --plan plan-123',
    }),
  );
  assert.match(html, /Desktop Mode/);
  assert.match(html, /Stable/);
  assert.match(html, /Beta/);
  assert.match(html, /Install version/);
  assert.match(html, /Install preview/);
  assert.match(html, /Offline rollback/);
  assert.match(html, /admin authorize --plan plan-123/);
  assert.match(html, /Host digest/);
  assert.match(html, /Apply plan/);
  assert.match(html, /Cancel plan/);
});

test('a pending plan is restored from SystemStatus after a frontend reinjection', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: {
        ...baseStatus,
        admin_authorization: 'cli-only',
        pending_plan: plan,
      },
    }),
  );
  assert.match(html, /Plan details/);
  assert.match(html, /plan-123/);
  assert.match(html, /Host digest/);
});

test('polkit exposes the same actions without the Desktop Mode hint', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
    }),
  );
  assert.match(html, /Update channel/);
  assert.match(html, /Stable/);
  assert.doesNotMatch(html, /Desktop Mode/);
});

test('an active operation disables every mutating control', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
      operation: {
        schema: 1,
        id: 'op',
        plan_id: 'plan',
        action: { kind: 'upgrade' },
        phase: 'applying',
        started_at: 1,
      },
    }),
  );
  for (const label of [
    'Check for updates',
    'Update channel',
    'Stable',
    'Beta',
    'Offline rollback',
    'Install version',
    'Install preview',
  ]) {
    assert.match(
      html,
      new RegExp(`<button[^>]*disabled[^>]*>${label}</button>`),
      `${label} must be disabled while an operation is active`,
    );
  }
});

test('an active operation restored from SystemStatus survives a frontend reinjection', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: {
        ...baseStatus,
        admin_authorization: 'polkit',
        operation: {
          schema: 1,
          id: 'op',
          plan_id: 'plan',
          action: { kind: 'upgrade' },
          phase: 'reconnecting',
          started_at: 1,
        },
      },
    }),
  );
  assert.match(html, /Operation: reconnecting/);
  assert.match(html, /<button[^>]*disabled[^>]*>Update channel<\/button>/);
});

test('an operation with known progress is rendered as a bounded percentage', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
      operation: {
        schema: 1,
        id: 'op',
        plan_id: 'plan',
        action: { kind: 'upgrade' },
        phase: 'downloading',
        progress: 42,
        started_at: 1,
      },
    }),
  );
  assert.match(html, /42%/);
});

test('a command for another plan is not rendered', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
      plan,
      planId: plan.id,
      authorizationCommand: 'sudo zerodeckctl admin authorize --plan another-plan',
    }),
  );
  assert.doesNotMatch(html, /zerodeck-authorization-command/);
  assert.doesNotMatch(html, /Authorize in Desktop Mode/);
});

test('a pending plan locks plan creation but keeps apply and cancel available', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
      plan,
      planId: plan.id,
    }),
  );
  for (const label of [
    'Update channel',
    'Stable',
    'Beta',
    'Install version',
    'Install preview',
    'Uninstall',
  ]) {
    assert.match(
      html,
      new RegExp(`<button[^>]*disabled[^>]*>${label}</button>`),
      `${label} must be disabled while a plan is pending`,
    );
  }
  for (const label of ['Apply plan', 'Cancel plan']) {
    assert.match(
      html,
      new RegExp(`<button(?![^>]*disabled)[^>]*>${label}</button>`),
      `${label} must remain available`,
    );
  }
});

test('an out-of-range plan timestamp does not blank the panel', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
      plan: { ...plan, expires_at: Number.MAX_VALUE },
    }),
  );
  assert.match(html, /invalid date/);
  assert.match(html, /Plan details/);
});

test('the authorization hint is hidden until a real command exists', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
    }),
  );
  assert.doesNotMatch(html, /Authorize in Desktop Mode/);
  assert.doesNotMatch(html, /zerodeck-authorization-command/);
});

test('stale and disconnected snapshots display a warning and disable every privileged action', () => {
  for (const kind of ['stale', 'disconnected'] as const) {
    const html = renderToStaticMarkup(
      createElement(SystemPanel, {
        state: {
          kind,
          reason: 'transient failure',
          snapshot: {
            status: { ...baseStatus, admin_authorization: 'cli-only' },
            operation: null,
            plan,
            authorizationCommand: `sudo zerodeckctl admin authorize --plan ${plan.id}`,
          },
        },
      }),
    );
    assert.match(html, new RegExp(`data-state="${kind}"`));
    assert.match(html, /disabled/);
    assert.match(html, /Plan details/);
    for (const label of [
      'Check for updates',
      'Update channel',
      'Stable',
      'Beta',
      'Offline rollback',
      'Install version',
      'Install preview',
      'Apply plan',
      'Cancel plan',
      'Uninstall',
    ]) {
      assert.match(
        html,
        new RegExp(`<button[^>]*disabled[^>]*>${label}</button>`),
        `${label} must be disabled while ${kind}`,
      );
    }
  }
});

test('loading, incompatible and indeterminate states disable privileged actions', () => {
  const states: SystemRemoteState[] = [
    { kind: 'loading' },
    { kind: 'incompatible', reason: 'schema', snapshot: null },
    {
      kind: 'indeterminate',
      reason: 'outcome unknown',
      operationId: plan.operation_id,
      snapshot: {
        status: { ...baseStatus, admin_authorization: 'cli-only' },
        operation: null,
        plan,
        authorizationCommand: null,
      },
    },
  ];
  for (const state of states) {
    const html = renderToStaticMarkup(createElement(SystemPanel, { state }));
    assert.match(html, new RegExp(`data-state="${state.kind}"`));
    assert.match(html, /<button[^>]*disabled[^>]*>Check for updates<\/button>/);
    if (state.kind === 'indeterminate') {
      assert.match(html, /<button[^>]*disabled[^>]*>Apply plan<\/button>/);
      assert.match(html, /<button[^>]*disabled[^>]*>Cancel plan<\/button>/);
    }
  }
});

test('explicit null operations and plans are not revived from the status snapshot', () => {
  const statusWithStaleFields = {
    ...baseStatus,
    admin_authorization: 'polkit' as const,
    operation: {
      schema: 1,
      id: 'old-op',
      plan_id: plan.id,
      action: { kind: 'upgrade' as const },
      phase: 'applying' as const,
      started_at: 1,
    },
    pending_plan: plan,
  };
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: statusWithStaleFields,
      operation: null,
      plan: null,
      planId: plan.id,
      authorizationCommand: null,
    }),
  );
  assert.doesNotMatch(html, /zerodeck-operation/);
  assert.doesNotMatch(html, /Plan details/);
  assert.doesNotMatch(html, /Apply plan/);
  assert.doesNotMatch(html, /Cancel plan/);
});
