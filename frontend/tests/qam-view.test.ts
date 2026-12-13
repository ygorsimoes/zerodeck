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

test('diagnostics report SteamOS, the Steam client and an ESM client without false error', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      installed: { version: '0.1.2', build_id: 'dev', safe_mode: false, python_host_ready: true },
      steamEnvironment: {
        os: { id: 'steamos', version_id: '3.9.5', build_id: '20261023.100' },
        client_channel: 'beta',
        client_running: true,
        cef_marker: 'absent',
      },
      steamStrategy: 'esm',
      now: 1_700_000_100_000,
    }),
  );
  assert.match(html, /Sistema: SteamOS 3\.9\.5 \(20261023\.100\)/);
  assert.match(html, /Cliente Steam: beta · em execução/);
  assert.match(html, /Depuração CEF: desativada/);
  assert.match(html, /Integração Steam: active · esm/);
  assert.match(html, /ES modules nativos/);
  assert.doesNotMatch(html, /class="zerodeck-qam-error"/);
  assert.match(html, /button\[aria-selected="true"\]/);
  assert.doesNotMatch(html, /button\[aria-pressed="true"\]/);

  const errored = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      steamStrategy: 'esm',
      steamBootstrapError: 'React missing from ESM',
    }),
  );
  assert.match(errored, /<p class="zerodeck-qam-error">React missing from ESM<\/p>/);
});

test('an invalid CEF marker is reported as invalid, not unknown', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      steamEnvironment: { client_running: true, cef_marker: 'invalid' },
      now: 1_700_000_100_000,
    }),
  );
  assert.match(html, /Depuração CEF: inválida/);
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
  assert.match(html, /Não é possível confirmar que a versão está atualizada/);
  assert.match(html, /vencido/i);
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

function systemHtml(update: unknown, now = 1_800_000_000_000) {
  return renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      tab: 'system',
      plugins: [],
      installed: { version: '0.1.2', build_id: 'dev', safe_mode: false, python_host_ready: true },
      update: update as never,
      now,
    }),
  );
}

test('an available release names its version and channel', () => {
  const html = systemHtml({
    outcome: 'available',
    checked_at: 1_700_000_000,
    channel: 'stable',
    valid_until: 1_900_000_000,
    available: { version: '0.3.0', digest: 'd'.repeat(64), channel: 'stable' },
    failure: null,
  });
  assert.match(html, /Versão 0\.3\.0 disponível no canal stable/);
  assert.match(html, /prepare o plano no painel e autorize/);
});

test('a failed check names the coarse reason', () => {
  const html = systemHtml({
    outcome: 'failed',
    checked_at: 1_700_000_000,
    channel: 'stable',
    failure: 'unreachable',
  });
  assert.match(html, /A última verificação falhou \(canal inacessível\)/);
  assert.doesNotMatch(html, /versão mais recente/);
});

test('an unreachable daemon is reported without claiming currency', () => {
  const html = systemHtml(null);
  assert.match(html, /Status de atualização indisponível/);
  assert.doesNotMatch(html, /versão mais recente/);
});

test('up to date without an expiry is not presented as confirmed', () => {
  const html = systemHtml({
    outcome: 'up_to_date',
    checked_at: 1_700_000_000,
    channel: 'stable',
    valid_until: null,
    failure: null,
  });
  assert.match(html, /validade/i);
  assert.doesNotMatch(html, /Você está na versão mais recente/);
});

test('a device clock before the check cannot confirm currency', () => {
  const html = systemHtml(
    {
      outcome: 'up_to_date',
      checked_at: 1_800_000_000,
      channel: 'stable',
      valid_until: 1_900_000_000,
      failure: null,
    },
    1_700_000_000_000,
  );
  assert.match(html, /relógio/i);
  assert.doesNotMatch(html, /Você está na versão mais recente/);
});

test('an out-of-range timestamp does not take down the panel', () => {
  const html = systemHtml({
    outcome: 'up_to_date',
    checked_at: 1e20,
    channel: 'stable',
    valid_until: 1_900_000_000,
    failure: null,
  });
  assert.match(html, /data desconhecida/);
});
