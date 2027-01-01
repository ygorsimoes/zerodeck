import { useState } from 'react';
import { test } from 'vite-plus/test';
import { userEvent } from 'vite-plus/test/browser';

import { Button, Dialog, Field, Slider, Toggle } from '../../src/ui/index.ts';
import {
  assert,
  contrastRatio,
  cssToken,
  parseColor,
  renderZd,
  requireElement,
} from './helpers.tsx';

test('Button exposes button semantics and a 44px minimum target', async () => {
  const screen = await renderZd(
    <Button variant="primary" data-testid="primary">
      Save
    </Button>,
  );
  const root = requireElement<HTMLElement>(screen.container, '.zd-ui');
  const button = requireElement<HTMLButtonElement>(screen.container, 'button');

  await assert.visible(screen.getByRole('button', { name: 'Save' }));
  assert.equal(button.type, 'button');
  assert.ok(button.className.includes('zd-button--primary'));

  const minTarget = Number.parseFloat(cssToken(getComputedStyle(root), '--zd-control-min-height'));
  assert.equal(minTarget, 44);
  assert.ok(Number.parseFloat(getComputedStyle(button).minHeight) >= 44);
  assert.ok(button.getBoundingClientRect().height >= 44);
});

test('field controls keep the 44px minimum target', async () => {
  const screen = await renderZd(
    <>
      <Toggle checked={false} onChange={() => {}} label="Full" />
      <Slider id="volume" value={40} label="Volume" onChange={() => {}} />
    </>,
  );

  const toggleRow = requireElement<HTMLElement>(screen.container, '.zd-toggle');
  const slider = requireElement<HTMLInputElement>(screen.container, 'input[type="range"]');

  const toggleStyle = getComputedStyle(toggleRow);
  assert.ok(Number.parseFloat(toggleStyle.minHeight) >= 44);
  assert.ok(toggleRow.getBoundingClientRect().height >= 44);

  const sliderStyle = getComputedStyle(slider);
  assert.ok(Number.parseFloat(sliderStyle.minHeight) >= 44);
  assert.ok(slider.getBoundingClientRect().height >= 44);
});

test(':focus-visible outline uses the token width, colour and offset', async () => {
  const screen = await renderZd(<Button variant="secondary">Focus me</Button>);
  const root = requireElement<HTMLElement>(screen.container, '.zd-ui');
  const button = requireElement<HTMLButtonElement>(screen.container, 'button');

  (document.activeElement as HTMLElement | null)?.blur();
  await userEvent.keyboard('{Tab}');
  assert.equal(document.activeElement, button);

  const rootStyle = getComputedStyle(root);
  const focusWidth = Number.parseFloat(cssToken(rootStyle, '--zd-focus-width'));
  const focusOffset = Number.parseFloat(cssToken(rootStyle, '--zd-focus-offset'));
  const focusColor = parseColor(cssToken(rootStyle, '--zd-color-focus'));
  const background = parseColor(cssToken(rootStyle, '--zd-color-bg'));

  const outlineStyle = getComputedStyle(button);
  assert.equal(outlineStyle.outlineStyle, 'solid');
  assert.ok(Number.parseFloat(outlineStyle.outlineWidth) >= focusWidth);
  assert.ok(Number.parseFloat(outlineStyle.outlineOffset) >= focusOffset);
  assert.deepEqual(parseColor(outlineStyle.outlineColor), focusColor);
  assert.ok(contrastRatio(parseColor(outlineStyle.outlineColor), background) >= 3);
});

test('dark theme token pairs keep WCAG AA text contrast', async () => {
  const screen = await renderZd(<Button>Contrast</Button>);
  const root = requireElement<HTMLElement>(screen.container, '.zd-ui');
  const style = getComputedStyle(root);

  const pairs: Array<[string, string]> = [
    ['--zd-color-text', '--zd-color-bg'],
    ['--zd-color-text', '--zd-color-surface'],
    ['--zd-color-text', '--zd-color-surface-hover'],
    ['--zd-color-text-muted', '--zd-color-bg'],
    ['--zd-color-text-muted', '--zd-color-surface'],
    ['--zd-color-text-muted', '--zd-color-surface-hover'],
    ['--zd-color-on-accent', '--zd-color-accent'],
    ['--zd-color-on-accent', '--zd-color-accent-hover'],
    ['--zd-color-on-danger', '--zd-color-danger'],
    ['--zd-color-danger-text', '--zd-color-bg'],
  ];

  for (const [foregroundToken, backgroundToken] of pairs) {
    const foreground = parseColor(cssToken(style, foregroundToken));
    const background = parseColor(cssToken(style, backgroundToken));
    const ratio = contrastRatio(foreground, background);
    assert.ok(
      ratio >= 4.5,
      `${foregroundToken} on ${backgroundToken} = ${ratio.toFixed(2)}:1, expected >= 4.5:1`,
    );
  }
});

