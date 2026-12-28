/** Shared native-tab visibility signal owned by Steam, not by the React panel. */
export interface QamVisibilityStore {
  get(): boolean | null;
  set(visible: boolean): void;
  subscribe(listener: (visible: boolean) => void): () => void;
}

/** Creates the shared visibility store; listeners fire only when the value actually changes. */
export function createQamVisibilityStore(initial: boolean | null = null): QamVisibilityStore {
  let visible = initial;
  const listeners = new Set<(visible: boolean) => void>();
  return {
    get: () => visible,
    set: (next) => {
      if (visible === next) return;
      visible = next;
      for (const listener of listeners) listener(next);
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
