/**
 * Ownership marker and transactional property publications for the ZeroDeck integration.
 *
 * A stale ZeroDeck mount is safe to replace. A foreign loader is never overwritten. Steam's own
 * `SP_REACT`/`SP_REACTDOM`/`SP_JSX` runtime is borrowed, so its presence is never treated as a
 * foreign loader.
 */

/** Identity tuple proving which loader instance, context, attempt and mount owns the page. */
export interface OwnerMark {
  instance: string;
  context: string;
  attempt: string;
  /** Stable mount identity, separate from the mutable CEF attempt identity. */
  mount?: string;
}

/** Claim result: current owner, replaceable stale ZeroDeck mount, or foreign loader. */
export type OwnerClaim = 'owned' | 'stale' | 'foreign';

const OWNER_KEY = '__zerodeckOwner';

// Loader artifacts ZeroDeck itself publishes while mounted. Presence alone is ambiguous: the
// current descriptor/value must match a live publication identity to prove ZeroDeck ownership.
const LOADER_ARTIFACTS = [
  'DeckyPluginLoader',
  'DeckyBackend',
  'deckyAuthToken',
  '__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit',
] as const;

let mountSequence = 0;

/** Creates a fresh identity for one mounted loader instance. */
export function createMountId(): string {
  try {
    const uuid = globalThis.crypto?.randomUUID?.();
    if (uuid) return uuid;
  } catch {
    // Fall through to the monotonic local identity when crypto is unavailable.
  }
  mountSequence += 1;
  return `mount-${mountSequence}-${Date.now().toString(36)}`;
}

/** Reads a property descriptor without letting a throwing getter/proxy escape. */
export function snapshotPropertyDescriptor(
  scope: object,
  key: PropertyKey,
): PropertyDescriptor | undefined {
  try {
    return Object.getOwnPropertyDescriptor(scope, key);
  } catch {
    return undefined;
  }
}

function readPropertyValue(scope: object, key: PropertyKey): { present: boolean; value: unknown } {
  const descriptor = snapshotPropertyDescriptor(scope, key);
  if (!descriptor) return { present: false, value: undefined };
  if ('value' in descriptor) return { present: true, value: descriptor.value };
  if (typeof descriptor.get === 'function') {
    try {
      return { present: true, value: descriptor.get.call(scope) };
    } catch {
      return { present: true, value: undefined };
    }
  }
  return { present: true, value: undefined };
}

function isOwnerMark(value: unknown): value is OwnerMark {
  if (value === null || typeof value !== 'object') return false;
  const mark = value as Record<string, unknown>;
  return (
    typeof mark.instance === 'string' &&
    typeof mark.context === 'string' &&
    typeof mark.attempt === 'string' &&
    (mark.mount === undefined || typeof mark.mount === 'string')
  );
}

function sameMark(left: OwnerMark, right: OwnerMark): boolean {
  return (
    left.instance === right.instance &&
    left.context === right.context &&
    left.attempt === right.attempt &&
    left.mount === right.mount
  );
}

/**
 * Mount identity is independent from the CEF attempt. When both marks carry a mount id, the same
 * mount remains the same owner while its attempt is adopted. Legacy marks without a mount compare
 * every field.
 */
function sameOwnerIdentity(left: OwnerMark, right: OwnerMark): boolean {
  if (left.mount !== undefined || right.mount !== undefined) {
    return Boolean(
      left.mount &&
        right.mount &&
        left.mount === right.mount &&
        left.instance === right.instance &&
        left.context === right.context,
    );
  }
  return sameMark(left, right);
}

type LoaderArtifactState = 'absent' | 'owned' | 'external' | 'unknown';

/**
 * Classifies one loader artifact without invoking getters:
 * - `owned`: present with a matching PropertyTransaction publication identity (token plus current
 *   descriptor/value), so disciplined recovery by a newer ZeroDeck mount is allowed;
 * - `external`: present without a matching publication identity, so it is preserved and blocks;
 * - `unknown`: throwing getter/proxy/accessor, so it fails closed and blocks.
 */
