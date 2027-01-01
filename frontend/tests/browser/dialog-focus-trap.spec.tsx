import { useState } from 'react';
import { test } from 'vite-plus/test';
import { userEvent } from 'vite-plus/test/browser';

import { createBackStack } from '../../src/qam/back-stack.ts';
import { Button, Dialog } from '../../src/ui/index.ts';
import { assert, renderZd, requireElement } from './helpers.tsx';

function DisabledFirstHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button data-testid="opener" onClick={() => setOpen(true)}>
        Open disabled-first dialog
      </Button>
      <Dialog open={open} title="Disabled first child" onClose={() => setOpen(false)}>
        <Button disabled data-testid="disabled-first">
          Disabled first
        </Button>
        <Button data-testid="enabled-next">Enabled next</Button>
      </Dialog>
    </>
  );
}

function NoFocusableHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button data-testid="opener" onClick={() => setOpen(true)}>
        Open unfocusable dialog
      </Button>
      <Dialog
        open={open}
        title="No focusable controls"
        onClose={() => setOpen(false)}
        actions={<Button disabled>Done</Button>}
      >
        <Button disabled data-testid="disabled-control">
          Disabled action
        </Button>
        <button type="button" aria-disabled="true">
          Unavailable action
        </button>
        <button type="button" tabIndex={-1}>
          Skipped action
        </button>
      </Dialog>
    </>
  );
}

function EscapeIgnoringHarness() {
  const [open] = useState(true);
  return (
    <Dialog open={open} title="Controlled dialog" onClose={() => {}}>
      <Button data-testid="inside">Inside action</Button>
    </Dialog>
  );
}

function OpenerRestoreHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button data-testid="opener" onClick={() => setOpen(true)}>
        Open settings
      </Button>
      <Dialog
        open={open}
        title="Settings"
        onClose={() => setOpen(false)}
        actions={<Button onClick={() => setOpen(false)}>Close</Button>}
      >
        <Button data-testid="inside">Inside settings</Button>
      </Dialog>
    </>
  );
}

test('opening focuses the first enabled control when the first child is disabled', async () => {
  const screen = await renderZd(<DisabledFirstHarness />);
  const opener = requireElement<HTMLButtonElement>(screen.container, '[data-testid="opener"]');
  opener.focus();

  await userEvent.click(opener);
  await assert.visible(screen.getByRole('dialog', { name: 'Disabled first child' }));
  const disabledFirst = requireElement<HTMLButtonElement>(
    screen.container,
    '[data-testid="disabled-first"]',
  );
  const enabledNext = requireElement<HTMLButtonElement>(
    screen.container,
    '[data-testid="enabled-next"]',
  );

  assert.equal(disabledFirst.disabled, true);
  assert.equal(document.activeElement, enabledNext);
  assert.ok(document.activeElement !== disabledFirst);
});

test('opening focuses the dialog itself when no control is focusable', async () => {
  const screen = await renderZd(<NoFocusableHarness />);
  const opener = requireElement<HTMLButtonElement>(screen.container, '[data-testid="opener"]');

  await userEvent.click(opener);
  await assert.visible(screen.getByRole('dialog', { name: 'No focusable controls' }));
  const dialog = requireElement<HTMLElement>(screen.container, '[role="dialog"]');

  assert.equal(document.activeElement, dialog);
});

