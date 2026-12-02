import { installSteamGlobalsDetailed } from './steam-globals.ts';

interface BootstrapState {
  status: 'pending' | 'loading' | 'failed' | 'active';
  attempt?: string;
  instance?: string;
  context?: string;
}

const scope = globalThis as {
  __zerodeckFrontendBase?: string;
  __zerodeckCef?: { instance?: string; context?: string; attempt?: string };
  __zerodeckBootstrap?: BootstrapState;
};

const base = scope.__zerodeckFrontendBase ?? '/frontend/';
const injected = scope.__zerodeckCef ?? {};
const attempt = injected.attempt;
const state = scope.__zerodeckBootstrap;

/**
 * Loads a frontend module tagged with the CEF attempt this bootstrap was served for. The tag goes in
 * the URL so a late module can compare itself with the page's current attempt instead of adopting
 * newer globals.
 */
function loadModule(name: string, tag: string): void {
  const url = new URL(name, base);
  if (attempt) {
    url.searchParams.set('cef_attempt', attempt);
    url.searchParams.set('cef_instance', injected.instance ?? '');
    url.searchParams.set('cef_context', injected.context ?? '');
  }
  const previous = document.querySelector(`script[data-zerodeck-module="${tag}"]`);
  previous?.remove();
  const script = document.createElement('script');
  script.type = 'module';
  script.dataset.zerodeckModule = tag;
  script.src = url.href;
  document.documentElement.appendChild(script);
}

/** Updates only the bootstrap state this script owns; a retry may already have replaced it. */
function setStatus(status: BootstrapState['status']): void {
  if (scope.__zerodeckBootstrap && scope.__zerodeckBootstrap === state) {
    scope.__zerodeckBootstrap.status = status;
  }
}

// The injected page bootstrap reuses only an active mount, so this module runs once per attempt.
// A retry tears the previous loader down through `zerodeck:bootstrap-retry` before loading a fresh
// `index.js?cef_attempt=...`.
const steam = installSteamGlobalsDetailed();
const steamScope = globalThis as { __zerodeckSteamStrategy?: string };
steamScope.__zerodeckSteamStrategy = steam.strategy;
if (steam.ok) {
  setStatus('loading');
  loadModule('index.js', 'index');
} else {
  setStatus('failed');
  const message = `ZeroDeck could not start the plugin loader: ${steam.reason ?? 'Steam integration is unavailable'}.`;
  console.error(`[ZeroDeck] ${message}`);
  window.dispatchEvent(
    new CustomEvent('zerodeck:bootstrap-error', {
      detail: { message, strategy: steam.strategy },
    }),
  );
  loadModule('fallback.js', 'fallback');
}