function classifyLoaderArtifact(scope: object, key: string): LoaderArtifactState {
  let descriptor: PropertyDescriptor | undefined;
  try {
    descriptor = Object.getOwnPropertyDescriptor(scope, key);
  } catch {
    return 'unknown';
  }
  if (!descriptor) {
    let inherited = false;
    try {
      inherited = key in scope;
    } catch {
      return 'unknown';
    }
    if (!inherited) return 'absent';
    try {
      const value = (scope as Record<string, unknown>)[key];
      return value === undefined ? 'absent' : 'external';
    } catch {
      return 'unknown';
    }
  }
  if (!('value' in descriptor)) return 'unknown';
  if (descriptor.value === undefined) return 'absent';
  return PropertyTransaction.ownsCurrentPublication(scope, key) ? 'owned' : 'external';
}

function hasBlockingLoaderArtifact(scope: object): boolean {
  for (const key of LOADER_ARTIFACTS) {
    const state = classifyLoaderArtifact(scope, key);
    if (state === 'external' || state === 'unknown') return true;
  }
  return false;
}

type OwnerMarkerRead =
  { state: 'absent' } | { state: 'present'; value: unknown } | { state: 'unknown' };

function readOwnerMarker(scope: object, key: string): OwnerMarkerRead {
  let descriptor: PropertyDescriptor | undefined;
  try {
    descriptor = Object.getOwnPropertyDescriptor(scope, key);
  } catch {
    return { state: 'unknown' };
  }
  if (!descriptor) {
    let inherited = false;
    try {
      inherited = key in scope;
    } catch {
      return { state: 'unknown' };
    }
    if (!inherited) return { state: 'absent' };
    try {
      return { state: 'present', value: (scope as Record<string, unknown>)[key] };
    } catch {
      return { state: 'unknown' };
    }
  }
  if ('value' in descriptor) return { state: 'present', value: descriptor.value };
  // An accessor marker cannot prove a valid stale owner and must not be overwritten.
  return { state: 'unknown' };
}

function writeOwnerMark(scope: object, mark: OwnerMark): boolean {
  try {
    (scope as Record<string, unknown>)[OWNER_KEY] = mark;
    return true;
  } catch {
    return false;
  }
}

/** Claims the marker, reporting whether it was free, owned by an older instance or foreign. */
export function claimOwner(scope: object, mark: OwnerMark): OwnerClaim {
  const target = scope as Record<string, unknown>;
  // Explicit loader artifacts are classified before the marker. A stale ZeroDeck marker cannot
  // justify overwriting external or uninspectable artifacts, while artifacts whose current
  // descriptor/value still matches a ZeroDeck publication identity may be recovered.
  if (hasBlockingLoaderArtifact(target)) return 'foreign';
  const existing = readOwnerMarker(scope, OWNER_KEY);
  if (existing.state === 'unknown') return 'foreign';
  if (existing.state === 'present' && existing.value !== undefined) {
    if (!isOwnerMark(existing.value)) return 'foreign';
    if (sameMark(existing.value, mark)) return 'owned';
    if (sameOwnerIdentity(existing.value, mark)) {
      // Same mount, newer CEF attempt: update the attempt without tearing down the mount.
      return writeOwnerMark(scope, mark) ? 'owned' : 'foreign';
    }
    // A newer mount safely replaces an older ZeroDeck mount. Take the marker so the old instance's
    // teardown cannot remove the new marker.
    return writeOwnerMark(scope, mark) ? 'stale' : 'foreign';
  }
  return writeOwnerMark(scope, mark) ? 'owned' : 'foreign';
}

function ownerIsCurrent(scope: object, mark: OwnerMark): boolean {
  const existing = readPropertyValue(scope, OWNER_KEY);
  return existing.present && isOwnerMark(existing.value) && sameOwnerIdentity(existing.value, mark);
}

function ownerIsSuperseded(scope: object, mark: OwnerMark): boolean {
  const existing = readPropertyValue(scope, OWNER_KEY);
  return (
    existing.present &&
    existing.value !== undefined &&
    isOwnerMark(existing.value) &&
    !sameOwnerIdentity(existing.value, mark)
  );
}

