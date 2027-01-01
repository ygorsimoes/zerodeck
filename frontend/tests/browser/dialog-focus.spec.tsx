import { useState } from 'react';
import { test } from 'vite-plus/test';
import { userEvent } from 'vite-plus/test/browser';

import { Button, Dialog } from '../../src/ui/index.ts';
import { assert, renderZd, requireElement } from './helpers.tsx';

function OpenerHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button data-testid="opener" onClick={() => setOpen(true)}>
        Open dialog
      </Button>
      <Dialog
        open={open}
        title="Confirm uninstall"
        onClose={() => setOpen(false)}
        actions={<Button onClick={() => setOpen(false)}>Close</Button>}
      >
        <Button data-testid="first">First action</Button>
        <Button data-testid="last">Last action</Button>
      </Dialog>
    </>
  );
}

test('open focuses the first control and close restores focus to the opener', async () => {
  const screen = await renderZd(<OpenerHarness />);
  const opener = requireElement<HTMLButtonElement>(screen.container, '[data-testid="opener"]');
  opener.focus();
  assert.equal(document.activeElement, opener);

  await userEvent.click(opener);
  await assert.visible(screen.getByRole('dialog', { name: 'Confirm uninstall' }));
  const firstControl = requireElement<HTMLButtonElement>(screen.container, '[data-testid="first"]');
  assert.equal(document.activeElement, firstControl);

  await userEvent.click(screen.getByRole('button', { name: 'Close' }));
  await assert.visible(screen.getByRole('button', { name: 'Open dialog' }));
  assert.equal(screen.container.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, opener);
});

test('Tab and Shift+Tab skip disabled controls in dialog order', async () => {
  const screen = await renderZd(
    <Dialog open={true} title="Keyboard order" onClose={() => {}} actions={<Button>Done</Button>}>
      <Button data-testid="first">First action</Button>
      <Button disabled data-testid="disabled-middle">
        Disabled action
      </Button>
      <Button data-testid="last">Last action</Button>
    </Dialog>,
  );
  const first = requireElement<HTMLButtonElement>(screen.container, '[data-testid="first"]');
  const disabled = requireElement<HTMLButtonElement>(
    screen.container,
    '[data-testid="disabled-middle"]',
  );
  const last = requireElement<HTMLButtonElement>(screen.container, '[data-testid="last"]');

  await assert.visible(screen.getByRole('dialog', { name: 'Keyboard order' }));
  assert.equal(document.activeElement, first);
  assert.equal(disabled.disabled, true);

  await userEvent.keyboard('{Tab}');
  assert.equal(document.activeElement, last);
  await userEvent.keyboard('{Tab}');
  await assert.visible(screen.getByRole('button', { name: 'Done' }));
  assert.equal(document.activeElement, screen.getByRole('button', { name: 'Done' }).element());

  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  assert.equal(document.activeElement, last);
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}');
  assert.equal(document.activeElement, first);
});

test('dialog focuses itself when it has no focusable controls', async () => {
  const screen = await renderZd(
    <Dialog open={true} title="Message" onClose={() => {}}>
      <p>Nothing to act on.</p>
    </Dialog>,
  );
  const dialog = requireElement<HTMLElement>(screen.container, '[role="dialog"]');

  await assert.visible(screen.getByRole('dialog', { name: 'Message' }));
  assert.equal(document.activeElement, dialog);
});
