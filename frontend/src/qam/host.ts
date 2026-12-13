import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';
import { discoverVisibleContext, type QamContext } from './context.ts';
import type { FilePickerRequest, FilePickerResult } from './file-picker.ts';
import { createNativeQamAdapter, type NativeQamRenderer } from './native/adapter.ts';
import { createOverlaySurface } from './overlay.ts';
import type { QamSurfaceAdapter, SteamReactDom } from './surface.ts';

export interface QamHostOptions {
  router: WSRouter;
  loader: PluginLoader;
  origin: string;
  getToken: () => string | undefined;
  /** Called once the panel React tree has committed, so CEF can report `qam_ready`. */
  onReady?: () => void;
  /** Test/DI seam; production discovers the visible Steam document. */
  resolveContext?: () => QamContext | null;
  /** Test/DI seam; production uses `globalThis.SP_REACTDOM`. */
  reactDom?: SteamReactDom;
  /** Opens a local package through the same picker as `@decky/api`. */
  openPicker?: (request: FilePickerRequest) => Promise<FilePickerResult>;
  /** Confirms destructive plugin actions; tests inject it. */
  confirm?: (message: string) => boolean | Promise<boolean>;
  /** Home directory used as the picker start path. */
  home?: string;
  /** Renderer resolved by the Steam bridge; absent means overlay-only. */
  nativeRenderer?: NativeQamRenderer;
  /** Set to false for the explicit `qam off` recovery mode. */
  nativeMode?: boolean;
}

/**
 * Mounts the ZeroDeck panel into the visible Steam document. The native surface is added by the
 * native adapter in a later task; until then this is the functional overlay and the fallback.
 *
 * Mounting is transactional: a missing document, a failed root or a failed render releases every
 * resource before reporting failure.
 */
export class QamHost {
  private readonly options: QamHostOptions;
  private mounted = false;
  private context?: QamContext;
  private adapter?: QamSurfaceAdapter;
  /** Active surface after `mount()`; `null` before mounting or after `unmount()`. */
  surface: QamSurfaceAdapter['surface'] | null = null;

  constructor(options: QamHostOptions) {
    this.options = options;
  }

  mount(): boolean {
    if (this.mounted) return true;
    const context = this.options.resolveContext?.() ?? discoverVisibleContext();
    if (!context) {
      console.warn('[ZeroDeck] no visible Steam document; QAM host not mounted');
      return false;
    }
    let adapter: QamSurfaceAdapter;
    let alreadyMounted = false;
    if (this.options.nativeRenderer && this.options.nativeMode !== false) {
      const native = createNativeQamAdapter({
        renderer: this.options.nativeRenderer,
        panel: this.panel('native'),
        onFailure: () => {
          if (this.adapter === native) this.showOverlay(context);
        },
      });
      alreadyMounted = native.mount();
      adapter = alreadyMounted
        ? native
        : createOverlaySurface({
            context,
            reactDom: this.options.reactDom,
            panel: this.panel('overlay'),
          });
    } else {
      adapter = createOverlaySurface({
        context,
        reactDom: this.options.reactDom,
        panel: this.panel('overlay'),
      });
    }
    if (!alreadyMounted && !adapter.mount()) return false;

    context.window.addEventListener('keydown', this.onKeyDown);
    this.context = context;
    this.adapter = adapter;
    this.surface = adapter.surface;
    this.mounted = true;
    return true;
  }

  private panel(surface: 'native' | 'overlay'): () => unknown {
    return () =>
      createElement(QamApp, {
        router: this.options.router,
        loader: this.options.loader,
        origin: this.options.origin,
        getToken: this.options.getToken,
        onReady: this.options.onReady,
        surface,
        openPicker: this.options.openPicker,
        confirm: this.options.confirm,
        home: this.options.home,
      });
  }

  /** Replaces a late-failing native surface with the visible overlay. */
  private showOverlay(context: QamContext): void {
    if (!this.mounted) return;
    const previous = this.adapter;
    const overlay = createOverlaySurface({
      context,
      reactDom: this.options.reactDom,
      panel: this.panel('overlay'),
    });
    if (!overlay.mount()) {
      this.unmount();
      return;
    }
    previous?.unmount();
    this.adapter = overlay;
    this.surface = 'overlay';
  }

  /** Releases the root, listener and DOM so a retried mount starts clean. */
  unmount(): void {
    if (!this.mounted) return;
    this.context?.window.removeEventListener('keydown', this.onKeyDown);
    this.adapter?.unmount();
    this.context = undefined;
    this.adapter = undefined;
    this.surface = null;
    this.mounted = false;
  }

  private readonly onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      this.context?.window.dispatchEvent(new CustomEvent('zerodeck:qam-toggle'));
    }
  };
}
