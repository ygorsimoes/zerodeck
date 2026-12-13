/**
 * Ordered, idempotent cleanup registry for one ZeroDeck instance.
 *
 * A failed cleanup never prevents the remaining resources from being released. The registry is
 * emptied before running so a cleanup callback cannot re-register itself into the same pass.
 */

type Cleanup = () => void;

const cleanups: Cleanup[] = [];

/** Registers a cleanup. Returns a disposer that removes it if it has not run yet. */
export function registerCleanup(cleanup: Cleanup): () => void {
  cleanups.push(cleanup);
  return () => {
    const index = cleanups.indexOf(cleanup);
    if (index >= 0) cleanups.splice(index, 1);
  };
}

/** Runs every registered cleanup once, in reverse registration order. */
export function runCleanup(): void {
  const pending = cleanups.splice(0);
  for (const cleanup of pending.reverse()) {
    try {
      cleanup();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] cleanup failed', err);
    }
  }
}

/** Releases local ZeroDeck state before the daemon/unit is removed. It never touches Decky globals. */
export function teardownForUninstall(scope: object = globalThis): void {
  runCleanup();
  const target = scope as Record<string, unknown>;
  delete target.__zerodeckOwner;
  delete target.__zerodeckQamTab;
  delete target.__zerodeckQamContainer;
}
