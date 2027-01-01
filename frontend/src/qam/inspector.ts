/**
 * Polling store for the QAM system-tab diagnostics: CEF status, health, update and installed info.
 *
 * Polls only between `start()` and `stop()` (the caller passes `open && tab === 'system'`), never
 * stacks overlapping polls, and drops late replies by generation and abort signal. `stop()` aborts
 * the CEF fetch immediately, while an already-started health/update RPC is allowed to settle before
 * the next generation issues its own RPCs so the router never sees two polls overlap.
 */

import { parsePluginHealthEntries, parseUpdateStatusReply } from '../protocol/validation.ts';
import { createStore, type Store } from '../state/store.ts';
import type { WSRouter } from '../wsrouter.ts';
import type {
  QamHealthEntry,
  QamInstalledInfo,
  QamSteamEnvironment,
  QamUpdateStatus,
} from './view.ts';

/** CEF status snapshot returned by the injected `fetchCefState` helper. */
export interface CefSnapshot {
  ok: boolean;
  state: string;
  environment: QamSteamEnvironment | null;
}

/** Abortable CEF status fetch; `app.ts` owns the current implementation. */
export type CefStateFetcher = (
  origin: string,
  token: string | undefined,
  signal?: AbortSignal,
) => Promise<CefSnapshot>;

/** Diagnostics state owned by the inspector. */
export interface InspectorState {
  cefState: string;
  environment: QamSteamEnvironment | null;
  health: Record<string, QamHealthEntry>;
  update: QamUpdateStatus | null;
  installed: QamInstalledInfo | null;
}

/** Dependencies for one inspector; `fetchCefState` is injected to avoid a QAM app cycle. */
export interface InspectorOptions {
  origin: string;
  getToken: () => string | undefined;
  router: Pick<WSRouter, 'call'>;
  fetchCefState: CefStateFetcher;
  /** Refreshes the system controller snapshot during each poll when supplied. */
  refreshSystem?: () => Promise<unknown>;
  /** Skips polls while false (for example while the daemon is disconnected); defaults true. */
  canPoll?: () => boolean;
  /** Poll cadence while started; defaults to five seconds. */
  pollIntervalMs?: number;
}

const INITIAL_STATE: InspectorState = {
  cefState: 'unknown',
  environment: null,
  health: {},
  update: null,
  installed: null,
};

/** Owns the system-tab diagnostics state and its polling lifecycle. */
export class Inspector {
  readonly store: Store<InspectorState>;
  private readonly origin: string;
  private readonly getToken: () => string | undefined;
  private readonly router: Pick<WSRouter, 'call'>;
  private readonly fetchCefState: CefStateFetcher;
  private readonly refreshSystem?: () => Promise<unknown>;
  private readonly canPoll: () => boolean;
  private readonly pollIntervalMs: number;
  private timer: ReturnType<typeof setInterval> | null = null;
  private running = false;
  private generation = 0;
  private inFlight: Promise<void> | null = null;
  private inFlightGeneration = -1;
  private waiting: { generation: number; promise: Promise<void> } | null = null;
  private activeAbort: AbortController | null = null;

  constructor(options: InspectorOptions) {
    this.origin = options.origin;
    this.getToken = options.getToken;
    this.router = options.router;
    this.fetchCefState = options.fetchCefState;
    this.refreshSystem = options.refreshSystem;
    this.canPoll = options.canPoll ?? (() => true);
    this.pollIntervalMs = options.pollIntervalMs ?? 5000;
    this.store = createStore<InspectorState>({ ...INITIAL_STATE });
  }

  /** Starts polling immediately and every interval until `stop()`; repeated calls are no-ops. */
  start(): void {
    if (this.running) return;
    this.running = true;
    void this.refresh();
    this.timer = setInterval(() => {
      void this.refresh();
    }, this.pollIntervalMs);
    (this.timer as unknown as { unref?: () => void }).unref?.();
  }

  /**
   * Stops polling, aborts the active CEF fetch and invalidates the poll's reply; idempotent. The
   * in-flight promise is retained until its RPCs settle so a quick restart cannot overlap them.
   */
  stop(): void {
    this.running = false;
    if (this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
    this.generation += 1;
    this.activeAbort?.abort();
    this.activeAbort = null;
  }

  /**
   * Runs one poll, sharing the active promise for the current generation. A poll invalidated by
   * `stop()` is awaited until it settles before the next generation starts its own RPCs.
   */
  refresh(): Promise<void> {
    if (!this.canPoll()) return Promise.resolve();
    const generation = this.generation;
    if (this.inFlight) {
      if (this.inFlightGeneration === generation) return this.inFlight;
      if (this.waiting?.generation === generation) return this.waiting.promise;
      const previous = this.inFlight;
      const promise = previous
        .catch(() => undefined)
        .then(() => {
          if (this.waiting?.promise === promise) this.waiting = null;
          if (this.generation !== generation || !this.canPoll()) return;
          return this.refresh();
        });
      this.waiting = { generation, promise };
      return promise;
    }
    return this.startPoll(generation);
  }

  private startPoll(generation: number): Promise<void> {
    if (generation !== this.generation || !this.canPoll()) return Promise.resolve();
    const abort = new AbortController();
    this.activeAbort = abort;
    let run: Promise<void>;
    run = this.poll(generation, abort).finally(() => {
      if (this.activeAbort === abort) this.activeAbort = null;
      if (this.inFlight === run) {
        this.inFlight = null;
        this.inFlightGeneration = -1;
      }
    });
    this.inFlight = run;
    this.inFlightGeneration = generation;
    return run;
  }

  private async poll(generation: number, abort: AbortController): Promise<void> {
    const cefPromise = Promise.resolve()
      .then(() => this.fetchCefState(this.origin, this.getToken(), abort.signal))
      .catch((): CefSnapshot => ({
        ok: false,
        state: 'unavailable (fetch failed)',
        environment: null,
      }));
    const healthPromise = this.router
      .call<[], unknown>('zerodeck/health')
      .then(parsePluginHealthEntries)
      .then(
        (value) => ({ ok: true as const, value }),
        () => ({ ok: false as const }),
      );
    const updatePromise = this.router
      .call<[], unknown>('zerodeck/update_status')
      .then(parseUpdateStatusReply)
      .then(
        (value) => ({ ok: true as const, value }),
        () => ({ ok: false as const }),
      );
    const refreshSystem = this.refreshSystem;
    const systemPromise = refreshSystem
      ? Promise.resolve()
          .then(() => refreshSystem())
          .catch(() => undefined)
      : Promise.resolve();
    const [cef, healthResult, updateResult] = await Promise.all([
      cefPromise,
      healthPromise,
      updatePromise,
      systemPromise,
    ]);
    if (generation !== this.generation) return;
    this.store.set((previous) => ({
      cefState: cef.state,
      environment: cef.ok && cef.environment ? cef.environment : previous.environment,
      health: healthResult.ok
        ? Object.fromEntries(healthResult.value.map((entry) => [entry.name, entry]))
        : previous.health,
      update: updateResult.ok ? (updateResult.value.update ?? null) : previous.update,
      installed: updateResult.ok ? (updateResult.value.installed ?? null) : previous.installed,
    }));
  }
}
