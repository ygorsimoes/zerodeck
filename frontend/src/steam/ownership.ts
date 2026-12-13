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
  if (hasForeignLoader(target)) return 'foreign';
  const existing = target[OWNER_KEY];
  if (existing === undefined) {
    target[OWNER_KEY] = mark;
    return 'owned';
  }
  if (isOwnerMark(existing)) {
    return sameMark(existing, mark) ? 'owned' : 'stale';
  }
  return 'foreign';
}

/** Removes the marker only when it still belongs to the ending instance. */
export function releaseOwner(scope: object, mark: OwnerMark): void {
  const target = scope as Record<string, unknown>;
  if (isOwnerMark(target[OWNER_KEY]) && sameMark(target[OWNER_KEY], mark)) {
    delete target[OWNER_KEY];
  }
}
