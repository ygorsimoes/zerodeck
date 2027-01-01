import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { act, createElement, useState } from 'react';

import { JSDOM } from 'jsdom';
import { renderToStaticMarkup } from 'react-dom/server';

const { QamView } = await import('../src/qam/view.ts');
import type { SystemStatus } from '../src/qam/system/types.ts';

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

test('an action in progress reports busy without natively disabling controls', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      busy: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
    }),
  );
  assert.match(html, /aria-busy="true"/);
  assert.match(html, /aria-disabled="true"/);
  assert.doesNotMatch(html, /\sdisabled=""/);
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
  assert.match(html, /Updates/);
  assert.match(html, /You are on the latest version of the stable channel/);
  assert.match(html, /Diagnostics/);
  assert.match(html, /Python host: ready/);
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
  assert.match(html, /System: SteamOS 3\.9\.5 \(20261023\.100\)/);
  assert.match(html, /Steam client: beta · running/);
  assert.match(html, /CEF debugging: disabled/);
  assert.match(html, /Steam integration: active · esm/);
  assert.match(html, /native ES modules/);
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
  assert.match(html, /CEF debugging: invalid/);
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
  assert.match(html, /Cannot confirm that the version is up to date/);
  assert.match(html, /expired/i);
  assert.doesNotMatch(html, /You are on the latest version/);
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
  assert.match(html, /No check recorded/);
  assert.doesNotMatch(html, /latest version/);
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
  assert.match(html, /Could not read the last check/);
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
  assert.match(html, /Disabled/);
  assert.doesNotMatch(html, /data-testid="zerodeck-qam-plugin"/);

  const detail = renderToStaticMarkup(
    createElement(QamView, {
      ...baseProps,
      open: true,
      selected: 'Demo',
      plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
    }),
  );
  assert.match(detail, /<summary>Manage<\/summary>/);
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
  assert.match(html, /Version 0\.3\.0 available on the stable channel/);
  assert.match(html, /prepare the plan in the panel and authorize/);
});

test('a failed check names the coarse reason', () => {
  const html = systemHtml({
    outcome: 'failed',
    checked_at: 1_700_000_000,
    channel: 'stable',
    failure: 'unreachable',
  });
  assert.match(html, /The last check failed \(channel unreachable\)/);
  assert.doesNotMatch(html, /latest version/);
});

test('an unreachable daemon is reported without claiming currency', () => {
  const html = systemHtml(null);
  assert.match(html, /Update status unavailable/);
  assert.doesNotMatch(html, /latest version/);
});

test('up to date without an expiry is not presented as confirmed', () => {
  const html = systemHtml({
    outcome: 'up_to_date',
    checked_at: 1_700_000_000,
    channel: 'stable',
    valid_until: null,
    failure: null,
  });
  assert.match(html, /validity/i);
  assert.doesNotMatch(html, /You are on the latest version/);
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
  assert.match(html, /clock/i);
  assert.doesNotMatch(html, /You are on the latest version/);
});

test('an out-of-range timestamp does not take down the panel', () => {
  const html = systemHtml({
    outcome: 'up_to_date',
    checked_at: 1e20,
    channel: 'stable',
    valid_until: 1_900_000_000,
    failure: null,
  });
  assert.match(html, /unknown date/);
});

