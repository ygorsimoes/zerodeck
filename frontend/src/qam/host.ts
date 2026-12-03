import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';
import { findNativeQamContainer, type QamSurface } from './native.ts';

interface SteamReactDom {
  createRoot?: (container: Element) => { render: (node: unknown) => void; unmount?: () => void };
  createPortal?: (node: unknown, container: Element) => unknown;
}

export interface QamHostOptions {
  router: WSRouter;
  loader: PluginLoader;
  origin: string;
  getToken: () => string | undefined;
  /** Called once the panel React tree has committed, so CEF can report `qam_ready`. */
  onReady?: () => void;
}

/**
 * Mounts the ZeroDeck panel into Steam's Quick Access Menu when the page offers a native container,
 * and keeps the page overlay otherwise. The panel tree is identical in both surfaces: only the
 * portal target changes, so a client without native integration never loses the menu.
 */
export class QamHost {
  private readonly options: QamHostOptions;
  private mounted = false;
  private container?: Element;
  private root?: { render: (node: unknown) => void; unmount?: () => void };
  /** Active surface after `mount()`; `null` before mounting or after `unmount()`. */
  surface: QamSurface | null = null;

  constructor(options: QamHostOptions) {
    this.options = options;
  }

  mount(): boolean {
    if (this.mounted) return true;
    const reactDom = (globalThis as { SP_REACTDOM?: SteamReactDom }).SP_REACTDOM;
    if (!reactDom?.createRoot) {
      console.warn('[ZeroDeck] Steam ReactDOM is unavailable; QAM host not mounted');
      return false;
    }

    const native = findNativeQamContainer();
    const surface: QamSurface = native ? 'native' : 'overlay';
    const container = document.createElement('div');
    container.id = 'zerodeck-qam-host';
    // A portal renders into Steam's container, not into the host, so the host stays hidden.
    if (surface === 'native') container.style.display = 'none';
    document.body.appendChild(container);

    const root = reactDom.createRoot(container);
    const panel = createElement(QamApp, {
      router: this.options.router,
      loader: this.options.loader,
      origin: this.options.origin,
      getToken: this.options.getToken,
      onReady: this.options.onReady,
      surface,
    });
    root.render(
      surface === 'native' && reactDom.createPortal && native
        ? reactDom.createPortal(panel, native)
        : panel,
    );

    window.addEventListener('keydown', this.onKeyDown);
    this.container = container;
    this.root = root;
    this.surface = surface;
    this.mounted = true;
    return true;
  }

  /** Releases the host, listener and React root so a retried mount starts clean. */
  unmount(): void {
    if (!this.mounted) return;
    window.removeEventListener('keydown', this.onKeyDown);
    try {
      this.root?.unmount?.();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] QAM unmount failed', err);
    }
    this.container?.remove();
    this.container = undefined;
    this.root = undefined;
    this.surface = null;
    this.mounted = false;
  }

  private readonly onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      window.dispatchEvent(new CustomEvent('zerodeck:qam-toggle'));
    }
  };
}
