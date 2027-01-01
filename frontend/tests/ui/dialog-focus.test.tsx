// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { act } from 'react';
import { createRoot } from 'react-dom/client';

import { Dialog } from '../../src/ui/Dialog.tsx';

function keydown(target: HTMLElement, key: string, shiftKey = false): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, shiftKey, bubbles: true, cancelable: true });
  target.dispatchEvent(event);
  return event;
}

test('Dialog focuses its first enabled control and traps Tab/Shift+Tab', async () => {
  const opener = document.createElement('button');
  opener.textContent = 'Open dialog';
  document.body.append(opener);
  opener.focus();
  const container = document.createElement('div');
  document.body.append(container);
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const root = createRoot(container);
  let closed = 0;
  const render = async (open: boolean) => {
    await act(async () => {
      root.render(
        <Dialog
          open={open}
          title="Confirm uninstall"
          onClose={() => {
            closed += 1;
          }}
          actions={
            <button type="button" id="dialog-cancel">
              Cancel
            </button>
          }
        >
          <button type="button" disabled>
            Disabled
          </button>
          <button type="button" aria-disabled="true">
            Aria disabled
          </button>
          <button type="button" hidden>
            Hidden
          </button>
          <button type="button" tabIndex={-1}>
            Removed from tab order
          </button>
          <button type="button" id="dialog-first">
            First
          </button>
          <input id="dialog-input" type="text" />
        </Dialog>,
      );
    });
  };
  try {
    await render(true);
    const dialog = document.querySelector<HTMLElement>('[data-zd-dialog]');
    assert.ok(dialog);
    assert.equal(dialog.getAttribute('role'), 'dialog');
    assert.equal(dialog.getAttribute('aria-modal'), 'true');
    const first = document.getElementById('dialog-first');
    const input = document.getElementById('dialog-input');
    const cancel = document.getElementById('dialog-cancel');
    assert.ok(first && input && cancel);
    assert.equal(document.activeElement, first, 'first enabled control takes focus');

    input.focus();
    await act(async () => {
      keydown(input, 'Tab');
    });
    assert.equal(document.activeElement, cancel, 'Tab wraps from the last control to the first');

    first.focus();
    await act(async () => {
      keydown(first, 'Tab', true);
    });
    assert.equal(
      document.activeElement,
      cancel,
      'Shift+Tab wraps from the first control to the last',
    );

    cancel.focus();
    await act(async () => {
      const event = keydown(cancel, 'Tab');
      assert.equal(event.defaultPrevented, true);
    });
    assert.equal(document.activeElement, first);

    await act(async () => {
      keydown(dialog, 'Escape');
    });
    assert.equal(closed, 0, 'Dialog installs no Escape listener; the parent stack owns Back');

    await render(false);
    assert.equal(document.activeElement, opener, 'closing restores the previously focused element');
  } finally {
    await act(async () => {
      root.unmount();
    });
    container.remove();
    opener.remove();
  }
});

test('Dialog falls back to itself when it has no enabled controls', async () => {
  const container = document.createElement('div');
  document.body.append(container);
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const root = createRoot(container);
  try {
    await act(async () => {
      root.render(
        <Dialog open title="Read only" onClose={() => {}}>
          <button type="button" disabled>
            Disabled
          </button>
        </Dialog>,
      );
    });
    const dialog = document.querySelector<HTMLElement>('[data-zd-dialog]');
    assert.ok(dialog);
    assert.equal(document.activeElement, dialog);
    await act(async () => {
      const event = keydown(dialog, 'Tab');
      assert.equal(event.defaultPrevented, true);
    });
    assert.equal(document.activeElement, dialog);
  } finally {
    await act(async () => {
      root.unmount();
    });
    container.remove();
  }
});

test('Dialog does not restore focus to a removed or hidden opener', async () => {
  const opener = document.createElement('button');
  document.body.append(opener);
  opener.focus();
  const container = document.createElement('div');
  document.body.append(container);
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const root = createRoot(container);
  const render = async (open: boolean) => {
    await act(async () => {
      root.render(
        <Dialog open={open} title="Confirm" onClose={() => {}}>
          <button type="button">OK</button>
        </Dialog>,
      );
    });
  };
  try {
    await render(true);
    opener.hidden = true;
    await render(false);
    assert.notEqual(document.activeElement, opener);

    opener.hidden = false;
    opener.focus();
    await render(true);
    opener.remove();
    await render(false);
    assert.notEqual(document.activeElement, opener);
  } finally {
    await act(async () => {
      root.unmount();
    });
    container.remove();
    opener.remove();
  }
});
