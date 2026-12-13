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

test('cli-only prepares a plan but requires an external Desktop Mode approval', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'cli-only' },
    }),
  );
  assert.match(html, /Desktop Mode/);
  assert.match(html, /admin authorize --plan/);
  assert.match(html, /Preparar atualização/);
  assert.doesNotMatch(html, /Aplicar plano/);
});

test('polkit exposes the privileged actions', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
    }),
  );
  assert.match(html, /Preparar atualização/);
  assert.doesNotMatch(html, /Desktop Mode/);
});

test('a stored plan exposes apply and cancel controls', () => {
  const html = renderToStaticMarkup(
    createElement(SystemPanel, {
      status: { ...baseStatus, admin_authorization: 'polkit' },
      planId: 'plan-123',
    }),
  );
  assert.match(html, /Aplicar plano/);
  assert.match(html, /Cancelar plano/);
  assert.match(html, /plan-123/);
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
