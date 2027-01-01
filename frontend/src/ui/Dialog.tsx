/**
 * Controlled modal dialog primitive.
 *
 * Back/Escape ownership stays with the QAM shell: this component installs no keyboard listener.
 * The parent supplies `onClose` and routes the existing `zerodeck:qam-back` event (or the QAM
 * key handler in `frontend/src/qam/focus.ts`) to it while the dialog is open. On open the dialog
 * focuses its first focusable control (falling back to the dialog itself) and restores the
 * previously focused element when it closes.
 */

import { type ReactNode, useEffect, useRef } from 'react';

const FOCUSABLE = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';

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
    const first = dialog.querySelector<HTMLElement>(FOCUSABLE);
    const target = first ?? dialog;
    if (typeof target.focus === 'function') target.focus();
    return () => {
      if (previous?.isConnected && typeof previous.focus === 'function') {
        previous.focus();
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
