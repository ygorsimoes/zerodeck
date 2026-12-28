/**
 * Serialized plugin inventory synchronization across WebSocket epochs.
 *
 * Reads `loader/get_plugins` through the revision gate so stale replies from a dropped connection
 * can never overwrite newer state, and an unresolved read cannot block the next epoch.
 */

import type { PluginSummary } from './decky/plugin-loader.ts';
import { parsePluginSummaries } from './protocol/validation.ts';

/** Parsed inventory snapshot, optionally carrying the daemon's monotonic snapshot revision. */
export interface InventorySnapshot {
  plugins: PluginSummary[];
  revision?: number;
}

/** Optional revision override and explicit-resync permission for one inventory apply. */
export interface InventoryApplyOptions {
  revision?: number;
  /** Accept the same revision as the last applied one (explicit resync reconciliation). */
  force?: boolean;
}

/** Consumers of the serialized inventory: apply received plugins and report read errors. */
export interface InventorySyncHooks {
  apply(plugins: PluginSummary[]): void;
  onError?(error: unknown): void;
}

function revisionFromValue(value: unknown): number | undefined {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) return undefined;
  return value;
}

/** Extracts a valid non-negative safe-integer revision from an event metadata object. */
export function revisionFromMeta(meta: unknown): number | undefined {
  if (typeof meta !== 'object' || meta === null || Array.isArray(meta)) return undefined;
  return revisionFromValue((meta as { revision?: unknown }).revision);
}

/** Whether an event metadata object marks a lag-recovery resync snapshot. */
export function resyncFromMeta(meta: unknown): boolean {
  if (typeof meta !== 'object' || meta === null || Array.isArray(meta)) return false;
  return (meta as { resync?: unknown }).resync === true;
}

/**
 * Parses either the legacy `PluginSummary[]` reply or the revisioned
 * `{ revision, plugins }` reply from `loader/get_plugins`.
 */
export function parseInventoryValue(value: unknown): InventorySnapshot {
  if (Array.isArray(value)) {
    return { plugins: parsePluginSummaries(value) };
  }
  if (typeof value === 'object' && value !== null && 'plugins' in value) {
    const record = value as { plugins?: unknown; revision?: unknown };
    const revision = revisionFromValue(record.revision);
    if (revision === undefined) {
      throw new Error('inventory reply is missing a valid revision');
    }
    return { plugins: parsePluginSummaries(record.plugins), revision };
  }
  // Let the protocol parser report the standard validation error for malformed payloads.
  return { plugins: parsePluginSummaries(value) };
}

/**
 * Orders inventory snapshots by the daemon's monotonic revision.
 *
 * Revision 0 is the static/unversioned inventory (safe mode has no mutations), so repeated
 * revision-0 snapshots are accepted as long as no positive revision has been observed. Positive
 * revisions only move forward; an explicit resync may re-apply the revision it already has.
 */
export class InventoryRevisionGate {
  private last = -1;

  /** Forget the previous connection's revision sequence (daemon restart or reconnect). */
  reset(): void {
    this.last = -1;
  }

  accepts(revision: number | undefined, force = false): boolean {
    if (revision === undefined) return true;
    if (revision === 0) return this.last <= 0;
    if (revision > this.last) return true;
    return force && revision === this.last;
  }

  record(revision: number | undefined): void {
    if (revision === undefined) return;
    if (revision === 0) {
      if (this.last < 0) this.last = 0;
      return;
    }
    if (revision > this.last) this.last = revision;
  }

  get revision(): number {
    return this.last;
  }
}

const EPOCH_ABANDONED = Symbol('epoch-abandoned');

interface EpochChain {
  readonly epoch: number;
  chain: Promise<void>;
  readonly abandoned: Promise<void>;
  abandon: () => void;
}

function createEpochChain(epoch: number): EpochChain {
  let abandon: () => void = () => {};
  const abandoned = new Promise<void>((resolve) => {
    abandon = resolve;
  });
  return {
    epoch,
    chain: Promise.resolve(),
    abandoned,
    abandon,
  };
}

/**
 * Serialises inventory reads within a connection epoch and applies them only when they belong to
 * the current epoch and are not older than the last applied revision.
 *
 * Each `reset()` or `stop()` abandons the previous epoch's promise chain so an unresolved read
 * from a dropped connection cannot head-of-line block the next epoch, and swallows late rejections
 * from abandoned reads.
 */
export class InventorySync {
  private readonly gate = new InventoryRevisionGate();
  private readonly hooks: InventorySyncHooks;
  private epoch = 0;
  private currentEpoch: EpochChain = createEpochChain(0);
  private stopped = false;

  constructor(hooks: InventorySyncHooks) {
    this.hooks = hooks;
  }

  /**
   * Resets the revision gate for a new WebSocket connection and abandons the previous epoch's
   * chain, including reads that were still in flight during reconnect.
   */
  reset(): void {
    this.currentEpoch.abandon();
    this.gate.reset();
    this.epoch += 1;
    this.currentEpoch = createEpochChain(this.epoch);
  }

  stop(): void {
    this.stopped = true;
    this.epoch += 1;
    this.currentEpoch.abandon();
  }

  apply(
    read: () => Promise<unknown> | unknown,
    options: InventoryApplyOptions = {},
  ): Promise<void> {
    if (this.stopped) return Promise.resolve();
    const epochState = this.currentEpoch;
    const epoch = epochState.epoch;
    const explicitRevision = options.revision;
    const force = options.force ?? false;
    const next = epochState.chain
      .then(async () => {
        if (this.stopped || epoch !== this.epoch) return;
        if (!this.gate.accepts(explicitRevision, force)) return;
        const readPromise = new Promise<unknown>((resolve, reject) => {
          try {
            resolve(read());
          } catch (error: unknown) {
            reject(error);
          }
        });
        // Prevent unhandled rejections if the abandoned read fails after reset/stop.
        readPromise.catch(() => {});
        const raw = await Promise.race([
          readPromise,
          epochState.abandoned.then(() => EPOCH_ABANDONED),
        ]);
        if (raw === EPOCH_ABANDONED || this.stopped || epoch !== this.epoch) return;
        const snapshot = parseInventoryValue(raw);
        if (this.stopped || epoch !== this.epoch) return;
        const revision = explicitRevision ?? snapshot.revision;
        if (!this.gate.accepts(revision, force)) return;
        this.gate.record(revision);
        this.hooks.apply(snapshot.plugins);
      })
      .catch((error: unknown) => {
        if (this.stopped || epoch !== this.epoch) return;
        this.hooks.onError?.(error);
      });
    epochState.chain = next;
    return next;
  }
}
