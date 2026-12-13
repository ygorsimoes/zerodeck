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
  context.document.querySelector<HTMLElement>('[data-testid="zerodeck-qam-toggle"]')?.focus();
}

/**
 * Handles the keys Steam routes to the page. Spatial navigation remains Steam's responsibility;
 * this only implements activation and the back action.
 */
export function handleGamepadKey(event: KeyboardEvent, context: QamContext): boolean {
  if (event.key === 'Escape') {
    event.preventDefault();
    const CustomEventCtor =
      (context.window as unknown as { CustomEvent?: typeof CustomEvent }).CustomEvent ??
      CustomEvent;
    context.window.dispatchEvent(new CustomEventCtor('zerodeck:qam-back'));
    return true;
  }
  if (event.key === 'Enter' || event.key === ' ') {
    const active = context.document.activeElement as HTMLElement | null;
    if (active && active !== context.document.body) {
      event.preventDefault();
      active.click();
      return true;
    }
  }
  return false;
}
