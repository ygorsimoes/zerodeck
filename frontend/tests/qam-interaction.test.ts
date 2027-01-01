// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';

test('clicking the ordering control invokes the callback with the selected plugin', async () => {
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
    ['CustomEvent', dom.window.CustomEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }

  const { createRoot } = await import('react-dom/client');
  const { QamView } = await import('../src/qam/view.ts');
  const moves: Array<[string, -1 | 1]> = [];
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamView, {
        open: true,
        selected: 'Demo',
        errors: [],
        cefState: 'active',
        plugins: [
          { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
          { name: 'Other', version: '1.0', state: 'Running', disabled: false },
        ],
        onToggleOpen: () => {},
        onSelect: () => {},
        onTogglePlugin: () => {},
        onReload: () => {},
        onMove: (name: string, direction: -1 | 1) => {
          moves.push([name, direction]);
        },
      }),
    );
  });

  const button = dom.window.document.querySelector('[aria-label="Move Demo down"]');
  assert.ok(button instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (button as HTMLButtonElement).click();
  });
  assert.deepEqual(moves, [['Demo', 1]]);
  await act(async () => {
    root.unmount();
  });
});

function BoomPanel(): never {
  throw new Error('panel exploded');
}

async function mount(
  props: Record<string, unknown>,
): Promise<{ dom: JSDOM; root: { unmount: () => void } }> {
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
    ['CustomEvent', dom.window.CustomEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  const { createRoot } = await import('react-dom/client');
  const { QamView } = await import('../src/qam/view.ts');
  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamView, {
        open: true,
        selected: null,
        errors: [],
        cefState: 'active',
        plugins: [],
        onToggleOpen: () => {},
        onSelect: () => {},
        onTogglePlugin: () => {},
        onReload: () => {},
        onMove: () => {},
        ...props,
      } as never),
    );
  });
  return { dom, root };
}

test('selecting a plugin row invokes the callback with its name', async () => {
  const selected: string[] = [];
  const { dom, root } = await mount({
    plugins: [
      { name: 'Demo', version: '1.0', state: 'Running', disabled: false },
      { name: 'Other', version: '1.0', state: 'Running', disabled: false },
    ],
    onSelect: (name: string) => selected.push(name),
  });
  const row = dom.window.document.querySelector('[aria-label="Open Other, Running"]');
  assert.ok(row instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (row as HTMLButtonElement).click();
  });
  assert.deepEqual(selected, ['Other']);
  await act(async () => root.unmount());
});

test('the close control invokes the toggle callback', async () => {
  let closed = 0;
  const { dom, root } = await mount({ onToggleOpen: () => (closed += 1) });
  const close = dom.window.document.querySelector('[aria-label="Close ZeroDeck menu"]');
  assert.ok(close instanceof dom.window.HTMLButtonElement);
  await act(async () => {
    (close as HTMLButtonElement).click();
  });
  assert.equal(closed, 1);
  await act(async () => root.unmount());
});

test('a busy plugin disables its actions and reports progress', async () => {
  const { dom, root } = await mount({
    selected: 'Demo',
    busy: 'Demo',
    plugins: [{ name: 'Demo', version: '1.0', state: 'Running', disabled: false }],
  });
  const buttons = [...dom.window.document.querySelectorAll('button')];
  const reload = buttons.find((button) => button.textContent?.includes('Working…'));
  assert.ok(reload, 'the reload control shows progress');
  assert.equal((reload as HTMLButtonElement).disabled, false);
  assert.equal(reload.getAttribute('aria-disabled'), 'true');
  assert.equal(reload.getAttribute('aria-busy'), 'true');
  const move = dom.window.document.querySelector('[aria-label="Move Demo down"]');
  assert.equal((move as HTMLButtonElement).disabled, true);
  await act(async () => root.unmount());
});

test('a throwing plugin panel is contained by the error boundary', async () => {
  const originalError = console.error;
  console.error = () => {};
  try {
    const { dom, root } = await mount({
      selected: 'Demo',
      plugins: [
        {
          name: 'Demo',
          version: '1.0',
          state: 'Running',
          disabled: false,
          content: createElement(BoomPanel),
        },
      ],
    });
    const fallback = dom.window.document.querySelector(
      '[data-testid="zerodeck-plugin-render-error"]',
    );
    assert.ok(fallback, 'the boundary renders its fallback');
    assert.match(fallback.textContent ?? '', /Frontend failed/);
    await act(async () => root.unmount());
  } finally {
    console.error = originalError;
  }
});

test('QamApp does not steal focus on initial closed mount and ignores Escape when closed', async () => {
  const dom = new JSDOM(
    '<!doctype html><html><body><button id="steam-item">Steam</button><div id="root"></div></body></html>',
    { url: 'http://127.0.0.1/' },
  );
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
    ['HTMLButtonElement', dom.window.HTMLButtonElement],
    ['CustomEvent', dom.window.CustomEvent],
    ['KeyboardEvent', dom.window.KeyboardEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }

  const steamBtn = dom.window.document.getElementById('steam-item') as HTMLButtonElement;
  steamBtn.focus();
  assert.equal(dom.window.document.activeElement, steamBtn);

  const { createRoot } = await import('react-dom/client');
  const { QamApp } = await import('../src/qam/app.ts');
  const fakeLoader = {
    subscribe: () => () => {},
    plugins: () => [],
    loadErrors: () => [],
    pluginSummaries: () => [],
    markInventoryStale: () => {},
  };
  const fakeRouter = {
    call: async () => [],
    addEventListener: () => () => {},
    removeEventListener: () => {},
  };

  const root = createRoot(dom.window.document.getElementById('root') as HTMLElement);
  await act(async () => {
    root.render(
      createElement(QamApp, {
        router: fakeRouter as never,
        loader: fakeLoader as never,
        origin: 'http://127.0.0.1:1337',
        getToken: () => 'tok',
      }),
    );
  });

  assert.equal(
    dom.window.document.activeElement,
    steamBtn,
    'initial closed mount must not steal focus onto the ZeroDeck toggle',
  );

  await act(async () => {
    dom.window.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Escape' }));
  });
  assert.equal(
    dom.window.document.activeElement,
    steamBtn,
    'pressing Escape while closed must not steal focus',
  );

  await act(async () => root.unmount());
});
