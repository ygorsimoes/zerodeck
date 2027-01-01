import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import type { QamContext } from '../src/qam/context.ts';
import { focusFirst, handleGamepadKey, restoreFocus } from '../src/qam/focus.ts';

function fakeContext(): {
  context: QamContext;
  dispatched: string[];
  focused: () => HTMLElement | null;
} {
  const active = {
    tagName: 'BUTTON',
    click: () => {},
  } as unknown as HTMLElement;
  const panel = {
    contains: (node: unknown) => node === document.activeElement,
  };
  const document = {
    activeElement: active as HTMLElement | null,
    querySelector: (_selector: string) => null,
    getElementById: (_id: string) => panel,
    body: {},
  };
  const window = {
    dispatchEvent: (event: Event) => {
      dispatched.push(event.type);
      return true;
    },
    CustomEvent,
  };
  const dispatched: string[] = [];
  const context = {
    window: window as unknown as Window,
    document: document as unknown as Document,
  };
  return { context, dispatched, focused: () => active };
}

test('focusFirst focuses the first focusable child', () => {
  let focused = false;
  const button = {
    focus: () => {
      focused = true;
    },
  };
  const container = {
    querySelector: () => button,
  } as unknown as HTMLElement;
  focusFirst(container);
  assert.equal(focused, true);
});

test('restoreFocus returns focus to the previous connected element', () => {
  let focused = false;
  const previous = {
    isConnected: true,
    focus: () => {
      focused = true;
    },
  } as unknown as HTMLElement;
  restoreFocus(previous, fakeContext().context);
  assert.equal(focused, true);
});

test('Escape dispatches the native back event and prevents default', () => {
  const { context, dispatched } = fakeContext();
  let prevented = false;
  const handled = handleGamepadKey(
    {
      key: 'Escape',
      preventDefault: () => {
        prevented = true;
      },
    } as KeyboardEvent,
    context,
  );
  assert.equal(handled, true);
  assert.equal(prevented, true);
  assert.deepEqual(dispatched, ['zerodeck:qam-back']);
});

test('Enter activates the focused control', () => {
  let clicked = false;
  const active = {
    tagName: 'BUTTON',
    click: () => {
      clicked = true;
    },
  } as unknown as HTMLElement;
  const { context } = fakeContext();
  (context.document as unknown as { activeElement: HTMLElement }).activeElement = active;
  let prevented = false;
  const handled = handleGamepadKey(
    {
      key: 'Enter',
      preventDefault: () => {
        prevented = true;
      },
    } as KeyboardEvent,
    context,
  );
  assert.equal(handled, true);
  assert.equal(prevented, true);
  assert.equal(clicked, true);
});

test('a closed or unfocused QAM does not intercept keys', () => {
  const { context } = fakeContext();
  let prevented = false;
  assert.equal(
    handleGamepadKey(
      {
        key: 'Escape',
        preventDefault: () => {
          prevented = true;
        },
      } as KeyboardEvent,
      context,
      false,
    ),
    false,
  );
  assert.equal(prevented, false);
  (context.document as unknown as { activeElement: HTMLElement | null }).activeElement = null;
  assert.equal(
    handleGamepadKey(
      {
        key: 'Escape',
        preventDefault: () => {
          prevented = true;
        },
      } as KeyboardEvent,
      context,
    ),
    false,
  );
});

test('Enter is not stolen from a focused input', () => {
  const { context } = fakeContext();
  const input = { tagName: 'INPUT', click: () => {} } as unknown as HTMLElement;
  (context.document as unknown as { activeElement: HTMLElement }).activeElement = input;
  assert.equal(
    handleGamepadKey({ key: 'Enter', preventDefault: () => {} } as KeyboardEvent, context),
    false,
  );
});
