/**
 * Focus and activation handling for the QAM panel in the visible Steam document.
 *
 * Spatial navigation stays with Steam; this module only moves focus on open/close and handles
 * Enter/Space activation and Back when focus is inside the panel.
 */

import type { QamContext } from './context.ts';

const FOCUSABLE = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';

/** Focuses the first focusable element inside a panel. */
export function focusFirst(container: HTMLElement): void {
  const element = container.querySelector<HTMLElement>(FOCUSABLE);
  element?.focus();
}

/** Restores focus to the opener, or to the overlay toggle when the opener is gone. */
export function restoreFocus(previous: HTMLElement | null, context: QamContext): void {
  if (previous?.isConnected) {
    previous.focus();
    return;
  }
  const fallback =
    context.document.querySelector<HTMLElement>('[data-testid="zerodeck-qam-toggle"]') ??
    context.document.querySelector<HTMLElement>(
      '[data-testid="zerodeck-qam-native-landing"] button',
    );
  fallback?.focus();
}

/**
 * Handles the keys Steam routes to the page. Spatial navigation remains Steam's responsibility;
 * this only implements activation and the back action.
 */
export function handleGamepadKey(
  event: KeyboardEvent,
  context: QamContext,
  active = true,
): boolean {
  if (!active) return false;
  const panel = context.document.getElementById('zerodeck-qam-panel');
  const focused = context.document.activeElement as HTMLElement | null;
  // Never intercept Steam's own navigation while the ZeroDeck panel is closed, unfocused or the
  // event belongs to a sibling document region.
  if (!panel || !focused || !panel.contains(focused)) return false;
  if (event.key === 'Escape') {
    event.preventDefault();
    const CustomEventCtor =
      (context.window as unknown as { CustomEvent?: typeof CustomEvent }).CustomEvent ??
      CustomEvent;
    context.window.dispatchEvent(new CustomEventCtor('zerodeck:qam-back'));
    return true;
  }
  if (event.key === 'Enter' || event.key === ' ') {
    const tag = focused.tagName?.toLowerCase() ?? '';
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return false;
    event.preventDefault();
    focused.click();
    return true;
  }
  return false;
}
