import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';
import {
  chooseQamSurface,
  type QamSurface,
  type QamTargetWatch,
  watchQamTarget,
} from './native.ts';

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
 * Mounts the ZeroDeck panel into Steam's Quick Access Menu when the page offers a usable native
 * container, and keeps the page overlay otherwise. The panel tree is identical in both surfaces:
 * only the portal target changes, so a client without native integration never loses the menu.
 *
 * Mounting is transactional: a failed root, portal or render releases the DOM, the root and the
 * listeners before reporting failure. A native target that disappears after mount falls back to the
 * visible overlay instead of leaving the panel inside a detached node.
 */
export class QamHost {
  private readonly options: QamHostOptions;
  private mounted = false;
  private container?: HTMLDivElement;
  private root?: { render: (node: unknown) => void; unmount?: () => void };
  private reactDom?: SteamReactDom;
  private watch?: QamTargetWatch;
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

    const choice = chooseQamSurface(reactDom);
    const container: HTMLDivElement = document.createElement('div');
    container.id = 'zerodeck-qam-host';
    let root: { render: (node: unknown) => void; unmount?: () => void };
    try {
      // Create the root before touching the document so a failure leaves no orphan node.
      root = reactDom.createRoot(container);
    } catch (err: unknown) {
      console.warn('[ZeroDeck] could not create the QAM React root', err);
      container.remove();
      return false;
    }

    const render = (surface: QamSurface, target: Element | null): void => {
      const panel = createElement(QamApp, {
        router: this.options.router,
        loader: this.options.loader,
        origin: this.options.origin,
        getToken: this.options.getToken,
        onReady: this.options.onReady,
        surface,
      });
      root.render(
        surface === 'native' && reactDom.createPortal && target
          ? reactDom.createPortal(panel, target)
          : panel,
      );
    };

    const surface = choice.surface;
    try {
      render(surface, choice.target);
      document.body.appendChild(container);
    } catch (err: unknown) {
      console.warn('[ZeroDeck] the QAM surface failed to render', err);
      try {
        root.unmount?.();
      } catch {
        // A root that never committed has nothing to release.
      }
      container.remove();
      return false;
    }

    if (surface === 'native' && choice.target) {
      container.style.display = 'none';
      this.watch = watchQamTarget(choice.target, () => this.showOverlay());
    }

    window.addEventListener('keydown', this.onKeyDown);
    this.container = container;
    this.root = root;
    this.reactDom = reactDom;
    this.surface = surface;
    this.mounted = true;
    return true;
  }

  /** Recovers a visible overlay when the native target is detached or replaced. */
  private showOverlay(): void {
    if (!this.mounted || this.surface !== 'native') return;
    const { root, container, reactDom } = this;
    if (!root || !container || !reactDom) return;
    this.watch?.disconnect();
    this.watch = undefined;
    const panel = createElement(QamApp, {
      router: this.options.router,
      loader: this.options.loader,
      origin: this.options.origin,
      getToken: this.options.getToken,
      onReady: this.options.onReady,
      surface: 'overlay',
    });
    try {
      root.render(panel);
      container.style.display = '';
      this.surface = 'overlay';
      console.warn('[ZeroDeck] the native QAM target was removed; using the page overlay');
    } catch (err: unknown) {
      console.warn('[ZeroDeck] the QAM overlay fallback failed', err);
      this.unmount();
    }
  }

  /** Releases the host, observer, listener and React root so a retried mount starts clean. */
  unmount(): void {
    if (!this.mounted) return;
    window.removeEventListener('keydown', this.onKeyDown);
    this.watch?.disconnect();
    this.watch = undefined;
    try {
      this.root?.unmount?.();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] QAM unmount failed', err);
    }
    this.container?.remove();
    this.container = undefined;
    this.root = undefined;
    this.reactDom = undefined;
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
