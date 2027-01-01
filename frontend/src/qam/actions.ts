/**
 * Per-request tracker for QAM plugin mutations.
 *
 * Requests are keyed so a duplicate action returns the in-flight promise instead of sending a
 * second RPC. Busy and error state are per plugin, a token/epoch guard drops late completions,
 * and sent tasks are never cancelled.
 */

import { createStore, type Store } from '../state/store.ts';

/** Plugin action kinds tracked by the QAM shell. */
type ActionKind = 'toggle' | 'reload' | 'move' | 'install' | 'uninstall';

/** One tracked request in the public state snapshot. */
export interface ActionRequestInfo {
  key: string;
  pluginName: string;
  kind: ActionKind;
  token: number;
}

/** Observable request map plus the last error message per plugin name. */
export interface ActionTrackerState {
  requests: Readonly<Record<string, ActionRequestInfo>>;
  errors: Readonly<Record<string, string>>;
}

/** Input for `ActionTracker.run`; `key` identifies one single-flight operation. */
export interface ActionRunRequest {
  key: string;
  pluginName: string;
  kind: ActionKind;
  task: () => unknown;
}

/** Options for one tracker; `isMounted` returning false makes late completions inert. */
export interface ActionTrackerOptions {
  isMounted?: () => boolean;
}

/** Whether any tracked request is still running for `pluginName`. */
export function selectPluginBusy(state: ActionTrackerState, pluginName: string): boolean {
  return Object.values(state.requests).some((request) => request.pluginName === pluginName);
}

/** Last action error message for `pluginName`, or `null` while it is healthy. */
export function selectPluginError(state: ActionTrackerState, pluginName: string): string | null {
  return state.errors[pluginName] ?? null;
}

function describeActionError(err: unknown): string {
  return err instanceof Error ? `${err.name}: ${err.message}` : String(err);
}

/** Tracks plugin action promises, per-plugin busy/error state and stale completions. */
export class ActionTracker {
  readonly store: Store<ActionTrackerState>;
  private readonly isMounted?: () => boolean;
  private readonly inflight = new Map<string, Promise<void>>();
  private sequence = 0;
  private epoch = 0;

  constructor(options: ActionTrackerOptions = {}) {
    this.isMounted = options.isMounted;
    this.store = createStore<ActionTrackerState>({ requests: {}, errors: {} });
  }

  /** Runs `task` once per key; a duplicate key returns the existing promise. */
  run(request: ActionRunRequest): Promise<void> {
    const existing = this.inflight.get(request.key);
    if (existing) return existing;
    const token = ++this.sequence;
    const epoch = this.epoch;
    const entry: ActionRequestInfo = {
      key: request.key,
      pluginName: request.pluginName,
      kind: request.kind,
      token,
    };
    this.store.set((previous) => {
      const errors = { ...previous.errors };
      delete errors[request.pluginName];
      return { requests: { ...previous.requests, [request.key]: entry }, errors };
    });
    const promise = this.execute(request, entry, epoch).finally(() => {
      if (this.inflight.get(request.key) === promise) this.inflight.delete(request.key);
    });
    this.inflight.set(request.key, promise);
    return promise;
  }

  /** Invalidates pending completions and clears requests and errors. */
  reset(): void {
    this.epoch += 1;
    this.inflight.clear();
    this.store.set({ requests: {}, errors: {} });
  }

  /** Clears one plugin's error, or every error when no name is given. */
  clearError(pluginName?: string): void {
    const current = this.store.get().errors;
    if (pluginName === undefined) {
      if (Object.keys(current).length === 0) return;
      this.store.set((previous) => ({ ...previous, errors: {} }));
      return;
    }
    if (!(pluginName in current)) return;
    this.store.set((previous) => {
      const errors = { ...previous.errors };
      delete errors[pluginName];
      return { ...previous, errors };
    });
  }

  /** Convenience read of the busy selector. */
  isBusy(pluginName: string): boolean {
    return selectPluginBusy(this.store.get(), pluginName);
  }

  /** Convenience read of the error selector. */
  errorFor(pluginName: string): string | null {
    return selectPluginError(this.store.get(), pluginName);
  }

  private canCommit(request: ActionRunRequest, token: number, epoch: number): boolean {
    if (epoch !== this.epoch) return false;
    if (this.store.get().requests[request.key]?.token !== token) return false;
    return this.isMounted?.() ?? true;
  }

  private async execute(
    request: ActionRunRequest,
    entry: ActionRequestInfo,
    epoch: number,
  ): Promise<void> {
    let error: string | null = null;
    try {
      await request.task();
    } catch (err: unknown) {
      error = describeActionError(err);
    }
    if (!this.canCommit(request, entry.token, epoch)) return;
    this.store.set((previous) => {
      const requests = { ...previous.requests };
      delete requests[request.key];
      const errors = { ...previous.errors };
      if (error !== null) errors[request.pluginName] = error;
      return { requests, errors };
    });
  }
}
