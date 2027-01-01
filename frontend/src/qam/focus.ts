/**
 * Focus and activation handling for the QAM panel in the visible Steam document.
 *
 * Spatial navigation stays with Steam; this module only moves focus on open/close and handles
 * Enter/Space activation and Back when focus is inside the panel.
 */

import type { QamContext } from './context.ts';

const FOCUSABLE = [
  'button:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[href]:not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'input:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'select:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'textarea:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"]):not([disabled]):not([aria-disabled="true"]):not([hidden])',
].join(', ');

function isVisibleTarget(element: HTMLElement): boolean {
  if (element.isConnected === false) return false;
  const view = element.ownerDocument?.defaultView;
  for (let node: HTMLElement | null = element; node; node = node.parentElement) {
    if (node.hidden === true || node.hasAttribute?.('hidden')) return false;
    if (node.getAttribute?.('aria-hidden') === 'true') return false;
    if (node.hasAttribute?.('disabled')) return false;
    if (node.style?.display === 'none' || node.style?.visibility === 'hidden') return false;
    if (typeof view?.getComputedStyle === 'function') {
      const style = view.getComputedStyle(node);
      if (style.display === 'none' || style.visibility === 'hidden') return false;
    }
  }
  return true;
}

/**
 * Focuses an element without scrolling it into view first, then scrolls the nearest scrollable
 * ancestor just enough to expose it. Returns true when the element is a usable focus target.
 */
export function focusElement(element: HTMLElement | null | undefined): boolean {
  if (!element || typeof element.focus !== 'function') return false;
  if (!isVisibleTarget(element)) return false;
  element.focus({ preventScroll: true });
  if (typeof element.scrollIntoView === 'function') {
    element.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
  return true;
}

function focusableElements(container: HTMLElement): HTMLElement[] {
  if (typeof container.querySelectorAll === 'function') {
    return [...container.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(isVisibleTarget);
  }
  const single = container.querySelector<HTMLElement>(FOCUSABLE);
  return single ? [single] : [];
}

/** Focuses the first focusable element inside a panel. */
export function focusFirst(container: HTMLElement): void {
  const element = focusableElements(container)[0];
  if (element) focusElement(element);
}

/** Restores focus to the opener, or to a visible overlay toggle/native landing fallback. */
export function restoreFocus(previous: HTMLElement | null, context: QamContext): void {
  if (previous && previous !== context.document.body && focusElement(previous)) return;
  for (const selector of [
    '[data-testid="zerodeck-qam-toggle"]',
    '[data-testid="zerodeck-qam-native-landing"] button',
  ]) {
    const fallback = context.document.querySelector<HTMLElement>(selector);
    if (fallback && focusElement(fallback)) return;
  }
}

function isControlDisabled(element: HTMLElement): boolean {
  if (element.hasAttribute?.('disabled')) return true;
  if (element.getAttribute?.('aria-disabled') === 'true') return true;
  return (element as HTMLButtonElement).disabled === true;
}

function inputType(element: HTMLElement): string {
  const type = (element as HTMLInputElement).type ?? element.getAttribute?.('type') ?? 'text';
  return String(type).toLowerCase();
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
    if (event.repeat === true) return true;
    const CustomEventCtor =
      (context.window as unknown as { CustomEvent?: typeof CustomEvent }).CustomEvent ??
      CustomEvent;
    context.window.dispatchEvent(new CustomEventCtor('zerodeck:qam-back'));
    return true;
  }
  if (event.key === 'Enter' || event.key === ' ') {
    const tag = focused.tagName?.toLowerCase() ?? '';
    if (tag === 'textarea' || tag === 'select') return false;
    if (tag === 'input') {
      const type = inputType(focused);
      // Text-like inputs keep native typing, Enter and Space behaviour (including repeats).
      if (type !== 'checkbox' && type !== 'radio') return false;
      // Space toggles checkboxes/radios natively; only Enter needs explicit activation.
      if (event.key === ' ') return false;
    }
    if (event.repeat === true) {
      event.preventDefault();
      return true;
    }
    if (isControlDisabled(focused)) {
      event.preventDefault();
      return true;
    }
    event.preventDefault();
    focused.click();
    return true;
  }
  return false;
}
