import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { type ComponentType, createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { DFL, isKnownDflExport, nextCheckboxState } from '../src/decky/dfl.ts';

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
