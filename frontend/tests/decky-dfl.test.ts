import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { type ComponentType, createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { act } from 'react';
import { JSDOM } from 'jsdom';

import {
  closeDflModalHosts,
  DFL,
  isKnownDflExport,
  nextCheckboxState,
  showModal,
} from '../src/decky/dfl.ts';

const ConfirmModal = DFL.ConfirmModal as ComponentType<Record<string, unknown>>;
const DialogCheckbox = DFL.DialogCheckbox as ComponentType<Record<string, unknown>>;

test('known DFL components are available', () => {
  for (const name of [
    'PanelSection',
    'PanelSectionRow',
    'ButtonItem',
    'ToggleField',
    'ModalRoot',
  ]) {
    assert.equal(typeof DFL[name], 'function', name);
  }
});

test('unknown DFL components render an explicit diagnostic instead of crashing', () => {
  const Missing = DFL.NotARealComponent as ComponentType<Record<string, unknown>>;
  const html = renderToStaticMarkup(createElement(Missing, {}));
  assert.match(html, /NotARealComponent/);
  assert.match(html, /not implemented/);
});

test('isKnownDflExport distinguishes implemented exports from diagnostics', () => {
  assert.equal(isKnownDflExport('ConfirmModal'), true);
  assert.equal(isKnownDflExport('DialogCheckbox'), true);
  assert.equal(isKnownDflExport('NotARealComponent'), false);
  assert.equal(isKnownDflExport('toString'), false);
});

test('ConfirmModal renders plugin children between the description and the actions', () => {
  const html = renderToStaticMarkup(
    createElement(
      ConfirmModal,
      { strTitle: 'Delete plugin', strDescription: 'This cannot be undone.' },
      createElement('p', null, 'Saved data will be removed.'),
    ),
  );
  const descriptionIndex = html.indexOf('This cannot be undone.');
  const childrenIndex = html.indexOf('Saved data will be removed.');
  const cancelIndex = html.indexOf('Cancel');
  assert.ok(descriptionIndex >= 0, html);
  assert.ok(childrenIndex > descriptionIndex, html);
  assert.ok(cancelIndex > childrenIndex, html);
});

test('ConfirmModal renders children when title and description are absent', () => {
  const html = renderToStaticMarkup(
    createElement(ConfirmModal, {}, createElement('strong', null, 'Dangerous operation')),
  );
  assert.match(html, /Dangerous operation/);
});

test('DialogCheckbox renders a checked input with its label and description', () => {
  const html = renderToStaticMarkup(
    createElement(DialogCheckbox, {
      checked: true,
      label: 'Enable backups',
      description: 'Runs every hour',
    }),
  );
  assert.match(html, /<input[^>]*type="checkbox"[^>]*checked=""/);
  assert.match(html, /Enable backups/);
  assert.match(html, /Runs every hour/);
});

test('DialogCheckbox tolerates value and selected aliases for checked', () => {
  const fromValue = renderToStaticMarkup(
    createElement(DialogCheckbox, { value: true, label: 'A' }),
  );
  const fromSelected = renderToStaticMarkup(
    createElement(DialogCheckbox, { selected: true, label: 'B' }),
  );
  assert.match(fromValue, /<input[^>]*checked=""/);
  assert.match(fromSelected, /<input[^>]*checked=""/);
});

test('DialogCheckbox renders its disabled state', () => {
  const html = renderToStaticMarkup(
    createElement(DialogCheckbox, { disabled: true, label: 'Locked' }),
  );
  assert.match(html, /<input[^>]*disabled=""/);
});

test('nextCheckboxState returns the toggled checked state', () => {
  assert.equal(nextCheckboxState({ checked: false }), true);
  assert.equal(nextCheckboxState({ checked: true }), false);
  assert.equal(nextCheckboxState({ value: true }), false);
  assert.equal(nextCheckboxState({ selected: true }), false);
  assert.equal(nextCheckboxState({ value: 'false' }), true);
  assert.equal(nextCheckboxState({}), true);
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
    ['KeyboardEvent', dom.window.KeyboardEvent],
    ['Event', dom.window.Event],
    ['CustomEvent', dom.window.CustomEvent],
    ['IS_REACT_ACT_ENVIRONMENT', true],
  ] as const) {
    Object.defineProperty(scope, name, { configurable: true, writable: true, value });
  }
  return dom;
}

