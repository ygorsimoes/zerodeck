/**
 * ZeroDeck UI design tokens and isolated component styles.
 *
 * Everything is scoped under `.zd-ui` and rendered once by `UiStyles` next to the legacy QAM
 * stylesheet. The stylesheet is a plain string injected through a `<style>` element because this
 * frontend has no HTML entry or CSS asset loader.
 *
 * Contrast pairs (WCAG 2.1 relative luminance):
 * - text #c6d4df on bg #1b2838: 9.87:1
 * - text #c6d4df on surface #2a475e: 6.42:1
 * - text #c6d4df on surface-hover #32516a: 5.51:1
 * - muted #b0c2d2 on bg #1b2838: 8.17:1
 * - muted #b0c2d2 on surface #2a475e: 5.32:1
 * - muted #b0c2d2 on surface-hover #32516a: 4.56:1
 * - on-accent #ffffff on accent #1b6fa8: 5.40:1 (replaces 2.82:1 #ffffff on #1a9fff)
 * - on-accent #ffffff on accent-hover #2574a9: 5.06:1
 * - on-danger #ffffff on danger #b33a3a: 5.86:1
 * - danger text #ffb3b3 on bg #1b2838: 8.78:1
 * - focus #66c0f4 on bg #1b2838: 7.40:1
 */
