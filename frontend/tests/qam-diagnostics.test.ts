import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { DiagnosticsPanel } from '../src/qam/diagnostics/panel.ts';

const base = {
  open: true,
  errors: [],
  cefState: 'active',
  plugins: [],
  onToggleOpen: () => {},
  onSelect: () => {},
  onTogglePlugin: () => {},
  onReload: () => {},
};

test('diagnostics separates daemon health from Steam integration', () => {
  const html = renderToStaticMarkup(
    createElement(DiagnosticsPanel, {
      ...base,
      installed: { version: '0.1.7', build_id: 'dev', safe_mode: false, python_host_ready: true },
      steamEnvironment: {
        os: { id: 'steamos', version_id: '3.9.5', build_id: '20261023.100' },
        client_channel: 'beta',
        client_running: true,
        cef_marker: 'absent',
      },
    }),
  );
  assert.match(html, /Daemon: connected · v0\.1\.7/);
  assert.match(html, /System: SteamOS 3\.9\.5 \(20261023\.100\)/);
  assert.match(html, /Steam client: beta · running/);
  assert.match(html, /CEF debugging: disabled/);
});
