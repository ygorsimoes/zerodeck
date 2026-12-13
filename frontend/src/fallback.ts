// Fallback shown when the loader cannot initialize. Keep this module dependency-free: it must work
// without Steam React globals.
import { renderFallback } from './fallback-banner.ts';
import { discoverVisibleContext } from './qam/context.ts';

const strategy = (globalThis as { __zerodeckSteamStrategy?: string }).__zerodeckSteamStrategy;

export function fallbackMessage(): string {
  return strategy === 'esm'
    ? 'ZeroDeck detected a Steam client that uses native ES modules but could not resolve React from it, so plugins were not started. Restart Steam or check the ZeroDeck diagnostics.'
    : 'ZeroDeck could not start its plugin loader. Check the CEF state and the daemon logs, then restart Steam or use the ZeroDeck recovery path.';
}

export { renderFallback } from './fallback-banner.ts';

const message = fallbackMessage();
console.error(`[ZeroDeck:Fallback] ${message}`);
renderFallback(discoverVisibleContext(), message);
