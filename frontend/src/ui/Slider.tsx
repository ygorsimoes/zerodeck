/**
 * Controlled range slider primitive built on native `<input type="range">`.
 *
 * Arrow-key adjustment and Steam focus navigation stay native; `valueText` is exposed as
 * `aria-valuetext` when the raw numeric value is not self-explanatory.
 */

import type { ReactNode } from 'react';

/** Props for the controlled ZeroDeck slider. */
export interface SliderProps {
  value: number;
  min?: number;
  max?: number;
  step?: number;
  onChange: (value: number) => void;
  label: string;
  valueText?: string;
  disabled?: boolean;
  /** Optional control id; when present the label is associated via `htmlFor`. */
  id?: string;
  className?: string;
}

/** ZeroDeck slider primitive. Controlled: `value` and `onChange` are owned by the caller. */
export function Slider(props: SliderProps): ReactNode {
  const {
    value,
    min = 0,
    max = 100,
    step = 1,
    onChange,
    label,
    valueText,
    disabled = false,
    id,
    className,
  } = props;
  const classes = ['zd-slider', className ?? null]
    .filter((name): name is string => name !== null && name.length > 0)
    .join(' ');
  const displayed = valueText ?? String(value);
  return (
    <div className={classes}>
      <div className="zd-slider__header">
        {id ? (
          <label className="zd-slider__label" htmlFor={id}>
            {label}
          </label>
        ) : (
          <span className="zd-slider__label">{label}</span>
        )}
        <output className="zd-slider__value" htmlFor={id}>
          {displayed}
        </output>
      </div>
      <input
        id={id}
        type="range"
        className="zd-slider__input"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        aria-label={id ? undefined : label}
        aria-valuetext={valueText}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </div>
  );
}
