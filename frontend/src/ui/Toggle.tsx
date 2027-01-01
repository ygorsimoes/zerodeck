/**
 * Controlled switch primitive built on a native checkbox with `role="switch"`.
 *
 * The wrapping `<label>` gives the whole row a 44px hit target and an accessible name without
 * needing `useId` or a React context.
 */

import type { ReactNode } from 'react';

/** Props for the controlled ZeroDeck toggle. */
export interface ToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
  className?: string;
}

/** ZeroDeck toggle primitive. Controlled: `checked` and `onChange` are owned by the caller. */
export function Toggle(props: ToggleProps): ReactNode {
  const { checked, onChange, label, description, disabled = false, className } = props;
  const classes = ['zd-toggle', disabled ? 'zd-toggle--disabled' : null, className ?? null]
    .filter((name): name is string => name !== null && name.length > 0)
    .join(' ');
  return (
    <label className={classes}>
      <span className="zd-toggle__text">
        <span className="zd-toggle__label">{label}</span>
        {description ? <span className="zd-toggle__description">{description}</span> : null}
      </span>
      <input
        type="checkbox"
        role="switch"
        aria-checked={checked}
        className="zd-toggle__input"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}
