/**
 * Active visible Steam surface shared by panel hosts, plugin API, modals and the file picker.
 *
 * `SharedJSContext` may evaluate the bundle, but CSS, dialogs and DOM listeners must target the
 * document resolved here instead of that 1×1 context.
 */

import type { QamContext } from './context.ts';

/**
 * The visible Steam surface currently hosting the panel.
 *
 * Plugin CSS, modals, the file picker and the panel itself must use this document instead of the
 * `SharedJSContext` document the bundle may have been evaluated in.
 */
let current: QamContext | null = null;

/** Sets or clears the visible surface used by subsequent DOM and plugin operations. */
export function setSurfaceContext(context: QamContext | null): void {
  current = context;
}

/** Returns the currently mounted visible surface, if any. */
export function surfaceContext(): QamContext | null {
  return current;
}

/** Document that owns panel/plugin DOM, falling back to the current global document. */
export function surfaceDocument(): Document {
  return current?.document ?? globalThis.document;
}

/** Window that owns panel listeners and focus, falling back to the current global window. */
export function surfaceWindow(): Window {
  return current?.window ?? globalThis.window;
}