/** Updates the stored CEF attempt for the same mount without replacing its mount identity. */
export function updateOwnerAttempt(
  scope: object,
  mark: OwnerMark,
  attempt: string,
): OwnerMark | undefined {
  const trimmed = attempt.trim();
  if (!trimmed) return undefined;
  const existing = readPropertyValue(scope, OWNER_KEY);
  if (!existing.present || !isOwnerMark(existing.value)) return undefined;
  if (!sameOwnerIdentity(existing.value, mark)) return undefined;
  const updated: OwnerMark = {
    instance: existing.value.instance,
    context: existing.value.context,
    attempt: trimmed,
    ...(existing.value.mount !== undefined ? { mount: existing.value.mount } : {}),
  };
  return writeOwnerMark(scope, updated) ? updated : undefined;
}

/** Removes the marker only when it still belongs to the ending mount. */
export function releaseOwner(scope: object, mark: OwnerMark): void {
  const existing = readPropertyValue(scope, OWNER_KEY);
  if (existing.present && isOwnerMark(existing.value) && sameOwnerIdentity(existing.value, mark)) {
    try {
      Reflect.deleteProperty(scope, OWNER_KEY);
    } catch {
      // A frozen/restricted global cannot be released; never throw from teardown.
    }
  }
}

interface PublicationEntry {
  key: string;
  original: PropertyDescriptor | undefined;
  originalValue: unknown;
  value: unknown;
  mode: 'data' | 'accessor';
  publishedDescriptor: PropertyDescriptor | undefined;
  token: symbol;
  active: boolean;
}

interface PublicationIdentity {
  token: symbol;
  mode: 'data' | 'accessor';
  value: unknown;
  descriptor: PropertyDescriptor | undefined;
}

// Public identities let two mounts publish the same singleton value (for example a shared module
// export) without an older teardown believing it still owns the newer mount's publication. This is
// the single registry queried by PropertyTransaction for both restore and ownership classification.
const publicationIdentities = new WeakMap<object, Map<string, PublicationIdentity>>();

function setPublicationIdentity(scope: object, key: string, identity: PublicationIdentity): void {
  let identities = publicationIdentities.get(scope);
  if (!identities) {
    identities = new Map<string, PublicationIdentity>();
    publicationIdentities.set(scope, identities);
  }
  identities.set(key, identity);
}

function publicationIdentity(scope: object, key: string): PublicationIdentity | undefined {
  return publicationIdentities.get(scope)?.get(key);
}

function clearPublicationIdentity(scope: object, key: string, token: symbol): void {
  const identities = publicationIdentities.get(scope);
  if (identities?.get(key)?.token === token) identities.delete(key);
}

function sameAccessorDescriptor(
  left: PropertyDescriptor | undefined,
  right: PropertyDescriptor | undefined,
): boolean {
  if (!left || !right) return false;
  return left.get === right.get && left.set === right.set;
}

function matchesPublication(
  identity: PublicationIdentity,
  current: PropertyDescriptor | undefined,
): boolean {
  if (!current) return false;
  if (identity.mode === 'accessor') {
    return sameAccessorDescriptor(current, identity.descriptor);
  }
  const published = identity.descriptor;
  return Boolean(
    published &&
      'value' in published &&
      'value' in current &&
      current.value === identity.value &&
      current.writable === published.writable &&
      current.enumerable === published.enumerable &&
      current.configurable === published.configurable,
  );
}

function readOriginalValue(scope: object, descriptor: PropertyDescriptor | undefined): unknown {
  if (!descriptor) return undefined;
  if ('value' in descriptor) return descriptor.value;
  if (typeof descriptor.get === 'function') {
    try {
      return descriptor.get.call(scope);
    } catch {
      return undefined;
    }
  }
  return undefined;
}

/**
 * Tracks property publications with their original descriptor/value and restores them in reverse
 * order. A property is restored or removed only while its current value still matches the latest
 * publication from this transaction (or, for accessor properties, its descriptor identity).
 */
