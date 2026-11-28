import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';

interface SteamReactDom {
  createRoot?: (container: Element) => { render: (node: unknown) => void; unmount?: () => void };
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
 * Mounts the ZeroDeck panel as a page overlay. The Steam QAM tab adapter is intentionally separate:
 * it requires a React tree patch that this page-only host does not attempt.
 */
export class QamHost {
  private readonly options: QamHostOptions;
  private mounted = false;
  private container?: Element;
  private root?: { render: (node: unknown) => void; unmount?: () => void };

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
    const container = document.createElement('div');
    container.id = 'zerodeck-qam-host';
    document.body.appendChild(container);
    this.container = container;
    const root = reactDom.createRoot(container);
    this.root = root;
    root.render(
      createElement(QamApp, {
        router: this.options.router,
        loader: this.options.loader,
        origin: this.options.origin,
        getToken: this.options.getToken,
        onReady: this.options.onReady,
      }),
    );
    window.addEventListener('keydown', this.onKeyDown);
    this.mounted = true;
    return true;
  }

  /** Releases the container, listener and React root so a retried mount starts clean. */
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
    this.mounted = false;
  }

  private readonly onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      window.dispatchEvent(new CustomEvent('zerodeck:qam-toggle'));
    }
  };
}
