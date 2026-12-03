import assert from 'node:assert/strict';
import test from 'node:test';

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
