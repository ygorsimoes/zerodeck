import assert from 'node:assert/strict';
import test from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { registerTsxLoader } from './ui/tsx-loader.ts';

registerTsxLoader();
const { QamView } = await import('../src/qam/view.ts');

const baseProps = {
  selected: undefined,
  errors: [],
  cefState: 'active',
  plugins: [],
  onToggleOpen: () => {},
  onSelect: () => {},
  onTogglePlugin: () => {},
  onReload: () => {},
};

test('native variant renders the panel without a floating toggle', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, { ...baseProps, open: true, variant: 'native' }),
  );
  assert.match(html, /class="zerodeck-qam-root zerodeck-qam-native"/);
  assert.doesNotMatch(html, /class="zerodeck-qam-toggle"/);
});

test('native variant keeps a reopen landing when the panel is closed', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, { ...baseProps, open: false, variant: 'native' }),
  );
  assert.match(html, /data-testid="zerodeck-qam-native-landing"/);
  assert.match(html, /Open ZeroDeck/);
  assert.doesNotMatch(html, /class="zerodeck-qam-toggle"/);
});

test('overlay variant keeps the floating toggle when closed', () => {
  const html = renderToStaticMarkup(
    createElement(QamView, { ...baseProps, open: false, variant: 'overlay' }),
  );
  assert.match(html, /class="zerodeck-qam-toggle"/);
  assert.doesNotMatch(html, /class="zerodeck-qam-root zerodeck-qam-native"/);
});
