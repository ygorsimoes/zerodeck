import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { SystemPanel } from '../src/qam/system/panel.ts';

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
  assert.match(html, /Instalar versão/);
  assert.match(html, /Instalar preview/);
  assert.match(html, /Rollback offline/);
  assert.match(html, /admin authorize --plan plan-123/);
  assert.match(html, /Digest do host/);
  assert.match(html, /Aplicar plano/);
  assert.match(html, /Cancelar plano/);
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
  assert.match(html, /Detalhes do plano/);
  assert.match(html, /plan-123/);
  assert.match(html, /Digest do host/);
});

test('polkit exposes the same actions without the Desktop Mode hint', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
    }),
  );
  assert.match(html, /Atualizar canal/);
  assert.match(html, /Stable/);
  assert.doesNotMatch(html, /Desktop Mode/);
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
