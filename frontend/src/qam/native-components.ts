/** Stable React fallbacks for native QAM primitives when Steam components are unavailable. */

import { createElement, type ReactNode } from 'react';

/** Props accepted by the native fallback wrappers; unknown attributes forward to the element. */
export interface NativeFocusableProps {
  children?: ReactNode;
  [key: string]: unknown;
}

/** Stable wrapper for Steam's focusable primitive; falls back to a keyboard-focusable div. */
export function NativeFocusable(props: NativeFocusableProps): ReactNode {
  const { children, ...rest } = props;
  return createElement('div', { ...rest, tabIndex: rest.tabIndex ?? 0 }, children);
}

/** Stable row used by native panels when the Steam component cannot be resolved. */
export function NativeButtonRow(props: NativeFocusableProps): ReactNode {
  const { children, ...rest } = props;
  return createElement(
    'div',
    { ...rest, className: rest.className ?? 'zerodeck-qam-actions' },
    children,
  );
}
