import type { QamContext } from './context.ts';

/**
 * The visible Steam surface currently hosting the panel.
 *
 * Plugin CSS, modals, the file picker and the panel itself must use this document instead of the
 * `SharedJSContext` document the bundle may have been evaluated in.
 */
let current: QamContext | null = null;

export function setSurfaceContext(context: QamContext | null): void {
  current = context;
}

export function surfaceContext(): QamContext | null {
  return current;
}

export function surfaceDocument(): Document {
  return current?.document ?? globalThis.document;
}

export function surfaceWindow(): Window {
  return current?.window ?? globalThis.window;
}
