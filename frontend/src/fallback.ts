// Fallback shown when the loader cannot initialize. Keep this module dependency-free: it must work
// without Steam React globals.
import { discoverVisibleContext, type QamContext } from './qam/context.ts';

const strategy = (globalThis as { __zerodeckSteamStrategy?: string }).__zerodeckSteamStrategy;

export function fallbackMessage(): string {
  return strategy === 'esm'
    ? 'ZeroDeck detected a Steam client that uses native ES modules but could not resolve React from it, so plugins were not started. Restart Steam or check the ZeroDeck diagnostics.'
    : 'ZeroDeck could not start its plugin loader. Check the CEF state and the daemon logs, then restart Steam or use the ZeroDeck recovery path.';
}

/** Renders the banner into the given visible context; a missing context is logged, not guessed. */
export function renderFallback(context: QamContext | null, message: string): void {
  if (!context) {
    console.error(`[ZeroDeck:Fallback] ${message}`);
    return;
  }
  const banner = context.document.createElement('div');
  banner.id = 'zerodeck-fallback';
  banner.setAttribute('role', 'alert');
  banner.style.cssText = [
    'position:fixed',
    'left:16px',
    'bottom:16px',
    'z-index:10003',
    'max-width:420px',
    'padding:10px 14px',
    'border-radius:6px',
    'background:#7a1f1f',
    'color:#fff',
    'font:13px/1.4 sans-serif',
    'box-shadow:0 4px 12px rgba(0,0,0,.5)',
  ].join(';');
  banner.textContent = message;
  context.document.body?.appendChild(banner);
}

const message = fallbackMessage();
console.error(`[ZeroDeck:Fallback] ${message}`);
renderFallback(discoverVisibleContext(), message);
