// @vitest-environment jsdom

import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import type { QamContext } from '../src/qam/context.ts';
import { focusElement, focusFirst, handleGamepadKey, restoreFocus } from '../src/qam/focus.ts';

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

test('FOCUSABLE skips disabled, aria-disabled, hidden and tabindex=-1 controls', () => {
  const container = document.createElement('div');
  const disabled = document.createElement('button');
  disabled.disabled = true;
  const ariaDisabled = document.createElement('button');
  ariaDisabled.setAttribute('aria-disabled', 'true');
  const hidden = document.createElement('button');
  hidden.hidden = true;
  const removedFromTab = document.createElement('button');
  removedFromTab.tabIndex = -1;
  const enabled = document.createElement('button');
  container.append(disabled, ariaDisabled, hidden, removedFromTab, enabled);
  document.body.append(container);
  focusFirst(container);
  assert.equal(document.activeElement, enabled);
  container.remove();
});

test('focusElement focuses with preventScroll and scrolls the nearest ancestor', () => {
  const button = document.createElement('button');
  document.body.append(button);
  let focusOptions: FocusOptions | undefined;
  let scrollOptions: ScrollIntoViewOptions | undefined;
  button.focus = ((options?: FocusOptions) => {
    focusOptions = options;
  }) as typeof button.focus;
  button.scrollIntoView = ((arg?: boolean | ScrollIntoViewOptions) => {
    scrollOptions = arg as ScrollIntoViewOptions;
  }) as typeof button.scrollIntoView;
  assert.equal(focusElement(button), true);
  assert.deepEqual(focusOptions, { preventScroll: true });
  assert.deepEqual(scrollOptions, { block: 'nearest', inline: 'nearest' });
  button.remove();
});

test('a repeated activation keydown is prevented but does not click twice', () => {
  let clicks = 0;
  const active = {
    tagName: 'BUTTON',
    click: () => {
      clicks += 1;
    },
  } as unknown as HTMLElement;
  const { context } = fakeContext();
  (context.document as unknown as { activeElement: HTMLElement }).activeElement = active;
  let prevented = false;
  const handled = handleGamepadKey(
    {
      key: 'Enter',
      repeat: true,
      preventDefault: () => {
        prevented = true;
      },
    } as KeyboardEvent,
    context,
  );
  assert.equal(handled, true);
  assert.equal(prevented, true);
  assert.equal(clicks, 0);
});

test('a repeated Escape is prevented without dispatching back twice', () => {
  const { context, dispatched } = fakeContext();
  let prevented = false;
  const handled = handleGamepadKey(
    {
      key: 'Escape',
      repeat: true,
      preventDefault: () => {
        prevented = true;
      },
    } as KeyboardEvent,
    context,
  );
  assert.equal(handled, true);
  assert.equal(prevented, true);
  assert.deepEqual(dispatched, []);
});

test('Enter activates a checkbox while text input Enter still passes through', () => {
  const panel = document.createElement('div');
  panel.id = 'zerodeck-qam-panel';
  const toggle = document.createElement('input');
  toggle.type = 'checkbox';
  let clicks = 0;
  toggle.addEventListener('click', () => {
    clicks += 1;
  });
  const text = document.createElement('input');
  text.type = 'text';
  panel.append(toggle, text);
  document.body.append(panel);
  const context = { window, document } as unknown as QamContext;

  toggle.focus();
  const enter = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true });
  assert.equal(handleGamepadKey(enter, context), true);
  assert.equal(enter.defaultPrevented, true);
  assert.equal(toggle.checked, true);
  assert.equal(clicks, 1);

  text.focus();
  const textEnter = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true });
  assert.equal(handleGamepadKey(textEnter, context), false);
  assert.equal(textEnter.defaultPrevented, false);
  assert.equal(clicks, 1);
  panel.remove();
});

test('restoreFocus skips removed and hidden elements and uses a visible fallback', () => {
  const hiddenPrevious = document.createElement('button');
  document.body.append(hiddenPrevious);
  hiddenPrevious.hidden = true;
  const hiddenToggle = document.createElement('button');
  hiddenToggle.dataset.testid = 'zerodeck-qam-toggle';
  hiddenToggle.hidden = true;
  const landing = document.createElement('section');
  landing.dataset.testid = 'zerodeck-qam-native-landing';
  const landingButton = document.createElement('button');
  landing.append(landingButton);
  document.body.append(hiddenToggle, landing);
  const removed = document.createElement('button');

  restoreFocus(removed, { window, document } as unknown as QamContext);
  assert.equal(document.activeElement, landingButton);

  hiddenPrevious.hidden = false;
  restoreFocus(hiddenPrevious, { window, document } as unknown as QamContext);
  assert.equal(document.activeElement, hiddenPrevious);

  hiddenPrevious.remove();
  landing.remove();
  hiddenToggle.remove();
});
