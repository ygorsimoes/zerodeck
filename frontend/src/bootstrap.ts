/**
 * Bootstrap entry injected for one CEF attempt.
 *
 * Claims page ownership, resolves and publishes Steam's React globals, validates the required
 * contract, and hands the single ownership transaction to `index.js`. Any failure rolls back every
 * publication before reporting, so a foreign loader is never overwritten and stale globals never
 * leak into a newer attempt.
 */

import { readInjection } from './cef-attempt.ts';
import { reportBootstrap } from './cef-report.ts';
import { validateSteamGlobals } from './steam/contract.ts';
import {
  claimOwner,
  clearOwnershipHandoff,
  createMountId,
  createOwnership,
  type OwnerMark,
  offerOwnershipHandoff,
  releaseOwner,
  rollbackPendingOwnershipHandoff,
} from './steam/ownership.ts';
import { installSteamGlobalsWithEsm, type SteamGlobalsInstallResult } from './steam-globals.ts';

interface BootstrapState {
  status: 'pending' | 'loading' | 'failed' | 'active';
  attempt?: string;
  instance?: string;
  context?: string;
  mount?: string;
}

const scope = globalThis as {
  __zerodeckFrontendBase?: string;
  __zerodeckCef?: { instance?: string; context?: string; attempt?: string; mount?: string };
  __zerodeckBootstrap?: BootstrapState;
};

const base = scope.__zerodeckFrontendBase ?? '/frontend/';
const injected = readInjection(import.meta.url, scope.__zerodeckCef ?? {});
const attempt = injected.attempt;
const state = scope.__zerodeckBootstrap;

function currentAttemptMatches(): boolean {
  if (scope.__zerodeckBootstrap && scope.__zerodeckBootstrap !== state) return false;
  if (state && !scope.__zerodeckBootstrap) return false;
  const current = scope.__zerodeckCef;
  if (injected.attempt) {
    if (!current || current.attempt !== injected.attempt) return false;
    if (injected.instance && current.instance && current.instance !== injected.instance)
      return false;
    if (injected.context && current.context && current.context !== injected.context) return false;
  }
  return true;
}

/**
 * Loads a frontend module tagged with the CEF attempt this bootstrap was served for. The tag goes in
 * the URL so a late module can compare itself with the page's current attempt instead of adopting
 * newer globals.
 */
function loadModule(name: string, tag: string, mount?: string): HTMLScriptElement {
  const url = new URL(name, base);
  if (attempt) {
    url.searchParams.set('cef_attempt', attempt);
    url.searchParams.set('cef_instance', injected.instance ?? '');
    url.searchParams.set('cef_context', injected.context ?? '');
  }
  if (mount) url.searchParams.set('cef_mount', mount);
  const previous = document.querySelector(`script[data-zerodeck-module="${tag}"]`);
  previous?.remove();
  const script = document.createElement('script');
  script.type = 'module';
  script.dataset.zerodeckModule = tag;
  script.src = url.href;
  document.documentElement.appendChild(script);
  return script;
}

/** Updates only the bootstrap state this script owns; a retry may already have replaced it. */
function setStatus(status: BootstrapState['status']): void {
  if (scope.__zerodeckBootstrap && scope.__zerodeckBootstrap === state) {
    scope.__zerodeckBootstrap.status = status;
  }
}

/** Shows the dependency-free fallback banner and lets the page record the failure. */
function fail(reason: string, strategy: string, mount?: string): void {
  setStatus('failed');
  const message = `ZeroDeck could not start the plugin loader: ${reason}.`;
  console.error(`[ZeroDeck] ${message}`);
  if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
    window.dispatchEvent(
      new CustomEvent('zerodeck:bootstrap-error', {
        detail: { message, strategy },
      }),
    );
  }
  if (typeof document !== 'undefined') loadModule('fallback.js', 'fallback', mount);
}

