/**
 * Page-overlay surface adapter for the QAM panel.
 *
 * Mounts a dedicated container into the visible Steam document using Steam's ReactDOM; a failed
 * render releases the root and leaves no orphan host element.
 */

import type { QamContext } from './context.ts';
import type { QamSurfaceAdapter, SteamReactDom } from './surface.ts';

/** Target context, panel factory and optional injected ReactDOM/container id. */
export interface OverlaySurfaceOptions {
  context: QamContext;
  panel: () => unknown;
  reactDom?: SteamReactDom;
  containerId?: string;
}

/**
 * Mounts the panel as a page overlay inside the visible Steam document.
 *
 * The container is created before the React root and appended only after a successful render, so a
 * failed mount never leaves an orphan host in the page.
 */
export function createOverlaySurface(options: OverlaySurfaceOptions): QamSurfaceAdapter {
  let container: HTMLDivElement | undefined;
  let root: { render(node: unknown): void; unmount?: () => void } | undefined;

  return {
    surface: 'overlay',
    mount(): boolean {
      const reactDom =
        options.reactDom ?? (globalThis as { SP_REACTDOM?: SteamReactDom }).SP_REACTDOM;
      if (!reactDom?.createRoot) {
        console.warn('[ZeroDeck] Steam ReactDOM is unavailable; overlay not mounted');
        return false;
      }
      const document = options.context.document;
      container = document.createElement('div');
      container.id = options.containerId ?? 'zerodeck-qam-host';
      try {
        root = reactDom.createRoot(container);
        root.render(options.panel());
        document.body.appendChild(container);
        return true;
      } catch (err: unknown) {
        console.warn('[ZeroDeck] the QAM overlay failed to render', err);
        try {
          root?.unmount?.();
        } catch {
          // A root that never committed has nothing to release.
        }
        container.remove();
        container = undefined;
        root = undefined;
        return false;
      }
    },
    unmount(): void {
      try {
        root?.unmount?.();
      } catch (err: unknown) {
        console.warn('[ZeroDeck] QAM overlay unmount failed', err);
      }
      container?.remove();
      container = undefined;
      root = undefined;
    },
  };
}
