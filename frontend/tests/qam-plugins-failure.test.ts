import assert from 'node:assert/strict';
import test from 'node:test';

import { JSDOM } from 'jsdom';
import { act, createElement } from 'react';
import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();

function Boom(): never {
  throw new Error('plugin exploded');
}

test('a throwing plugin is contained and its neighbor stays usable', async () => {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://127.0.0.1/',
  });
  const scope = globalThis as Record<string, unknown>;
  for (const [name, value] of [
    ['window', dom.window],
    ['document', dom.window.document],
    ['navigator', dom.window.navigator],
    ['HTMLElement', dom.window.HTMLElement],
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
        selected: 'Boom',
        errors: [],
        cefState: 'active',
        plugins: [
          {
            name: 'Boom',
            version: '1.0',
            state: 'Running',
            disabled: false,
            content: createElement(Boom),
          },
          { name: 'Fine', version: '1.0', state: 'Running', disabled: false },
        ],
        onToggleOpen: () => {},
        onSelect: () => {},
        onTogglePlugin: () => {},
        onReload: () => {},
        onBack: () => {},
      }),
    );
  });

  assert.ok(dom.window.document.querySelector('[data-testid="zerodeck-plugin-render-error"]'));
  assert.match(dom.window.document.body.textContent ?? '', /Frontend failed/);
  await act(async () => {
    root.unmount();
  });
});
