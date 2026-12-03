import { reportBootstrap } from './cef-report.ts';
import { installSteamGlobalsWithEsm } from './steam-globals.ts';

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

/** Shows the dependency-free fallback banner and lets the page record the failure. */
function fail(reason: string, strategy: string): void {
  setStatus('failed');
  const message = `ZeroDeck could not start the plugin loader: ${reason}.`;
  console.error(`[ZeroDeck] ${message}`);
  window.dispatchEvent(
    new CustomEvent('zerodeck:bootstrap-error', {
      detail: { message, strategy },
    }),
  );
  loadModule('fallback.js', 'fallback');
}

// The injected page bootstrap reuses only an active mount, so this module runs once per attempt.
// A retry tears the previous loader down through `zerodeck:bootstrap-retry` before loading a fresh
// `index.js?cef_attempt=...`.
async function boot(): Promise<void> {
  const steam = await installSteamGlobalsWithEsm();
  const steamScope = globalThis as { __zerodeckSteamStrategy?: string };
  steamScope.__zerodeckSteamStrategy = steam.strategy;

  if (steam.ok) {
    setStatus('loading');
    // The panel confirms `ready` only after React commits; this report explains the runtime first.
    void reportBootstrap(base, injected, { outcome: 'ready', strategy: steam.strategy });
    loadModule('index.js', 'index');
    return;
  }

  const reason = steam.reason ?? 'Steam integration is unavailable';
  // A native ES module client is a recognized runtime this build cannot bootstrap. It is reported
  // as incompatible so the daemon does not mistake it for repeated crashes. Any other failure keeps
  // the normal backoff/safe-mode policy.
  if (steam.strategy === 'esm') {
    void reportBootstrap(base, injected, {
      outcome: 'incompatible',
      strategy: steam.strategy,
      reason,
    });
  } else {
    void reportBootstrap(base, injected, {
      outcome: 'failed',
      strategy: steam.strategy,
      reason,
    });
  }
  fail(reason, steam.strategy);
}

void boot();