export class PropertyTransaction {
  private readonly scope: object;
  private readonly canWrite: (() => boolean) | undefined;
  private readonly canRestore: (() => boolean) | undefined;
  private readonly entries: PublicationEntry[] = [];
  private readonly byKey = new Map<string, PublicationEntry>();
  private restored = false;

  constructor(
    scope: object,
    options: { canWrite?: () => boolean; canRestore?: () => boolean } = {},
  ) {
    this.scope = scope;
    this.canWrite = options.canWrite;
    this.canRestore = options.canRestore;
  }

  private currentDescriptor(key: string): PropertyDescriptor | undefined {
    return snapshotPropertyDescriptor(this.scope, key);
  }

  /**
   * Small read-only ownership query: whether `key` currently holds an active publication from a
   * PropertyTransaction on `scope`, proven by the publication token and the current
   * descriptor/value matching the recorded publication. Never throws.
   */
  static ownsCurrentPublication(scope: object, key: string): boolean {
    const identity = publicationIdentity(scope, key);
    if (!identity) return false;
    try {
      return matchesPublication(identity, Object.getOwnPropertyDescriptor(scope, key));
    } catch {
      return false;
    }
  }

  private matchesCurrent(entry: PublicationEntry): boolean {
    const identity = publicationIdentity(this.scope, entry.key);
    if (!identity || identity.token !== entry.token) return false;
    const current = this.currentDescriptor(entry.key);
    return matchesPublication(identity, current);
  }

  private writeValue(
    key: string,
    value: unknown,
    original: PropertyDescriptor | undefined,
  ): {
    ok: boolean;
    mode: 'data' | 'accessor';
  } {
    if (!original) {
      try {
        Object.defineProperty(this.scope, key, {
          value,
          writable: true,
          enumerable: true,
          configurable: true,
        });
        return { ok: true, mode: 'data' };
      } catch {
        return { ok: false, mode: 'data' };
      }
    }
    if ('value' in original) {
      if (original.writable) {
        try {
          Object.defineProperty(this.scope, key, {
            value,
            writable: original.writable,
            enumerable: original.enumerable,
            configurable: original.configurable,
          });
          return { ok: true, mode: 'data' };
        } catch {
          return { ok: false, mode: 'data' };
        }
      }
      if (!original.configurable) return { ok: false, mode: 'data' };
      try {
        Object.defineProperty(this.scope, key, {
          value,
          writable: true,
          enumerable: original.enumerable,
          configurable: true,
        });
        return { ok: true, mode: 'data' };
      } catch {
        return { ok: false, mode: 'data' };
      }
    }
    if (original.configurable) {
      try {
        Object.defineProperty(this.scope, key, {
          value,
          writable: true,
          enumerable: original.enumerable,
          configurable: true,
        });
        return { ok: true, mode: 'data' };
      } catch {
        return { ok: false, mode: 'data' };
      }
    }
    if (typeof original.set === 'function') {
      try {
        original.set.call(this.scope, value);
        return { ok: true, mode: 'accessor' };
      } catch {
        return { ok: false, mode: 'accessor' };
      }
    }
    return { ok: false, mode: 'data' };
  }

  /** Publishes a value, preserving the original descriptor for a later conditional restore. */
  publish(key: string, value: unknown): boolean {
    if (this.restored) return false;
    if (this.canWrite && !this.canWrite()) return false;
    const existing = this.byKey.get(key);
    if (existing) {
      if (!existing.active || !this.matchesCurrent(existing)) return false;
      const written = this.writeValue(key, value, existing.original);
      if (!written.ok) return false;
      existing.value = value;
      existing.mode = written.mode;
      existing.token = Symbol(key);
      existing.publishedDescriptor = this.currentDescriptor(key);
      setPublicationIdentity(this.scope, key, {
        token: existing.token,
        mode: existing.mode,
        value: existing.value,
        descriptor: existing.publishedDescriptor,
      });
      return true;
    }

    const original = this.currentDescriptor(key);
    const originalValue = readOriginalValue(this.scope, original);
    const written = this.writeValue(key, value, original);
    if (!written.ok) return false;
    const entry: PublicationEntry = {
      key,
      original,
      originalValue,
      value,
      mode: written.mode,
      publishedDescriptor: this.currentDescriptor(key),
      token: Symbol(key),
      active: true,
    };
    this.entries.push(entry);
    this.byKey.set(key, entry);
    setPublicationIdentity(this.scope, key, {
      token: entry.token,
      mode: entry.mode,
      value: entry.value,
      descriptor: entry.publishedDescriptor,
    });
    return true;
  }

