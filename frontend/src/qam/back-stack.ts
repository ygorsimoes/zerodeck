/**
 * Per-panel LIFO back stack for QAM overlays.
 *
 * This module has no DOM or React imports: the shell owns one stack, pushes close handlers for
 * open dialogs or pickers, and routes the Back action through `back()`. A false result means no
 * overlay consumed Back and the shell may close the panel itself.
 */

/** A callback registered to consume one Back action. */
export type BackHandler = () => void;

/** LIFO stack of Back handlers for one QAM panel. */
export interface BackStack {
  /** Appends a handler on top of the stack. */
  push(handler: BackHandler): void;
  /** Removes the top handler without invoking it; true when one existed. */
  pop(): boolean;
  /** Pops and invokes the top handler; true when one was invoked. */
  back(): boolean;
  /** Returns the number of registered handlers. */
  size(): number;
}

/** Creates an empty per-panel Back stack. */
export function createBackStack(): BackStack {
  const handlers: BackHandler[] = [];
  return {
    push(handler) {
      handlers.push(handler);
    },
    pop() {
      return handlers.pop() !== undefined;
    },
    back() {
      const handler = handlers.pop();
      if (!handler) return false;
      handler();
      return true;
    },
    size() {
      return handlers.length;
    },
  };
}
