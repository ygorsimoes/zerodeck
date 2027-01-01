/**
 * Controlled modal dialog primitive.
 *
 * Back/Escape ownership stays with the QAM shell: this component installs no Escape listener.
 * The parent supplies `onClose` and routes the existing `zerodeck:qam-back` event (or the QAM
 * key handler in `frontend/src/qam/focus.ts`) to it while the dialog is open. On open the dialog
 * focuses its first enabled control (falling back to the dialog itself), traps Tab/Shift+Tab
 * inside, and restores the previously focused element when it closes.
 */

import { type ReactNode, useEffect, useRef } from 'react';

const FOCUSABLE = [
  'button:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[href]:not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'input:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'select:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'textarea:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"]):not([disabled]):not([aria-disabled="true"]):not([hidden])',
].join(', ');

/** Props for the controlled ZeroDeck dialog. */
export interface DialogProps {
  open: boolean;
  title: string;
  /** Optional explicit heading id for `aria-labelledby`; otherwise `aria-label={title}` is used. */
  titleId?: string;
  onClose: () => void;
  children?: ReactNode;
  actions?: ReactNode;
  className?: string;
}

function isUsableTarget(element: HTMLElement | null | undefined): element is HTMLElement {
  if (!element || typeof element.focus !== 'function') return false;
  if (element.isConnected === false) return false;
  if (element.hasAttribute?.('disabled')) return false;
  if ((element as HTMLButtonElement).disabled === true) return false;
  const view = element.ownerDocument?.defaultView;
  for (let node: HTMLElement | null = element; node; node = node.parentElement) {
    if (node.hidden === true || node.hasAttribute?.('hidden')) return false;
    if (node.getAttribute?.('aria-hidden') === 'true') return false;
    if (node.style?.display === 'none' || node.style?.visibility === 'hidden') return false;
    if (typeof view?.getComputedStyle === 'function') {
      const style = view.getComputedStyle(node);
      if (style.display === 'none' || style.visibility === 'hidden') return false;
    }
  }
  return true;
}

function focusControl(element: HTMLElement): void {
  element.focus({ preventScroll: true });
  if (typeof element.scrollIntoView === 'function') {
    element.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
}

function focusableControls(container: HTMLElement): HTMLElement[] {
  return [...container.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(isUsableTarget);
}

function trapTab(event: KeyboardEvent, dialog: HTMLElement): void {
  if (event.key !== 'Tab') return;
  event.preventDefault();
  event.stopPropagation();
  const controls = focusableControls(dialog);
  if (controls.length === 0) {
    focusControl(dialog);
    return;
  }
  const active = dialog.ownerDocument.activeElement as HTMLElement | null;
  const index = active ? controls.indexOf(active) : -1;
  const nextIndex = event.shiftKey
    ? index <= 0
      ? controls.length - 1
      : index - 1
    : index === -1 || index >= controls.length - 1
      ? 0
      : index + 1;
  const next = controls[nextIndex];
  if (next) focusControl(next);
}

/** ZeroDeck dialog primitive. Controlled: visibility and close behavior are owned by the parent. */
export function Dialog(props: DialogProps): ReactNode {
  const { open, title, titleId, children, actions, className } = props;
  const dialogRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const dialog = dialogRef.current;
    if (!dialog) return;
    const ownerDocument = dialog.ownerDocument;
    const previous = ownerDocument.activeElement as HTMLElement | null;
    const first = focusableControls(dialog)[0];
    focusControl(first ?? dialog);
    const onKeyDown = (event: KeyboardEvent) => trapTab(event, dialog);
    dialog.addEventListener('keydown', onKeyDown);
    return () => {
      dialog.removeEventListener('keydown', onKeyDown);
      if (previous && previous !== ownerDocument.body && isUsableTarget(previous)) {
        focusControl(previous);
      }
    };
  }, [open]);

  if (!open) return null;
  const classes = ['zd-dialog', className ?? null]
    .filter((name): name is string => name !== null && name.length > 0)
    .join(' ');
  return (
    <div className="zd-dialog-backdrop">
      <div
        ref={dialogRef}
        className={classes}
        role="dialog"
        aria-modal="true"
        aria-label={titleId ? undefined : title}
        aria-labelledby={titleId}
        tabIndex={-1}
        data-zd-dialog="true"
      >
        <header className="zd-dialog__header">
          <h2 id={titleId} className="zd-dialog__title">
            {title}
          </h2>
        </header>
        <div className="zd-dialog__body">{children}</div>
        {actions ? <footer className="zd-dialog__actions">{actions}</footer> : null}
      </div>
    </div>
  );
}