  /**
   * Records a value written outside this transaction (for example by a helper that owns its own
   * assignment). `original` must have been captured before the external write.
   */
  adopt(key: string, value: unknown, original: PropertyDescriptor | undefined): boolean {
    if (this.restored) return false;
    if (this.canWrite && !this.canWrite()) return false;
    const existing = this.byKey.get(key);
    if (existing) {
      existing.value = value;
      existing.token = Symbol(key);
      existing.mode = existing.original && !('value' in existing.original) ? 'accessor' : 'data';
      existing.publishedDescriptor = this.currentDescriptor(key);
      setPublicationIdentity(this.scope, key, {
        token: existing.token,
        mode: existing.mode,
        value: existing.value,
        descriptor: existing.publishedDescriptor,
      });
      return true;
    }
    const current = this.currentDescriptor(key);
    if (!current) return false;
    const entry: PublicationEntry = {
      key,
      original,
      originalValue: readOriginalValue(this.scope, original),
      value,
      mode: 'value' in current ? 'data' : 'accessor',
      publishedDescriptor: current,
      token: Symbol(key),
      active: true,
    };
    this.entries.push(entry);
    this.byKey.set(key, entry);
    setPublicationIdentity(this.scope, key, {
      token: entry.token,
      mode: entry.mode,
      value: entry.value,
      descriptor: entry.publishedDescriptor,
    });
    return true;
  }

  /** Whether the property currently still holds this transaction's latest publication. */
  owns(key: string): boolean {
    const entry = this.byKey.get(key);
    return Boolean(entry?.active && this.matchesCurrent(entry));
  }

  private restoreEntry(entry: PublicationEntry): void {
    if (!entry.active) return;
    if (!this.matchesCurrent(entry)) {
      // The property was replaced or mutated outside this transaction. Drop only this publication's
      // identity, never a newer publication's token.
      clearPublicationIdentity(this.scope, entry.key, entry.token);
      entry.active = false;
      return;
    }
    try {
      if (!entry.original) {
        Reflect.deleteProperty(this.scope, entry.key);
      } else if (entry.mode === 'accessor' && typeof entry.original.set === 'function') {
        entry.original.set.call(this.scope, entry.originalValue);
      } else {
        Object.defineProperty(this.scope, entry.key, entry.original);
      }
      clearPublicationIdentity(this.scope, entry.key, entry.token);
    } catch (err: unknown) {
      console.warn(`[ZeroDeck] failed to restore owned property ${entry.key}`, err);
    } finally {
      entry.active = false;
    }
  }

  /** Restores tracked properties in reverse publication order, isolating every step. */
  restore(): void {
    if (this.restored) return;
    this.restored = true;
    const entries = this.entries.splice(0).reverse();
    this.byKey.clear();
    if (this.canRestore && !this.canRestore()) return;
    for (const entry of entries) {
      try {
        this.restoreEntry(entry);
      } catch (err: unknown) {
        console.warn(`[ZeroDeck] failed to restore owned property ${entry.key}`, err);
      }
    }
  }

  /** Restores one owned property early; used for explicit per-resource cleanup. */
  restoreKey(key: string): boolean {
    const entry = this.byKey.get(key);
    if (!entry?.active) return false;
    if (this.canRestore && !this.canRestore()) return false;
    this.restoreEntry(entry);
    this.byKey.delete(key);
    const index = this.entries.indexOf(entry);
    if (index >= 0) this.entries.splice(index, 1);
    return true;
  }
}

