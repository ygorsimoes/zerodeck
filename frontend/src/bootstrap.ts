import { installSteamGlobals } from './steam-globals.ts';

const base =
  (globalThis as { __zerodeckFrontendBase?: string }).__zerodeckFrontendBase ?? '/frontend/';

function loadModule(name: string): void {
  const script = document.createElement('script');
  script.type = 'module';
  script.src = new URL(name, base).href;
  document.documentElement.appendChild(script);
}

// The injected bootstrap sets `window.__zerodeckCef`; this module only prepares Steam's React
// globals and then loads the real loader. A failure loads the dependency-free fallback instead.
if (installSteamGlobals()) {
  loadModule('index.js');
} else {
  const message =
    'ZeroDeck could not find Steam React globals (webpackChunksteamui). The plugin loader was not started.';
  console.error(`[ZeroDeck] ${message}`);
  window.dispatchEvent(new CustomEvent('zerodeck:bootstrap-error', { detail: message }));
  loadModule('fallback.js');
}
