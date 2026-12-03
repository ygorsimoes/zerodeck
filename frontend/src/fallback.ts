// Fallback shown when the loader cannot initialize. Keep this module dependency-free: it must work
// without Steam React globals.
const strategy = (globalThis as { __zerodeckSteamStrategy?: string }).__zerodeckSteamStrategy;
const message =
  strategy === 'esm'
    ? 'ZeroDeck detected a Steam client that uses native ES modules but could not resolve React from it, so plugins were not started. Restart Steam or check the ZeroDeck diagnostics.'
    : 'ZeroDeck could not start its plugin loader. Check the CEF state and the daemon logs, then restart Steam or use the ZeroDeck recovery path.';

console.error(`[ZeroDeck:Fallback] ${message}`);

const banner = document.createElement('div');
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
document.body?.appendChild(banner);
