/**
 * Controlled confirmation dialog built on the presentational `Dialog` primitive.
 *
 * Visibility and the resolved answer are owned by `QamApp`; this component only renders the
 * title, message and the Cancel/Confirm actions. Back/Escape handling and focus restoration stay
 * with the QAM shell and the Dialog primitive.
 */

import type { ReactNode } from 'react';

import { Button, Dialog } from '../ui/index.ts';

/** Props for one ZeroDeck confirmation prompt. */
export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Controlled confirmation prompt using the shared Dialog and Button primitives. */
export function ConfirmDialog(props: ConfirmDialogProps): ReactNode {
  const {
    open,
    title,
    message,
    confirmLabel = 'Confirm',
    cancelLabel = 'Cancel',
    onConfirm,
    onCancel,
  } = props;
  return (
    <div className="zd-ui">
      <Dialog
        open={open}
        title={title}
        onClose={onCancel}
        actions={
          <>
            <Button variant="secondary" data-testid="zerodeck-confirm-cancel" onClick={onCancel}>
              {cancelLabel}
            </Button>
            <Button variant="danger" data-testid="zerodeck-confirm-confirm" onClick={onConfirm}>
              {confirmLabel}
            </Button>
          </>
        }
      >
        <p>{message}</p>
      </Dialog>
    </div>
  );
}