function installDom(): JSDOM {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
    ['HTMLButtonElement', dom.window.HTMLButtonElement],
    ['HTMLInputElement', dom.window.HTMLInputElement],
    ['Event', dom.window.Event],
    ['CustomEvent', dom.window.CustomEvent],
    ['KeyboardEvent', dom.window.KeyboardEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  return dom;
}

const freshSystemStatus: SystemStatus = {
  schema: 1,
  installed: { version: '0.1.7', build_id: 'build' },
  selected_channel: 'stable',
  available: null,
  rollback_available: false,
  pinned: false,
  preview: null,
  operation: null,
  pending_plan: null,
  qam: { surface: 'overlay', phase: 'degraded', registered: false, mounted: true, visible: true },
  admin_authorization: 'polkit',
  capabilities: ['qam-status-v2', 'qam-admin-v1'],
};

test('focus follows selection, Back, removal and an emptied list without stealing on updates', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  type TestPlugin = {
    name: string;
    version: string;
    state: string;
    disabled: boolean;
  };
  const initialPlugins: TestPlugin[] = [
    { name: 'Alpha', version: '1.0', state: 'Running', disabled: false },
    { name: 'Beta', version: '1.0', state: 'Running', disabled: false },
  ];
  let setPluginsRef!: (updater: (previous: TestPlugin[]) => TestPlugin[]) => void;
  let setTickRef!: (updater: (previous: number) => number) => void;
  function Harness() {
    const [selected, setSelected] = useState<string | undefined>();
    const [plugins, setPlugins] = useState<TestPlugin[]>(initialPlugins);
    const [tick, setTick] = useState(0);
    setPluginsRef = setPlugins;
    setTickRef = setTick;
    return createElement(QamView, {
      ...baseProps,
      open: true,
      selected,
      plugins,
      now: tick,
      onSelect: setSelected,
      onBack: () => setSelected(undefined),
      onUninstall: () => {},
    });
  }
  try {
    await act(async () => {
      root.render(createElement(Harness));
    });
    const doc = dom.window.document;
    const alphaRow = doc.querySelector<HTMLButtonElement>('[data-plugin-name="Alpha"] button');
    assert.ok(alphaRow, 'plugin rows expose data-plugin-name');

    alphaRow.focus();
    await act(async () => {
      setTickRef((previous) => previous + 1);
    });
    assert.equal(doc.activeElement, alphaRow, 'a poll/health update must not steal row focus');

    await act(async () => {
      alphaRow.click();
    });
    assert.equal(
      doc.activeElement?.getAttribute('aria-label'),
      'Back to plugins',
      'selecting a plugin focuses the detail Back control',
    );

    const back = doc.querySelector<HTMLButtonElement>('[aria-label="Back to plugins"]');
    assert.ok(back);
    await act(async () => {
      back.click();
    });
    const restoredAlpha = doc.querySelector<HTMLButtonElement>('[data-plugin-name="Alpha"] button');
    assert.equal(doc.activeElement, restoredAlpha, 'Back restores focus to the selected row');

    const betaRow = doc.querySelector<HTMLButtonElement>('[data-plugin-name="Beta"] button');
    assert.ok(betaRow);
    await act(async () => {
      betaRow.click();
    });
    await act(async () => {
      setPluginsRef((plugins) => plugins.filter((plugin) => plugin.name !== 'Beta'));
    });
    assert.equal(
      doc.activeElement?.closest('[data-plugin-name]')?.getAttribute('data-plugin-name'),
      'Alpha',
      'removing the selected plugin focuses the neighboring row',
    );

    await act(async () => {
      setPluginsRef(() => []);
    });
    assert.equal(
      doc.activeElement?.getAttribute('data-testid'),
      'zerodeck-plugin-empty',
      'emptying the list focuses its empty state',
    );
    assert.equal(doc.activeElement?.getAttribute('tabindex'), '-1');
  } finally {
    await act(async () => {
      root.unmount();
    });
  }
});