export const UI_CSS = `
.zd-ui {
  --zd-color-bg: #1b2838;
  --zd-color-surface: #2a475e;
  --zd-color-surface-hover: #32516a;
  --zd-color-border: #56788f;
  --zd-color-text: #c6d4df;
  --zd-color-text-muted: #b0c2d2;
  --zd-color-accent: #1b6fa8;
  --zd-color-accent-hover: #2574a9;
  --zd-color-on-accent: #ffffff;
  --zd-color-focus: #66c0f4;
  --zd-color-danger: #b33a3a;
  --zd-color-danger-hover: #a33232;
  --zd-color-danger-text: #ffb3b3;
  --zd-color-on-danger: #ffffff;
  --zd-color-ok: #a4d007;
  --zd-color-warn: #e5c07b;
  --zd-space-1: 4px;
  --zd-space-2: 8px;
  --zd-space-3: 12px;
  --zd-space-4: 16px;
  --zd-space-5: 20px;
  --zd-space-6: 24px;
  --zd-radius-sm: 4px;
  --zd-radius-md: 8px;
  --zd-control-min-height: 44px;
  --zd-focus-width: 2px;
  --zd-focus-offset: 2px;
  --zd-motion-fast: 120ms;
  --zd-font-family: "Motiva Sans", "Segoe UI", system-ui, sans-serif;
  --zd-font-size-sm: 12px;
  --zd-font-size-md: 14px;
  --zd-font-size-lg: 16px;
  --zd-font-weight-semibold: 600;
  font-family: var(--zd-font-family);
  font-size: var(--zd-font-size-md);
}

.zd-ui :where(button, input, select, textarea, [tabindex]):focus-visible,
.zd-ui:where(button, input, select, textarea, [tabindex]):focus-visible {
  outline: var(--zd-focus-width) solid var(--zd-color-focus);
  outline-offset: var(--zd-focus-offset);
}

.zd-ui .zd-button {
  box-sizing: border-box;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: var(--zd-space-2);
  min-height: var(--zd-control-min-height);
  padding: 0 var(--zd-space-4);
  border: 1px solid transparent;
  border-radius: var(--zd-radius-sm);
  font-family: inherit;
  font-size: var(--zd-font-size-md);
  font-weight: var(--zd-font-weight-semibold);
  line-height: 1.2;
  cursor: pointer;
  text-align: center;
  transition:
    background-color var(--zd-motion-fast) ease,
    border-color var(--zd-motion-fast) ease,
    color var(--zd-motion-fast) ease;
}

.zd-ui .zd-button--primary {
  background: var(--zd-color-accent);
  border-color: var(--zd-color-accent);
  color: var(--zd-color-on-accent);
}

.zd-ui .zd-button--primary:hover:not(:disabled) {
  background: var(--zd-color-accent-hover);
  border-color: var(--zd-color-accent-hover);
}

.zd-ui .zd-button--secondary {
  background: var(--zd-color-surface);
  border-color: var(--zd-color-border);
  color: var(--zd-color-text);
}

.zd-ui .zd-button--secondary:hover:not(:disabled) {
  background: var(--zd-color-surface-hover);
}

.zd-ui .zd-button--ghost {
  background: transparent;
  border-color: transparent;
  color: var(--zd-color-text);
}

.zd-ui .zd-button--ghost:hover:not(:disabled) {
  background: var(--zd-color-surface);
}

.zd-ui .zd-button--danger {
  background: var(--zd-color-danger);
  border-color: var(--zd-color-danger);
  color: var(--zd-color-on-danger);
}

.zd-ui .zd-button--danger:hover:not(:disabled) {
  background: var(--zd-color-danger-hover);
  border-color: var(--zd-color-danger-hover);
}

.zd-ui .zd-button:disabled,
.zd-ui .zd-button[aria-disabled="true"] {
  cursor: not-allowed;
  opacity: 0.6;
}

.zd-ui .zd-button--icon {
  min-width: var(--zd-control-min-height);
  padding: 0;
}

.zd-ui .zd-button--row {
  display: flex;
  width: 100%;
  justify-content: space-between;
  text-align: left;
}

.zd-ui .zd-button[role="tab"] {
  flex: 1;
  padding: 0 var(--zd-space-3);
}

.zd-ui .zd-button[role="tab"][aria-selected="true"] {
  background: var(--zd-color-accent);
  border-color: var(--zd-color-accent);
  color: var(--zd-color-on-accent);
}

.zd-ui .zd-button[role="tab"][aria-selected="true"]:hover:not(:disabled) {
  background: var(--zd-color-accent-hover);
  border-color: var(--zd-color-accent-hover);
}

.zd-ui .zd-toggle {
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--zd-space-3);
  min-height: var(--zd-control-min-height);
  padding: var(--zd-space-1) 0;
  color: var(--zd-color-text);
  cursor: pointer;
}

.zd-ui .zd-toggle--disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.zd-ui .zd-toggle__text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: var(--zd-space-1);
  min-width: 0;
}

.zd-ui .zd-toggle__label {
  font-size: var(--zd-font-size-md);
  line-height: 1.3;
}

.zd-ui .zd-toggle__description {
  color: var(--zd-color-text-muted);
  font-size: var(--zd-font-size-sm);
  line-height: 1.3;
}

.zd-ui .zd-toggle__input {
  box-sizing: border-box;
  position: relative;
  flex: none;
  width: 44px;
  height: 24px;
  margin: 0;
  border: 1px solid var(--zd-color-border);
  border-radius: 999px;
  background: var(--zd-color-surface-hover);
  appearance: none;
  -webkit-appearance: none;
  cursor: pointer;
  transition: background-color var(--zd-motion-fast) ease;
}

.zd-ui .zd-toggle__input::before {
  content: "";
  position: absolute;
  top: 2px;
  left: 2px;
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: var(--zd-color-text);
  transition: transform var(--zd-motion-fast) ease;
}

.zd-ui .zd-toggle__input:checked {
  background: var(--zd-color-accent);
  border-color: var(--zd-color-accent);
}

.zd-ui .zd-toggle__input:checked::before {
  background: var(--zd-color-on-accent);
  transform: translateX(20px);
}

.zd-ui .zd-toggle__input:disabled {
  cursor: not-allowed;
}

.zd-ui .zd-slider {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: var(--zd-space-2);
  color: var(--zd-color-text);
}

.zd-ui .zd-slider__header {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--zd-space-3);
}

.zd-ui .zd-slider__label {
  font-size: var(--zd-font-size-md);
}

.zd-ui .zd-slider__value {
  color: var(--zd-color-text-muted);
  font-size: var(--zd-font-size-sm);
  font-variant-numeric: tabular-nums;
}

.zd-ui .zd-slider__input {
  box-sizing: border-box;
  width: 100%;
  min-height: var(--zd-control-min-height);
  margin: 0;
  accent-color: var(--zd-color-accent);
  cursor: pointer;
}

.zd-ui .zd-slider__input:disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.zd-ui .zd-field {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: var(--zd-space-1);
  color: var(--zd-color-text);
}

.zd-ui .zd-field__label {
  font-size: var(--zd-font-size-md);
  font-weight: var(--zd-font-weight-semibold);
}

.zd-ui .zd-field__description {
  margin: 0;
  color: var(--zd-color-text-muted);
  font-size: var(--zd-font-size-sm);
  line-height: 1.35;
}

.zd-ui .zd-field__error {
  margin: 0;
  color: var(--zd-color-danger-text);
  font-size: var(--zd-font-size-sm);
  line-height: 1.35;
}

/* Layering contract (scoped to .zd-ui): panel 10001, toggle 10002, dialog 10003, picker 10004.
   5D raises the DFL plugin modal layer above all of these. */
.zd-ui .zd-dialog-backdrop {
  box-sizing: border-box;
  position: fixed;
  inset: 0;
  z-index: 10003;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--zd-space-4);
  background: rgba(0, 0, 0, 0.6);
}

.zd-ui .zd-dialog {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  width: 100%;
  max-width: 32rem;
  max-height: calc(100vh - 2 * var(--zd-space-4));
  border: 1px solid var(--zd-color-border);
  border-radius: var(--zd-radius-md);
  background: var(--zd-color-bg);
  color: var(--zd-color-text);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  overflow: hidden;
}

.zd-ui .zd-dialog__header {
  padding: var(--zd-space-4);
  border-bottom: 1px solid var(--zd-color-surface);
}

.zd-ui .zd-dialog__title {
  margin: 0;
  font-size: var(--zd-font-size-lg);
}

.zd-ui .zd-dialog__body {
  flex: 1;
  padding: var(--zd-space-4);
  overflow: auto;
}

.zd-ui .zd-dialog__actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--zd-space-2);
  padding: var(--zd-space-3) var(--zd-space-4);
  border-top: 1px solid var(--zd-color-surface);
}

@media (prefers-reduced-motion: reduce) {
  .zd-ui .zd-button,
  .zd-ui .zd-toggle__input,
  .zd-ui .zd-toggle__input::before,
  .zd-ui .zd-slider__input {
    transition: none !important;
    animation: none !important;
  }
}

@media (forced-colors: active) {
  .zd-ui .zd-button,
  .zd-ui .zd-toggle__input,
  .zd-ui .zd-slider__input,
  .zd-ui .zd-dialog {
    border: 1px solid ButtonText;
    background: ButtonFace;
    color: ButtonText;
    forced-color-adjust: auto;
  }

  .zd-ui :where(button, input, select, textarea, [tabindex]):focus-visible,
  .zd-ui:where(button, input, select, textarea, [tabindex]):focus-visible {
    outline-color: Highlight;
  }
}
`;
