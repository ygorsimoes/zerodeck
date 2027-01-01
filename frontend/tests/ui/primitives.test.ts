// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

const { Button } = await import('../../src/ui/Button.tsx');
const { Dialog } = await import('../../src/ui/Dialog.tsx');
const { Field, fieldControlProps } = await import('../../src/ui/Field.tsx');
const { Slider } = await import('../../src/ui/Slider.tsx');
const { Toggle } = await import('../../src/ui/Toggle.tsx');
const { UiStyles } = await import('../../src/ui/UiStyles.tsx');

test('Button renders a native button with variant classes and disabled state', () => {
  const html = renderToStaticMarkup(
    createElement(Button, { variant: 'primary', onClick: () => {} }, 'Save'),
  );
  assert.match(html, /^<button/);
  assert.match(html, /type="button"/);
  assert.match(html, /class="zd-button zd-button--primary"/);
  assert.match(html, />Save<\/button>$/);

  const disabled = renderToStaticMarkup(
    createElement(Button, { variant: 'danger', disabled: true }, 'Uninstall'),
  );
  assert.match(disabled, /class="zd-button zd-button--danger"/);
  assert.match(disabled, /disabled=""/);
});

test('Button exposes busy via aria attributes without native disabled', () => {
  const html = renderToStaticMarkup(
    createElement(Button, { variant: 'secondary', busy: true }, 'Working…'),
  );
  assert.match(html, /aria-busy="true"/);
  assert.match(html, /aria-disabled="true"/);
  assert.doesNotMatch(html, /\sdisabled=""/);
  assert.match(html, />Working…<\/button>$/);
});

test('a focused busy Button remains the active element and suppresses clicks', async () => {
  const container = document.createElement('div');
  document.body.append(container);
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const root = createRoot(container);
  let clicks = 0;
  const onClick = () => {
    clicks += 1;
  };
  await act(async () => {
    root.render(createElement(Button, { variant: 'secondary', onClick }, 'Reload'));
  });
  const button = container.querySelector('button');
  assert.ok(button);
  button.focus();
  assert.equal(document.activeElement, button);
  await act(async () => {
    root.render(createElement(Button, { variant: 'secondary', busy: true, onClick }, 'Working…'));
  });
  assert.equal(document.activeElement, button, 'busy must not blur the focused control');
  assert.equal(button.disabled, false);
  assert.equal(button.getAttribute('aria-busy'), 'true');
  assert.equal(button.getAttribute('aria-disabled'), 'true');
  await act(async () => {
    button.click();
  });
  assert.equal(clicks, 0, 'busy suppresses activation');
  await act(async () => {
    root.unmount();
  });
  container.remove();
});

test('Button icon-only requires aria-label and renders the accessible name', () => {
  const html = renderToStaticMarkup(
    createElement(
      Button,
      { variant: 'secondary', iconOnly: true, 'aria-label': 'Back to plugins' },
      '←',
    ),
  );
  assert.match(html, /aria-label="Back to plugins"/);
  assert.match(html, /class="zd-button zd-button--secondary zd-button--icon"/);

  assert.throws(
    () => renderToStaticMarkup(createElement(Button, { iconOnly: true, children: '←' } as never)),
    /icon-only buttons require a non-empty aria-label/,
  );
});

test('Button passes tab semantics used by the QAM shell', () => {
  const html = renderToStaticMarkup(
    createElement(Button, { variant: 'secondary', role: 'tab', 'aria-selected': true }, 'Plugins'),
  );
  assert.match(html, /role="tab"/);
  assert.match(html, /aria-selected="true"/);
});

test('Toggle renders a native checkbox switch inside a wrapping label', () => {
  const html = renderToStaticMarkup(
    createElement(Toggle, {
      checked: true,
      onChange: () => {},
      label: 'Full',
      description: 'Install the full preview set',
    }),
  );
  assert.match(html, /^<label class="zd-toggle">/);
  assert.match(html, /<input[^>]*type="checkbox"[^>]*role="switch"[^>]*aria-checked="true"/);
  assert.match(html, /checked=""/);
  assert.match(html, /<span class="zd-toggle__label">Full<\/span>/);
  assert.match(html, /<span class="zd-toggle__description">Install the full preview set<\/span>/);
});

test('Toggle renders unchecked and disabled states', () => {
  const html = renderToStaticMarkup(
    createElement(Toggle, { checked: false, onChange: () => {}, label: 'Auto', disabled: true }),
  );
  assert.match(html, /class="zd-toggle zd-toggle--disabled"/);
  assert.match(html, /<input[^>]*type="checkbox"[^>]*role="switch"[^>]*aria-checked="false"/);
  assert.match(html, /disabled=""/);
  assert.doesNotMatch(html, /checked=""/);
});