test('tab activation keeps focus on the tab and programmatic switches focus the heading', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  let setTabRef!: (tab: 'plugins' | 'system') => void;
  function Harness() {
    const [tab, setTab] = useState<'plugins' | 'system'>('plugins');
    setTabRef = setTab;
    return createElement(QamView, {
      ...baseProps,
      open: true,
      tab,
      selected: undefined,
      plugins: [],
      onOpenTab: setTab,
    });
  }
  try {
    await act(async () => {
      root.render(createElement(Harness));
    });
    const doc = dom.window.document;
    const pluginsTab = doc.querySelector<HTMLButtonElement>('#zerodeck-tab-plugins');
    const systemTab = doc.querySelector<HTMLButtonElement>('#zerodeck-tab-system');
    assert.ok(pluginsTab && systemTab);
    assert.equal(pluginsTab.getAttribute('aria-controls'), 'zerodeck-tabpanel-plugins');
    assert.equal(systemTab.getAttribute('aria-controls'), 'zerodeck-tabpanel-system');
    const pluginsPanel = doc.querySelector('#zerodeck-tabpanel-plugins');
    assert.equal(pluginsPanel?.getAttribute('role'), 'tabpanel');
    assert.equal(pluginsPanel?.getAttribute('aria-labelledby'), 'zerodeck-tab-plugins');
    assert.equal(pluginsPanel?.hasAttribute('aria-label'), false);

    systemTab.focus();
    await act(async () => {
      systemTab.click();
    });
    assert.equal(doc.activeElement, systemTab, 'explicit tab activation keeps focus on the tab');
    assert.equal(doc.querySelector('#zerodeck-tabpanel-system')?.getAttribute('role'), 'tabpanel');

    const systemPanel = doc.querySelector<HTMLElement>('#zerodeck-tabpanel-system');
    assert.ok(systemPanel);
    assert.equal(systemPanel.getAttribute('aria-labelledby'), 'zerodeck-tab-system');
    assert.equal(systemPanel.hasAttribute('aria-label'), false);
    systemPanel.focus();
    await act(async () => {
      setTabRef('plugins');
    });
    const heading = doc.querySelector<HTMLElement>('#zerodeck-plugins-heading');
    assert.ok(heading);
    assert.equal(heading.tabIndex, -1);
    assert.equal(doc.activeElement, heading, 'non-tab focus falls back to the tabpanel heading');
  } finally {
    await act(async () => {
      root.unmount();
    });
  }
});

test('SystemPanel keeps busy focusable, disables invalid policy and resets drafts on tab switch', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  type Status = typeof freshSystemStatus;
  let setBusyRef!: (busy: boolean) => void;
  let setStatusRef!: (status: Status | null) => void;
  let setTabRef!: (tab: 'plugins' | 'system') => void;
  function Harness() {
    const [tab, setTab] = useState<'plugins' | 'system'>('system');
    const [busy, setBusy] = useState(false);
    const [status, setStatus] = useState<Status | null>(freshSystemStatus);
    setTabRef = setTab;
    setBusyRef = setBusy;
    setStatusRef = setStatus;
    return createElement(QamView, {
      ...baseProps,
      open: true,
      tab,
      selected: undefined,
      plugins: [],
      systemStatus: status,
      systemBusy: busy,
      onOpenTab: setTab,
      onSystemCheck: () => {},
    });
  }
  try {
    await act(async () => {
      root.render(createElement(Harness));
    });
    const doc = dom.window.document;
    const checkButton = [...doc.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
      button.textContent?.includes('Check for updates'),
    );
    assert.ok(checkButton);
    assert.equal(checkButton.disabled, false);
    checkButton.focus();
    await act(async () => {
      setBusyRef(true);
    });
    const working = [...doc.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
      button.textContent?.includes('Working…'),
    );
    assert.ok(working);
    assert.equal(working.disabled, false, 'in-flight check stays natively enabled');
    assert.equal(working.getAttribute('aria-disabled'), 'true');
    assert.equal(working.getAttribute('aria-busy'), 'true');
    assert.equal(doc.activeElement, working, 'busy check retains focus');

    await act(async () => {
      setBusyRef(false);
    });
    const exact = doc.querySelector<HTMLInputElement>('#zerodeck-exact-version');
    assert.ok(exact);
    const valueSetter = Object.getOwnPropertyDescriptor(
      dom.window.HTMLInputElement.prototype,
      'value',
    )?.set;
    await act(async () => {
      valueSetter?.call(exact, 'v0.2.0');
      exact.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
    });
    assert.equal(exact.value, 'v0.2.0');

    await act(async () => {
      setTabRef('plugins');
    });
    await act(async () => {
      setTabRef('system');
    });
    const resetExact = doc.querySelector<HTMLInputElement>('#zerodeck-exact-version');
    assert.ok(resetExact);
    assert.equal(resetExact.value, '', 'local drafts reset when the system tab remounts');

    await act(async () => {
      setStatusRef(null);
    });
    const invalidCheck = [...doc.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
      button.textContent?.includes('Check for updates'),
    );
    assert.ok(invalidCheck);
    assert.equal(invalidCheck.disabled, true, 'policy-invalid states stay natively disabled');
  } finally {
    await act(async () => {
      root.unmount();
    });
  }
});
