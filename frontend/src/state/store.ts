/**
 * Minimal shared store and selector hook built only on Steam's required `useState`/`useEffect`.
 *
 * `set` accepts a value or a functional updater, skips notification when equality holds, and
 * isolates every listener so one failure cannot block the rest. Subscriptions are snapshotted
 * before dispatch, so subscribing or unsubscribing inside a listener is safe.
 */

import { useEffect, useState } from 'react';

/** Receives the committed state after every change. */
type StoreListener<T> = (state: T) => void;
/** Next state value or a reducer-like update function. */
type StoreUpdater<T> = T | ((previous: T) => T);

/** Observable state container with synchronous writes and subscriptions. */
export interface Store<T> {
  get(): T;
  set(next: StoreUpdater<T>): void;
  subscribe(listener: StoreListener<T>): () => void;
}

const identity = <T>(value: T): T => value;

/** Creates a store; `equal` decides whether a write is a no-op (defaults to `Object.is`). */
export function createStore<T>(
  initial: T,
  equal: (previous: T, next: T) => boolean = Object.is,
): Store<T> {
  let state = initial;
  const listeners = new Set<StoreListener<T>>();
  return {
    get: () => state,
    set: (next) => {
      const value = typeof next === 'function' ? (next as (previous: T) => T)(state) : next;
      if (equal(state, value)) return;
      state = value;
      for (const listener of [...listeners]) {
        try {
          listener(state);
        } catch {
          // A throwing listener must not prevent other subscribers or the writer from finishing.
        }
      }
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/**
 * Subscribes a component to `store`. Selectors should be stable (module-level or memoized): a new
 * selector identity resubscribes the effect, and `equal` compares selected values (default
 * `Object.is`) so a store write skips renders when the selected slice is unchanged.
 */
export function useStore<T, S = T>(
  store: Store<T>,
  selector: (state: T) => S = identity as unknown as (state: T) => S,
  equal: (previous: S, next: S) => boolean = Object.is,
): S {
  const [selected, setSelected] = useState<S>(() => selector(store.get()));
  useEffect(() => {
    let active = true;
    const sync = () => {
      if (!active) return;
      const next = selector(store.get());
      setSelected((previous) => (equal(previous, next) ? previous : next));
    };
    const unsubscribe = store.subscribe(sync);
    sync();
    return () => {
      active = false;
      unsubscribe();
    };
  }, [store, selector, equal]);
  return selected;
}
