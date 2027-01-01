/**
 * Native button primitive for ZeroDeck UI.
 *
 * Renders a real `<button type="button">` so Steam's spatial navigation, keyboard and gamepad
 * activation keep working. Icon-only buttons must supply an explicit accessible name.
 */

import type { ReactNode } from 'react';

/** Visual role of a button; `secondary` is the neutral default. */
export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';

/** Props shared by text and icon-only buttons. */
export interface ButtonCommonProps {
  variant?: ButtonVariant;
  onClick?: () => void;
  disabled?: boolean;
  busy?: boolean;
  className?: string;
  children?: ReactNode;
  title?: string;
  role?: 'button' | 'tab';
  'aria-label'?: string;
  'aria-selected'?: boolean;
  'data-testid'?: string;
}

/** Icon-only buttons require `aria-label`; text buttons may omit it. */
export type ButtonProps =
  | (ButtonCommonProps & { iconOnly: true; 'aria-label': string })
  | (ButtonCommonProps & { iconOnly?: false });

/** ZeroDeck button primitive. Controlled: all state is supplied by the caller. */
export function Button(props: ButtonProps): ReactNode {
  const {
    variant = 'secondary',
    onClick,
    disabled = false,
    busy = false,
    iconOnly = false,
    className,
    children,
    title,
    role,
  } = props;
  const ariaLabel = props['aria-label'];
  if (iconOnly && (typeof ariaLabel !== 'string' || ariaLabel.trim().length === 0)) {
    throw new Error('Button: icon-only buttons require a non-empty aria-label');
  }
  const classes = [
    'zd-button',
    `zd-button--${variant}`,
    iconOnly ? 'zd-button--icon' : null,
    className ?? null,
  ]
    .filter((name): name is string => name !== null && name.length > 0)
    .join(' ');
  // Busy keeps the control focusable (no native `disabled`) while suppressing activation; an
  // explicit `disabled` still removes it from focus and activation natively.
  const shared = {
    type: 'button' as const,
    className: classes,
    onClick: disabled || busy ? undefined : onClick,
    'aria-label': ariaLabel,
    disabled,
    'aria-disabled': busy ? true : undefined,
    'aria-busy': busy ? true : undefined,
    'data-testid': props['data-testid'],
    title,
  };
  if (role === 'tab') {
    return (
      <button {...shared} role="tab" aria-selected={props['aria-selected']}>
        {children}
      </button>
    );
  }
  return (
    <button {...shared} role={role}>
      {children}
    </button>
  );
}
