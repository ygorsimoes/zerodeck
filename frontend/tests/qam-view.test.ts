import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { QamView } from '../src/qam/view.ts';

const baseProps = {
  selected: 'Demo',
  errors: [],
  cefState: 'active',
  onToggleOpen: () => {},
  onSelect: () => {},
  onTogglePlugin: () => {},
  onReload: () => {},
};

test('closed QAM renders only the ZeroDeck toggle', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: false,
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
    }),
  );
  assert.match(html, /zerodeck-qam-toggle/);
  assert.doesNotMatch(html, /data-testid="zerodeck-qam-panel"/);
});

test('open QAM lists plugins, selected content, state and CEF health', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      plugins: [
        {
          name: 'Demo',
          version: '1.0',
          state: 'Running',
          disabled: false,
          content: 'Demo panel content',
        },
        { name: 'Off', version: '2.0', state: 'Stopped', disabled: true },
      ],
    }),
  );
  assert.match(html, /zerodeck-qam-panel/);
  assert.match(html, /Demo panel content/);
  assert.match(html, /Back to plugins/);
  assert.match(html, /Steam: active/);
});

test('plugin load errors and disabled state are visible', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Broken',
      plugins: [
        {
          name: 'Broken',
          version: '1.0',
          state: 'Failed',
          disabled: false,
          error: 'import failed',
        },
      ],
      errors: [{ name: 'Broken', error: 'import failed' }],
    }),
  );
  assert.match(html, /Frontend failed: import failed/);
  assert.match(html, /zerodeck-qam-errors/);
});

test('backend and frontend failures are labelled separately', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Broken',
      plugins: [
        {
          name: 'Broken',
          version: '1.0',
          state: 'Failed',
          disabled: false,
          error: 'import failed',
          failureReason: 'root plugin tree is writable',
        },
      ],
    }),
  );
  assert.match(html, /Backend failed: root plugin tree is writable/);
  assert.match(html, /Frontend failed: import failed/);
});

test('an action in progress disables its buttons', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      busy: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
    }),
  );
  assert.match(html, /disabled=""/);
  assert.match(html, /Working…/);
});

test('a failed action reports its error in the panel', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
      actionError: { name: 'Demo', message: 'CallTimeoutError: plugin call timed out' },
    }),
  );
  assert.match(html, /data-testid="zerodeck-action-error"/);
  assert.match(html, /Demo: CallTimeoutError: plugin call timed out/);
});

test('ordering buttons move the selected plugin', () => {
  const moves: Array<[string, number]> = [];
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [
        { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
        { name: 'Other', version: '1.0', state: 'Running', disabled: false },
      ],
      onMove: (name: string, direction: -1 | 1) => {
        moves.push([name, direction]);
      },
    }),
  );
  assert.match(html, /aria-label="Move Demo up"/);
  assert.match(html, /aria-label="Move Demo down"/);
  assert.deepEqual(moves, []);
});

test('worker resources are shown for the selected plugin', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
      health: {
        Demo: {
          name: 'Demo',
          state: 'Running',
          pid: 42,
          rss_bytes: 44 * 1024 * 1024,
          cpu_seconds: 3.14,
        },
      },
    }),
  );
  assert.match(html, /data-testid="zerodeck-plugin-health"/);
  assert.match(html, /44 MB · 3\.1s CPU/);
});

test('the ZeroDeck area works without plugins and reports the last check', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      selected: undefined,
      installed: {
        version: '0.1.2',
        build_id: 'dev',
        safe_mode: false,
        python_host_ready: true,
      },
      update: {
        outcome: 'up_to_date',
        checked_at: 1_700_000_000,
        channel: 'stable',
        valid_until: 1_900_000_000,
        available: null,
        failure: null,
      },
      now: 1_700_000_100_000,
    }),
  );
  assert.match(html, /Atualizações/);
  assert.match(html, /Você está na versão mais recente do canal stable/);
  assert.match(html, /Diagnóstico/);
  assert.match(html, /Host Python: pronto/);
  assert.doesNotMatch(html, /No plugins installed/);
});

test('an expired update result is never presented as current', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      installed: { version: '0.1.2', build_id: 'dev', safe_mode: false, python_host_ready: true },
      update: {
        outcome: 'up_to_date',
        checked_at: 1_700_000_000,
        channel: 'stable',
        valid_until: 1_700_000_100,
        available: null,
        failure: null,
      },
      now: 1_900_000_000_000,
    }),
  );
  assert.match(html, /A última verificação está vencida/);
  assert.doesNotMatch(html, /Você está na versão mais recente/);
});

test('a missing check never claims the version is current', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      installed: { version: '0.1.2', build_id: 'dev', safe_mode: false, python_host_ready: true },
      update: { outcome: 'never' },
    }),
  );
  assert.match(html, /Nenhuma verificação registrada/);
  assert.doesNotMatch(html, /versão mais recente/);
});

test('an unreadable check is reported as unavailable', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      update: { outcome: 'unreadable' },
    }),
  );
  assert.match(html, /Não foi possível ler a última verificação/);
});

test('the plugin list shows state and opens management on selection', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: undefined,
      plugins: [
        { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
        { name: 'Off', version: '2.0', state: 'Stopped', disabled: true },
      ],
    }),
  );
  assert.match(html, /data-testid="zerodeck-plugin-list"/);
  assert.match(html, /Desativado/);
  assert.doesNotMatch(html, /data-testid="zerodeck-qam-plugin"/);

  const detail = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
    }),
  );
  assert.match(detail, /<summary>Gerenciar<\/summary>/);
  assert.match(detail, /aria-label="Back to plugins"/);
});

test('ordering stops at the edges of the list', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [
        { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
        { name: 'Other', version: '1.0', state: 'Running', disabled: false },
      ],
      onMove: () => {},
    }),
  );
  assert.match(html, /aria-label="Move Demo up" disabled=""/);
  assert.doesNotMatch(html, /aria-label="Move Demo down" disabled=""/);
});
