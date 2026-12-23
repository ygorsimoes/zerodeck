import type { PluginSummary } from './decky/plugin-loader.ts';
import { parsePluginSummaries } from './protocol/validation.ts';

/** Parsed inventory snapshot, optionally carrying the daemon's monotonic snapshot revision. */
export interface InventorySnapshot {
  plugins: PluginSummary[];
  revision?: number;
}

export interface InventoryApplyOptions {
  revision?: number;
  /** Accept the same revision as the last applied one (explicit resync reconciliation). */
  force?: boolean;
}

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

/**
 * Serialises inventory reads and applies them only when they belong to the current connection
 * epoch and are not older than the last applied revision.
 */
export class InventorySync {
  private chain: Promise<void> = Promise.resolve();
  private readonly gate = new InventoryRevisionGate();
  private readonly hooks: InventorySyncHooks;
  private epoch = 0;
  private stopped = false;

  constructor(hooks: InventorySyncHooks) {
    this.hooks = hooks;
  }

  /**
   * Resets the revision gate for a new WebSocket connection and invalidates snapshots queued by
   * the previous connection, including reads that were still in flight during reconnect.
   */
  reset(): void {
    this.gate.reset();
    this.epoch += 1;
  }

  stop(): void {
    this.stopped = true;
    this.epoch += 1;
  }

  apply(
    read: () => Promise<unknown> | unknown,
    options: InventoryApplyOptions = {},
  ): Promise<void> {
    const epoch = this.epoch;
    const explicitRevision = options.revision;
    const force = options.force ?? false;
    this.chain = this.chain
      .then(async () => {
        if (this.stopped || epoch !== this.epoch) return;
        if (!this.gate.accepts(explicitRevision, force)) return;
        const snapshot = parseInventoryValue(await read());
        if (this.stopped || epoch !== this.epoch) return;
        const revision = explicitRevision ?? snapshot.revision;
        if (!this.gate.accepts(revision, force)) return;
        this.gate.record(revision);
        this.hooks.apply(snapshot.plugins);
      })
      .catch((error: unknown) => {
        this.hooks.onError?.(error);
      });
    return this.chain;
  }
}