/** Transactional global-property publication scope bound to one claimed mount. */
export interface Ownership {
  readonly mark: OwnerMark;
  readonly mount: string;
  readonly active: boolean;
  publish(key: string, value: unknown): boolean;
  adopt(key: string, value: unknown, original: PropertyDescriptor | undefined): boolean;
  restore(): void;
  restoreKey(key: string): boolean;
  owns(key: string): boolean;
}

/** Creates a transactional publication scope bound to one claimed mount. */
export function createOwnership(scope: object, mark: OwnerMark): Ownership {
  const transaction = new PropertyTransaction(scope, {
    canWrite: () => ownerIsCurrent(scope, mark),
    canRestore: () => !ownerIsSuperseded(scope, mark),
  });
  const mount = mark.mount ?? `${mark.instance}:${mark.context}:${mark.attempt}`;
  return {
    mark,
    mount,
    get active() {
      return ownerIsCurrent(scope, mark) && !ownerIsSuperseded(scope, mark);
    },
    publish(key, value) {
      return transaction.publish(key, value);
    },
    adopt(key, value, original) {
      return transaction.adopt(key, value, original);
    },
    restore() {
      transaction.restore();
    },
    restoreKey(key) {
      return transaction.restoreKey(key);
    },
    owns(key) {
      return transaction.owns(key);
    },
  };
}

const HANDOFF_KEY = '__zerodeckBootstrapHandoff';

interface OwnershipHandoffRecord {
  mark: OwnerMark;
  ownership: Ownership;
}

function readHandoff(scope: object): OwnershipHandoffRecord | undefined {
  const value = readPropertyValue(scope, HANDOFF_KEY);
  if (!value.present || value.value === null || typeof value.value !== 'object') return undefined;
  const record = value.value as { mark?: unknown; ownership?: unknown };
  if (!isOwnerMark(record.mark)) return undefined;
  const ownership = record.ownership as Partial<Ownership> | null | undefined;
  if (
    !ownership ||
    typeof ownership !== 'object' ||
    typeof ownership.publish !== 'function' ||
    typeof ownership.restore !== 'function' ||
    typeof ownership.restoreKey !== 'function'
  ) {
    return undefined;
  }
  return { mark: record.mark, ownership: ownership as Ownership };
}

function deleteHandoff(scope: object): void {
  try {
    Reflect.deleteProperty(scope, HANDOFF_KEY);
  } catch {
    // A restricted global cannot clear the handoff; teardown must still not throw.
  }
}

/**
 * Publishes the bootstrap's ownership transaction so `index.js` can adopt the exact same authority
 * instead of creating a second, independent transaction for the synthesized globals and strategy.
 */
export function offerOwnershipHandoff(scope: object, ownership: Ownership): boolean {
  try {
    Object.defineProperty(scope, HANDOFF_KEY, {
      value: { mark: ownership.mark, ownership } satisfies OwnershipHandoffRecord,
      writable: true,
      enumerable: false,
      configurable: true,
    });
    return true;
  } catch {
    return false;
  }
}

/** Takes the offered ownership when it belongs to `mark`, removing the handoff slot. */
export function takeOwnershipHandoff(scope: object, mark: OwnerMark): Ownership | undefined {
  const record = readHandoff(scope);
  if (!record || !sameMark(record.mark, mark)) return undefined;
  deleteHandoff(scope);
  return record.ownership;
}

/** Removes a handoff left by this exact mount without disturbing another attempt's handoff. */
export function clearOwnershipHandoff(scope: object, mark: OwnerMark): void {
  const record = readHandoff(scope);
  if (record && sameMark(record.mark, mark)) deleteHandoff(scope);
}

/**
 * Rolls back a bootstrap published by an earlier attempt that never handed authority to `index.js`.
 * Called before claiming a new mount so stale synthesized globals are not mistaken for borrowed ones.
 */
export function rollbackPendingOwnershipHandoff(scope: object): void {
  const existing = readPropertyValue(scope, HANDOFF_KEY);
  if (!existing.present || existing.value === undefined) return;
  const record = readHandoff(scope);
  if (record) {
    try {
      record.ownership.restore();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to roll back an earlier bootstrap handoff', err);
    }
  }
  deleteHandoff(scope);
}
