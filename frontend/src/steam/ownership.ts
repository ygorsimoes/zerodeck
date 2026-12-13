/**
 * Ownership marker for the ZeroDeck integration.
 *
 * A stale ZeroDeck instance is safe to replace. A foreign loader is never overwritten.
 */

export interface OwnerMark {
  instance: string;
  context: string;
  attempt: string;
}

export type OwnerClaim = 'owned' | 'stale' | 'foreign';

const OWNER_KEY = '__zerodeckOwner';

function isOwnerMark(value: unknown): value is OwnerMark {
  if (value === null || typeof value !== 'object') return false;
  const mark = value as Record<string, unknown>;
  return (
    typeof mark.instance === 'string' &&
    typeof mark.context === 'string' &&
    typeof mark.attempt === 'string'
  );
}

function sameMark(left: OwnerMark, right: OwnerMark): boolean {
  return (
    left.instance === right.instance &&
    left.context === right.context &&
    left.attempt === right.attempt
  );
}

function hasForeignLoader(scope: Record<string, unknown>): boolean {
  return (
    scope.DeckyPluginLoader !== undefined ||
    scope.DeckyBackend !== undefined ||
    scope.deckyAuthToken !== undefined
  );
}

/** Claims the marker, reporting whether it was free, owned by an older instance or foreign. */
export function claimOwner(scope: object, mark: OwnerMark): OwnerClaim {
  const target = scope as Record<string, unknown>;
  // Check our marker before the globals: a previous ZeroDeck instance also published
  // `DeckyBackend`, `DFL` and `deckyAuthToken`, and those must not be mistaken for a foreign loader.
  const existing = target[OWNER_KEY];
  if (existing !== undefined) {
    if (!isOwnerMark(existing)) return 'foreign';
    if (sameMark(existing, mark)) return 'owned';
    // A newer attempt safely replaces an older ZeroDeck instance. Take the marker so the old
    // instance's teardown cannot remove it.
    target[OWNER_KEY] = mark;
    return 'stale';
  }
  if (hasForeignLoader(target)) return 'foreign';
  target[OWNER_KEY] = mark;
  return 'owned';
}

/** Removes the marker only when it still belongs to the ending instance. */
export function releaseOwner(scope: object, mark: OwnerMark): void {
  const target = scope as Record<string, unknown>;
  if (isOwnerMark(target[OWNER_KEY]) && sameMark(target[OWNER_KEY], mark)) {
    delete target[OWNER_KEY];
  }
}