test('Tab and Shift+Tab wrap while skipping unavailable controls', async () => {
  const screen = await renderZd(
    <Dialog
      open={true}
      title="Focus trap controls"
      onClose={() => {}}
      actions={<Button data-testid="done">Done</Button>}
    >
      <Button data-testid="first">First action</Button>
      <button type="button" disabled data-testid="disabled">
        Disabled
      </button>
      <button type="button" hidden data-testid="hidden">
        Hidden
      </button>
      <button type="button" aria-disabled="true" data-testid="aria-disabled">
        Aria disabled
      </button>
      <button type="button" tabIndex={-1} data-testid="tabindex-negative">
        Not a tab stop
      </button>
      <Button data-testid="last">Last action</Button>
    </Dialog>,
  );

  await assert.visible(screen.getByRole('dialog', { name: 'Focus trap controls' }));
  const first = requireElement<HTMLButtonElement>(screen.container, '[data-testid="first"]');
  const last = requireElement<HTMLButtonElement>(screen.container, '[data-testid="last"]');
  const done = requireElement<HTMLButtonElement>(screen.container, '[data-testid="done"]');
  assert.equal(document.activeElement, first);

  await userEvent.keyboard('{Tab}');
  assert.equal(document.activeElement, last);
  await userEvent.keyboard('{Tab}');
  assert.equal(document.activeElement, done);
  await userEvent.keyboard('{Tab}');
  assert.equal(document.activeElement, first);

  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  assert.equal(document.activeElement, done);
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  assert.equal(document.activeElement, last);
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  assert.equal(document.activeElement, first);
});

test('dialog exposes semantics and installs no Escape listener of its own', async () => {
  const screen = await renderZd(<EscapeIgnoringHarness />);
  await assert.visible(screen.getByRole('dialog', { name: 'Controlled dialog' }));
  const dialog = requireElement<HTMLElement>(screen.container, '[role="dialog"]');

  assert.equal(dialog.getAttribute('role'), 'dialog');
  assert.equal(dialog.hasAttribute('data-zd-dialog'), true);

  const focused = document.activeElement;
  if (!(focused instanceof HTMLElement)) throw new Error('expected a focused element');
  focused.dispatchEvent(
    new KeyboardEvent('keydown', {
      key: 'Escape',
      code: 'Escape',
      bubbles: true,
      cancelable: true,
    }),
  );

  await assert.visible(screen.getByRole('dialog', { name: 'Controlled dialog' }));
  assert.equal(dialog.isConnected, true);
});

test('closing restores focus to the opener', async () => {
  const screen = await renderZd(<OpenerRestoreHarness />);
  const opener = requireElement<HTMLButtonElement>(screen.container, '[data-testid="opener"]');
  opener.focus();
  assert.equal(document.activeElement, opener);

  await userEvent.click(opener);
  await assert.visible(screen.getByRole('dialog', { name: 'Settings' }));
  const inside = requireElement<HTMLButtonElement>(screen.container, '[data-testid="inside"]');
  assert.equal(document.activeElement, inside);

  await userEvent.click(screen.getByRole('button', { name: 'Close' }));
  await assert.visible(screen.getByRole('button', { name: 'Open settings' }));
  assert.equal(screen.container.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, opener);
});

test('a busy Button keeps focus when clicked while busy', async () => {
  let clicks = 0;
  const screen = await renderZd(
    <Button
      busy
      data-testid="busy"
      onClick={() => {
        clicks += 1;
      }}
    >
      Saving
    </Button>,
  );
  const busy = requireElement<HTMLButtonElement>(screen.container, '[data-testid="busy"]');

  await assert.visible(screen.getByRole('button', { name: 'Saving' }));
  assert.equal(busy.getAttribute('aria-busy'), 'true');
  assert.equal(busy.getAttribute('aria-disabled'), 'true');
  assert.equal(busy.hasAttribute('disabled'), false);
  assert.equal(busy.disabled, false);

  busy.focus();
  assert.equal(document.activeElement, busy);
  busy.click();
  assert.equal(document.activeElement, busy);
  assert.equal(clicks, 0);
});

test('back stack runs the newest handler first and rejects an empty stack', () => {
  const stack = createBackStack();
  const calls: string[] = [];

  assert.equal(stack.back(), false);
  stack.push(() => calls.push('first'));
  stack.push(() => calls.push('second'));

  assert.equal(stack.back(), true);
  assert.equal(stack.back(), true);
  assert.deepEqual(calls, ['second', 'first']);
  assert.equal(stack.back(), false);
});
