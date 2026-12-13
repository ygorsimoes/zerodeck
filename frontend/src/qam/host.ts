import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';
import { discoverVisibleContext, type QamContext } from './context.ts';
import type { FilePickerRequest, FilePickerResult } from './file-picker.ts';
import { createNativeQamAdapter, type NativeQamRenderer } from './native/adapter.ts';
import { createQamVisibilityStore, type QamVisibilityStore } from './native/visibility-store.ts';
import { createOverlaySurface } from './overlay.ts';
import { defaultQamStatus, type QamStatus } from './status.ts';
import type { QamSurfaceAdapter, SteamReactDom } from './surface.ts';
import { setSurfaceContext } from './surface-context.ts';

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
  /** Receives every structured lifecycle change for CEF confirmation/heartbeat. */
  onStatusChange?: (status: QamStatus) => void;
}

/**
 * Mounts the ZeroDeck panel into the visible Steam document. The native adapter patches Steam's QAM
 * renderer; the overlay remains the fallback and the explicit `qam off` surface.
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
  private statusValue: QamStatus = defaultQamStatus;
  private nativeVisibility?: QamVisibilityStore;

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
    this.context = context;
    setSurfaceContext(context);
    let adapter: QamSurfaceAdapter;
    let alreadyMounted = false;
    if (this.options.nativeRenderer && this.options.nativeMode !== false) {
      const visibility = createQamVisibilityStore();
      this.nativeVisibility = visibility;
      const native = createNativeQamAdapter({
        renderer: this.options.nativeRenderer,
        panel: this.panel('native'),
        onTransition: (status) => this.setStatus(status),
        onVisibility: (visible) => visibility.set(visible),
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
    if (!alreadyMounted && !adapter.mount()) {
      this.context = undefined;
      setSurfaceContext(null);
      return false;
    }

    context.window.addEventListener('keydown', this.onKeyDown);
    this.adapter = adapter;
    this.surface = adapter.surface;
    this.mounted = true;
    return true;
  }

  /** Visible context used by plugin CSS, modals and the file picker. */
  currentContext(): QamContext | null {
    return this.context ?? null;
  }

  private panelVisibility(surface: 'native' | 'overlay', open: boolean): void {
    if (this.surface !== null && this.surface !== surface) return;
    const native = surface === 'native';
    this.setStatus({
      ...this.statusValue,
      surface,
      // The overlay is the fallback surface, not a registered Steam tab.
      phase: native ? 'ready' : 'degraded',
      registered: native,
      // A native tab stays committed when its panel closes to the reopen landing; the adapter's
      // visibility callback owns `mounted` and Steam owns `visible` from that point on.
      mounted: native ? this.statusValue.mounted : true,
      visible: native ? this.statusValue.visible : open,
    });
  }

  private setStatus(status: QamStatus): void {
    this.statusValue = status;
    this.options.onStatusChange?.(status);
  }

  /** Current structured lifecycle for CEF confirmation/heartbeat. */
  status(): QamStatus {
    return this.statusValue;
  }

  private panel(surface: 'native' | 'overlay'): () => unknown {
    return () =>
      createElement(QamApp, {
        router: this.options.router,
        loader: this.options.loader,
        origin: this.options.origin,
        getToken: this.options.getToken,
        onReady: () => {
          this.adapter?.setMounted?.(true);
          this.setStatus({
            ...this.statusValue,
            phase: 'ready',
            mounted: true,
            visible: this.statusValue.visible,
          });
          this.options.onReady?.();
        },
        onUnmounted: () => {
          this.adapter?.setMounted?.(false);
          this.setStatus({
            ...this.statusValue,
            mounted: false,
            visible: false,
          });
        },
        surface,
        context: this.context,
        nativeVisibility: surface === 'native' ? this.nativeVisibility : undefined,
        onVisibilityChange: (open) => this.panelVisibility(surface, open),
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
    this.nativeVisibility = undefined;
    this.setStatus({
      surface: 'overlay',
      phase: 'degraded',
      registered: false,
      mounted: false,
      visible: false,
    });
  }

  /** Releases the root, listener and DOM so a retried mount starts clean. */
  unmount(): void {
    if (!this.mounted) return;
    this.context?.window.removeEventListener('keydown', this.onKeyDown);
    setQuickAccessVisible(false);
    this.adapter?.unmount();
    this.context = undefined;
    setSurfaceContext(null);
    this.adapter = undefined;
    this.surface = null;
    this.nativeVisibility = undefined;
    this.mounted = false;
    this.setStatus(defaultQamStatus);
  }

  private readonly onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      const window = this.context?.window;
      if (!window) return;
      const CustomEventCtor =
        (window as unknown as { CustomEvent?: typeof CustomEvent }).CustomEvent ?? CustomEvent;
      window.dispatchEvent(new CustomEventCtor('zerodeck:qam-toggle'));
    }
  };
}