// The injected page bootstrap reuses only an active mount, so this module runs once per attempt.
// A retry tears the previous loader down through `zerodeck:bootstrap-retry` before loading a fresh
// `index.js?cef_attempt=...`.
async function boot(): Promise<void> {
  if (!currentAttemptMatches()) return;
  const mark: OwnerMark = {
    instance: injected.instance ?? '',
    context: injected.context ?? '',
    attempt: injected.attempt ?? '',
    mount: createMountId(),
  };
  // An earlier bootstrap that never handed authority to index must not leak its synthesized
  // globals into this mount as if Steam had provided them.
  rollbackPendingOwnershipHandoff(scope);
  const claim = claimOwner(scope, mark);
  if (claim === 'foreign') {
    // No Steam or loader global is published before the ownership check succeeds.
    fail('another Decky loader is active on this page', 'foreign', mark.mount);
    return;
  }
  if (state && scope.__zerodeckBootstrap === state) state.mount = mark.mount;
  const ownership = createOwnership(scope, mark);

  let installed: SteamGlobalsInstallResult | undefined;
  const abandon = (): void => {
    try {
      clearOwnershipHandoff(scope, mark);
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to clear the bootstrap handoff', err);
    }
    try {
      installed?.rollback?.();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to roll back Steam globals', err);
    }
    try {
      ownership.restore();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to release bootstrap globals', err);
    }
    try {
      releaseOwner(scope, mark);
    } catch (err: unknown) {
      console.warn('[ZeroDeck] failed to release bootstrap ownership', err);
    }
  };

  const controller = new AbortController();
  const onRetry = (): void => controller.abort();
  const events = typeof window !== 'undefined' ? window : undefined;
  events?.addEventListener('zerodeck:bootstrap-retry', onRetry);

  try {
    installed = await installSteamGlobalsWithEsm(
      scope as Parameters<typeof installSteamGlobalsWithEsm>[0],
      {
        signal: controller.signal,
        isCurrent: currentAttemptMatches,
        publisher: ownership,
      },
    );
    if (!currentAttemptMatches()) {
      abandon();
      return;
    }

    const validation = installed.ok ? validateSteamGlobals(globalThis) : undefined;
    if (installed.ok && validation?.ok) {
      const strategy = installed.strategy;
      if (!ownership.publish('__zerodeckSteamStrategy', strategy)) {
        abandon();
        if (currentAttemptMatches()) {
          fail('loader ownership changed during startup', 'unknown', mark.mount);
        }
        return;
      }
      // Hand the exact ownership transaction to index before loading it; `index.js` either takes
      // over the lifecycle or rolls it back when it fails.
      if (!offerOwnershipHandoff(scope, ownership)) {
        abandon();
        if (currentAttemptMatches()) {
          fail('loader ownership handoff failed during startup', 'unknown', mark.mount);
        }
        return;
      }
      setStatus('loading');
      // The panel confirms `ready` only after React commits; this report explains the runtime first.
      void reportBootstrap(base, injected, { outcome: 'ready', strategy });
      try {
        const script = loadModule('index.js', 'index', mark.mount);
        script.addEventListener?.('error', () => {
          abandon();
          if (currentAttemptMatches()) {
            fail('frontend index module failed to load', strategy, mark.mount);
          }
        });
      } catch (err: unknown) {
        abandon();
        if (currentAttemptMatches()) {
          fail(err instanceof Error ? err.message : String(err), strategy, mark.mount);
        }
      }
      return;
    }

    const reason = !installed.ok
      ? (installed.reason ?? 'Steam integration is unavailable')
      : (validation?.reason ?? 'React contract is incomplete');
    const strategy = installed.strategy;
    abandon();
    if (!currentAttemptMatches()) return;
    // A native ES module client is a recognized runtime this build cannot bootstrap. It is reported
    // as incompatible so the daemon does not mistake it for repeated crashes. Any other failure keeps
    // the normal backoff/safe-mode policy.
    if (strategy === 'esm') {
      void reportBootstrap(base, injected, {
        outcome: 'incompatible',
        strategy,
        reason,
      });
    } else {
      void reportBootstrap(base, injected, {
        outcome: 'failed',
        strategy,
        reason,
      });
    }
    fail(reason, strategy, mark.mount);
  } catch (err: unknown) {
    abandon();
    if (currentAttemptMatches()) {
      fail(err instanceof Error ? err.message : String(err), 'unknown', mark.mount);
    }
  } finally {
    events?.removeEventListener('zerodeck:bootstrap-retry', onRetry);
  }
}

void boot();
