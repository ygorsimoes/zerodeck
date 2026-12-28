/**
 * Dependency-free fallback entry shown when the loader cannot initialize.
 *
 * Must work without Steam React globals. A delayed module from an obsolete CEF attempt refuses to
 * paint over the current page, keeping the failure visible only for the active attempt/context.
 */
import { type CefInjectionInfo, isSuperseded, readInjection } from './cef-attempt.ts';
import { renderFallback } from './fallback-banner.ts';
import { discoverVisibleContext, type SurfaceGlobalScope } from './qam/context.ts';

/** Bootstrap state fields the fallback reads without trusting a stale attempt's globals. */
export interface FallbackBootstrapState {
  status?: 'pending' | 'loading' | 'failed' | 'active';
  attempt?: string;
  instance?: string;
  context?: string;
  mount?: string;
}

/** Global scope carrying the injected CEF tuple, bootstrap state and teardown marker. */
export interface FallbackScope extends SurfaceGlobalScope {
  __zerodeckCef?: Partial<CefInjectionInfo>;
  __zerodeckBootstrap?: FallbackBootstrapState;
  __zerodeckSteamStrategy?: string;
  __zerodeckTeardown?: () => void;
}

/** Chooses the user-facing failure message for the detected bootstrap strategy (default global). */
export function fallbackMessage(strategy?: string): string {
  const resolved = strategy ?? (globalThis as FallbackScope).__zerodeckSteamStrategy;
  return resolved === 'esm'
    ? 'ZeroDeck detected a Steam client that uses native ES modules but could not resolve React from it, so plugins were not started. Restart Steam or check the ZeroDeck diagnostics.'
    : 'ZeroDeck could not start its plugin loader. Check the CEF state and the daemon logs, then restart Steam or use the ZeroDeck recovery path.';
}

/**
 * A delayed fallback module from an older attempt must not paint over the current page. It renders
 * only while its own attempt/context is still current, the bootstrap is in the failed state, and no
 * mounted instance owns the globals.
 */
export function shouldRenderFallback(scope: FallbackScope, injection: CefInjectionInfo): boolean {
  const current = scope.__zerodeckCef;
  if (isSuperseded(injection, current?.attempt)) return false;
  if (injection.attempt && current && (current.attempt ?? '') !== injection.attempt) return false;
  if (injection.context && current?.context && current.context !== injection.context) return false;
  if (injection.instance && current?.instance && current.instance !== injection.instance) {
    return false;
  }
  if (injection.mount && current?.mount && current.mount !== injection.mount) return false;

  const state = scope.__zerodeckBootstrap;
  if (state) {
    if (state.status !== 'failed') return false;
    if (injection.attempt && state.attempt && state.attempt !== injection.attempt) return false;
    if (injection.context && state.context && state.context !== injection.context) return false;
    if (injection.instance && state.instance && state.instance !== injection.instance) {
      return false;
    }
    if (injection.mount && state.mount && state.mount !== injection.mount) return false;
  }
  if (typeof scope.__zerodeckTeardown === 'function') return false;
  return true;
}

/**
 * Renders the fallback banner when the injected attempt is current; returns whether the attempt
 * was accepted (not whether a visible document existed).
 */
export function showFallback(
  scope: FallbackScope = globalThis as FallbackScope,
  moduleUrl: string = import.meta.url,
): boolean {
  const injected = readInjection(moduleUrl, scope.__zerodeckCef);
  if (!shouldRenderFallback(scope, injected)) {
    console.warn(`[ZeroDeck] ignoring stale fallback for attempt ${injected.attempt || 'unknown'}`);
    return false;
  }
  const message = fallbackMessage(scope.__zerodeckSteamStrategy);
  console.error(`[ZeroDeck:Fallback] ${message}`);
  renderFallback(discoverVisibleContext(scope), message);
  return true;
}

export { renderFallback } from './fallback-banner.ts';

showFallback();