test('Toggle exposes switch semantics and checked state', async () => {
  const screen = await renderZd(
    <Toggle
      checked={true}
      onChange={() => {}}
      label="Full"
      description="Install the full preview set"
    />,
  );
  const input = requireElement<HTMLInputElement>(screen.container, 'input[type="checkbox"]');

  await assert.visible(screen.getByRole('switch'));
  assert.equal(input.getAttribute('role'), 'switch');
  assert.equal(input.getAttribute('aria-checked'), 'true');
  assert.equal(input.checked, true);
  assert.ok((screen.container.textContent ?? '').includes('Install the full preview set'));
});

test('Toggle updates checked state through its controlled handler', async () => {
  function ToggleHarness() {
    const [checked, setChecked] = useState(true);
    return <Toggle checked={checked} onChange={setChecked} label="Auto update" />;
  }

  const screen = await renderZd(<ToggleHarness />);
  const input = requireElement<HTMLInputElement>(screen.container, 'input[type="checkbox"]');
  assert.equal(input.checked, true);

  await userEvent.click(input);
  assert.equal(input.checked, false);
  assert.equal(input.getAttribute('aria-checked'), 'false');
});

test('Slider exposes label, range attributes and aria-valuetext', async () => {
  const screen = await renderZd(
    <Slider
      id="volume"
      value={40}
      min={0}
      max={100}
      step={5}
      onChange={() => {}}
      label="Volume"
      valueText="40 percent"
    />,
  );
  const input = requireElement<HTMLInputElement>(screen.container, 'input[type="range"]');
  const label = requireElement<HTMLLabelElement>(screen.container, 'label[for="volume"]');

  await assert.attribute(
    screen.getByRole('slider', { name: 'Volume' }),
    'aria-valuetext',
    '40 percent',
  );
  assert.equal(label.textContent, 'Volume');
  assert.equal(input.type, 'range');
  assert.equal(input.min, '0');
  assert.equal(input.max, '100');
  assert.equal(input.step, '5');
  assert.equal(input.value, '40');
  assert.equal(
    requireElement<HTMLOutputElement>(screen.container, 'output').textContent,
    '40 percent',
  );
});

test('Field wires label, description, error and aria-describedby', async () => {
  const screen = await renderZd(
    <Field
      id="exact-version"
      label="Exact version"
      description="Use a v-prefixed release"
      error="Version is invalid"
      renderControl={(control) => <input {...control} type="text" />}
    />,
  );
  const input = requireElement<HTMLInputElement>(screen.container, 'input#exact-version');
  const label = requireElement<HTMLLabelElement>(screen.container, 'label[for="exact-version"]');
  const description = requireElement<HTMLElement>(screen.container, '#exact-version-description');
  const error = requireElement<HTMLElement>(screen.container, '#exact-version-error');

  assert.equal(label.textContent, 'Exact version');
  assert.equal(
    input.getAttribute('aria-describedby'),
    'exact-version-description exact-version-error',
  );
  assert.equal(input.getAttribute('aria-invalid'), 'true');
  assert.equal(description.textContent, 'Use a v-prefixed release');
  assert.equal(error.textContent, 'Version is invalid');
});

test('Field omits aria-invalid without an error', async () => {
  const screen = await renderZd(
    <Field
      id="name"
      label="Name"
      description="Shown in the list"
      renderControl={(control) => <input {...control} type="text" />}
    />,
  );
  const input = requireElement<HTMLInputElement>(screen.container, 'input#name');

  assert.equal(input.getAttribute('aria-describedby'), 'name-description');
  assert.equal(input.hasAttribute('aria-invalid'), false);
});

test('Dialog renders modal dialog semantics and actions', async () => {
  const screen = await renderZd(
    <Dialog
      open={true}
      title="Confirm uninstall"
      onClose={() => {}}
      actions={<Button>Close</Button>}
    >
      <p>Remove this plugin?</p>
    </Dialog>,
  );
  const dialog = requireElement<HTMLElement>(screen.container, '[role="dialog"]');

  await assert.visible(screen.getByRole('dialog', { name: 'Confirm uninstall' }));
  assert.equal(dialog.getAttribute('aria-modal'), 'true');
  assert.ok((screen.container.textContent ?? '').includes('Remove this plugin?'));
  await assert.visible(screen.getByRole('button', { name: 'Close' }));
});