test('ModalRoot renders in the DFL modal layer above the panel and focuses its first control', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const ModalRoot = DFL.ModalRoot as ComponentType<Record<string, unknown>>;
  const doc = dom.window.document;
  const opener = doc.createElement('button');
  opener.textContent = 'Open modal';
  doc.body.append(opener);
  opener.focus();
  const container = doc.createElement('div');
  doc.body.append(container);
  let cancels = 0;
  let bubbleKeys = 0;
  let bubbleBack = 0;
  dom.window.addEventListener('keydown', () => {
    bubbleKeys += 1;
  });
  dom.window.addEventListener('zerodeck:qam-back', () => {
    bubbleBack += 1;
  });
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(
        createElement(ModalRoot, { onCancel: () => (cancels += 1) }, [
          createElement('button', { key: 'first' }, 'First'),
          createElement('button', { key: 'second' }, 'Second'),
        ]),
      );
    });
    const modal = container.querySelector<HTMLElement>('[data-zd-dfl-modal]');
    assert.ok(modal);
    assert.equal(modal.style.zIndex, '10005');
    assert.equal(modal.getAttribute('role'), 'dialog');
    const first = modal.querySelector('button');
    assert.equal(doc.activeElement, first, 'first modal control receives focus');

    const escape = new dom.window.KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      cancelable: true,
    });
    await act(async () => {
      (doc.activeElement as HTMLElement).dispatchEvent(escape);
    });
    assert.equal(cancels, 1);
    assert.equal(escape.defaultPrevented, true);
    assert.equal(bubbleKeys, 0, 'Escape is handled before the QAM panel handler');

    await act(async () => {
      dom.window.dispatchEvent(new dom.window.CustomEvent('zerodeck:qam-back'));
    });
    assert.equal(cancels, 2);
    assert.equal(bubbleBack, 0, 'Back closes the DFL modal before the panel');
  } finally {
    await act(async () => {
      root.unmount();
    });
    assert.equal(doc.activeElement, opener, 'unmounting restores focus to the opener');
    container.remove();
    opener.remove();
  }
});

test('ConfirmModal buttons and DialogButton use the 44px control token', () => {
  const html = renderToStaticMarkup(
    createElement(ConfirmModal, { strTitle: 'Delete', onCancel: () => {}, onOK: () => {} }),
  );
  assert.match(html, /z-index:10005/);
  assert.ok(
    (html.match(/min-height:var\(--zd-control-min-height, 44px\)/g) ?? []).length >= 2,
    html,
  );
  const dialogButton = renderToStaticMarkup(
    createElement(DFL.DialogButton as ComponentType<Record<string, unknown>>, {}, 'OK'),
  );
  assert.match(dialogButton, /min-height:var\(--zd-control-min-height, 44px\)/);
});

test('Focusable activates on Enter/Space, prevents default and ignores key repeat', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const Focusable = DFL.Focusable as ComponentType<Record<string, unknown>>;
  const doc = dom.window.document;
  const container = doc.createElement('div');
  doc.body.append(container);
  const root = createRoot(container);
  let activations = 0;
  try {
    await act(async () => {
      root.render(createElement(Focusable, { onActivate: () => (activations += 1) }, 'Focus me'));
    });
    const focusable = container.querySelector<HTMLElement>('.zerodeck-focusable');
    assert.ok(focusable);
    assert.equal(focusable.getAttribute('role'), 'button');
    assert.equal(focusable.tabIndex, 0);
    for (const key of ['Enter', ' ']) {
      const event = new dom.window.KeyboardEvent('keydown', {
        key,
        bubbles: true,
        cancelable: true,
      });
      await act(async () => {
        focusable.dispatchEvent(event);
      });
      assert.equal(event.defaultPrevented, true);
    }
    assert.equal(activations, 2);
    const repeated = new dom.window.KeyboardEvent('keydown', {
      key: 'Enter',
      repeat: true,
      bubbles: true,
      cancelable: true,
    });
    await act(async () => {
      focusable.dispatchEvent(repeated);
    });
    assert.equal(repeated.defaultPrevented, true);
    assert.equal(activations, 2);
  } finally {
    await act(async () => {
      root.unmount();
    });
    container.remove();
  }
});

test('showModal tracks its host, focuses the modal and cleans it up on demand', async () => {
  const dom = installDom();
  const { createRoot } = await import('react-dom/client');
  const ModalRoot = DFL.ModalRoot as ComponentType<Record<string, unknown>>;
  const scope = globalThis as Record<string, unknown>;
  const previousReactDom = scope.SP_REACTDOM;
  scope.SP_REACTDOM = { createRoot };
  const doc = dom.window.document;
  const opener = doc.createElement('button');
  opener.textContent = 'Opener';
  doc.body.append(opener);
  opener.focus();
  try {
    const modal = showModal(
      createElement(ModalRoot, null, createElement('button', null, 'Plugin action')),
    );
    await act(async () => {});
    const host = doc.querySelector<HTMLElement>('.zerodeck-modal-host');
    assert.ok(host);
    assert.equal(doc.activeElement?.textContent, 'Plugin action');
    modal.Close();
    assert.equal(doc.querySelector('.zerodeck-modal-host'), null);

    const second = showModal(
      createElement(ModalRoot, null, createElement('button', null, 'Again')),
    );
    await act(async () => {});
    assert.ok(doc.querySelector('.zerodeck-modal-host'));
    closeDflModalHosts();
    assert.equal(doc.querySelector('.zerodeck-modal-host'), null);
    second.Close();
  } finally {
    if (previousReactDom === undefined) delete scope.SP_REACTDOM;
    else scope.SP_REACTDOM = previousReactDom;
    opener.remove();
  }
});
