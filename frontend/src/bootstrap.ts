import { installSteamGlobals } from './steam-globals.ts';

interface BootstrapState {
  status: 'pending' | 'loading' | 'failed' | 'active';
  attempt?: string;
  instance?: string;
  context?: string;
}

const scope = globalThis as {
  __zerodeckFrontendBase?: string;
  __zerodeckCef?: { attempt?: string };
  __zerodeckBootstrap?: BootstrapState;
};

const base = scope.__zerodeckFrontendBase ?? '/frontend/';
const attempt = scope.__zerodeckCef?.attempt;

function loadModule(name: string, tag: string): void {
  const url = new URL(name, base);
  if (attempt) {
    url.searchParams.set('cef_attempt', attempt);
  }
  const previous = document.querySelector(`script[data-zerodeck-module="${tag}"]`);
  previous?.remove();
  const script = document.createElement('script');
  script.type = 'module';
  script.dataset.zerodeckModule = tag;
  script.src = url.href;
  document.documentElement.appendChild(script);
}

function setStatus(status: BootstrapState['status']): void {
  if (scope.__zerodeckBootstrap) {
    scope.__zerodeckBootstrap.status = status;
  }
}

// The injected page bootstrap reuses only an active mount, so this module runs once per attempt.
// A retry tears the previous loader down through `zerodeck:bootstrap-retry` before loading a fresh
// `index.js?cef_attempt=...`.
if (installSteamGlobals()) {
  setStatus('loading');
  loadModule('index.js', 'index');
} else {
  setStatus('failed');
  const message =
    'ZeroDeck could not find Steam React globals (webpackChunksteamui). The plugin loader was not started.';
  console.error(`[ZeroDeck] ${message}`);
  window.dispatchEvent(new CustomEvent('zerodeck:bootstrap-error', { detail: message }));
  loadModule('fallback.js', 'fallback');
}
