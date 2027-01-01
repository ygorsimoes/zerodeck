/**
 * Form field primitive that owns label, description and error wiring.
 *
 * The caller supplies an explicit `id` (no `useId` in the Steam React contract) and either a
 * control node or a render function receiving the `id`, `aria-invalid` and `aria-describedby`
 * attributes to spread on the native control.
 */

import type { ReactNode } from 'react';

/** Attributes Field builds for its control; spread these onto a native input/select/textarea. */
export interface FieldControlProps {
  id: string;
  'aria-describedby'?: string;
  'aria-invalid'?: true;
}

/** Props for the ZeroDeck field wrapper. */
export interface FieldProps {
  id: string;
  label: string;
  description?: string;
  error?: string;
  className?: string;
  children?: ReactNode;
  /** Renders the control with Field's id/aria wiring; preferred over a plain child node. */
  renderControl?: (control: FieldControlProps) => ReactNode;
}

/** Builds the aria wiring for a field control from its description and error presence. */
export function fieldControlProps(
  id: string,
  options: { description?: string; error?: string } = {},
): FieldControlProps {
  const describedBy = [
    options.description ? `${id}-description` : null,
    options.error ? `${id}-error` : null,
  ]
    .filter((value): value is string => value !== null)
    .join(' ');
  return {
    id,
    ...(describedBy ? { 'aria-describedby': describedBy } : {}),
    ...(options.error ? { 'aria-invalid': true as const } : {}),
  };
}

/** ZeroDeck form field primitive. Controlled: display text and error come from props. */
export function Field(props: FieldProps): ReactNode {
  const { id, label, description, error, className, children, renderControl } = props;
  const classes = ['zd-field', className ?? null]
    .filter((name): name is string => name !== null && name.length > 0)
    .join(' ');
  const control = fieldControlProps(id, { description, error });
  return (
    <div className={classes}>
      <label className="zd-field__label" htmlFor={id}>
        {label}
      </label>
      {description ? (
        <p className="zd-field__description" id={`${id}-description`}>
          {description}
        </p>
      ) : null}
      {renderControl ? renderControl(control) : children}
      {error ? (
        <p className="zd-field__error" id={`${id}-error`}>
          {error}
        </p>
      ) : null}
    </div>
  );
}