test('Slider renders a native range input with value text and label wiring', () => {
  const html = renderToStaticMarkup(
    createElement(Slider, {
      id: 'volume',
      value: 40,
      min: 0,
      max: 100,
      step: 5,
      onChange: () => {},
      label: 'Volume',
      valueText: '40 percent',
    }),
  );
  assert.match(html, /<label class="zd-slider__label" for="volume">Volume<\/label>/);
  assert.match(html, /<output[^>]*>40 percent<\/output>/);
  assert.match(html, /<input[^>]*id="volume"[^>]*type="range"/);
  assert.match(html, /min="0"/);
  assert.match(html, /max="100"/);
  assert.match(html, /step="5"/);
  assert.match(html, /value="40"/);
  assert.match(html, /aria-valuetext="40 percent"/);
  assert.doesNotMatch(html, /aria-label=/);
});

test('Slider falls back to aria-label when no control id is supplied', () => {
  const html = renderToStaticMarkup(
    createElement(Slider, {
      value: 2,
      onChange: () => {},
      label: 'Rows',
      disabled: true,
    }),
  );
  assert.match(html, /<input[^>]*type="range"[^>]*aria-label="Rows"/);
  assert.match(html, /disabled=""/);
  assert.match(html, /<output[^>]*>2<\/output>/);
});

test('Dialog renders nothing while closed and dialog semantics while open', () => {
  assert.equal(
    renderToStaticMarkup(
      createElement(Dialog, { open: false, title: 'Confirm', onClose: () => {} }, 'Body'),
    ),
    '',
  );
  const html = renderToStaticMarkup(
    createElement(
      Dialog,
      {
        open: true,
        title: 'Confirm uninstall',
        onClose: () => {},
        actions: createElement('button', { type: 'button' }, 'Close'),
      },
      'Remove this plugin?',
    ),
  );
  assert.match(html, /role="dialog"/);
  assert.match(html, /aria-modal="true"/);
  assert.match(html, /aria-label="Confirm uninstall"/);
  assert.match(html, /<h2 class="zd-dialog__title">Confirm uninstall<\/h2>/);
  assert.match(html, /Remove this plugin\?/);
  assert.match(html, /<footer class="zd-dialog__actions">/);
});

test('Dialog uses aria-labelledby when an explicit title id is supplied', () => {
  const html = renderToStaticMarkup(
    createElement(
      Dialog,
      { open: true, title: 'Confirm', titleId: 'confirm-title', onClose: () => {} },
      'Body',
    ),
  );
  assert.match(html, /aria-labelledby="confirm-title"/);
  assert.match(html, /<h2 id="confirm-title" class="zd-dialog__title">Confirm<\/h2>/);
  assert.doesNotMatch(html, /aria-label=/);
});

test('Field wires label, description, error and aria attributes', () => {
  const html = renderToStaticMarkup(
    createElement(Field, {
      id: 'exact-version',
      label: 'Exact version',
      description: 'Use a v-prefixed release',
      error: 'Version is invalid',
      renderControl: (control) =>
        createElement('input', {
          ...control,
          type: 'text',
          value: 'nope',
          onChange: () => {},
        }),
    }),
  );
  assert.match(html, /<label class="zd-field__label" for="exact-version">Exact version<\/label>/);
  assert.match(html, /<p class="zd-field__description" id="exact-version-description">/);
  assert.match(html, /<input[^>]*id="exact-version"/);
  assert.match(html, /aria-describedby="exact-version-description exact-version-error"/);
  assert.match(html, /aria-invalid="true"/);
  assert.match(html, /<p class="zd-field__error" id="exact-version-error">Version is invalid<\/p>/);
});

test('Field omits aria-invalid without an error and can render a plain control', () => {
  const control = fieldControlProps('name', { description: 'Shown in the list' });
  assert.deepEqual(control, {
    id: 'name',
    'aria-describedby': 'name-description',
  });
  const html = renderToStaticMarkup(
    createElement(
      Field,
      { id: 'name', label: 'Name', description: 'Shown in the list' },
      createElement('input', { ...control, type: 'text' }),
    ),
  );
  assert.doesNotMatch(html, /aria-invalid/);
  assert.match(html, /aria-describedby="name-description"/);
});

test('UiStyles renders the scoped stylesheet once', () => {
  const html = renderToStaticMarkup(createElement(UiStyles));
  assert.match(html, /^<style data-zd-ui-styles="true">/);
  assert.match(html, /\.zd-ui\s*\{/);
  assert.equal(html.match(/<style/g)?.length, 1);
});
