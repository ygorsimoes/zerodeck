/**
 * Owns mounting one QAM panel into Steam's visible Quick Access Menu or the overlay fallback.
 *
 * Native rendering is preferred when a renderer is supplied and `nativeMode` is not disabled;
 * structural native failures fall back to a degraded overlay, while a renderer-less or `qam off`
 * overlay is a normal ready overlay. Mounting is transactional; unmount releases every root,
 * listener and shared surface context before a retry.
 */

import { createElement } from 'react';

import type { PluginLoader } from '../decky/plugin-loader.ts';
import { setQuickAccessVisible } from '../decky/visibility.ts';
import type { WSRouter } from '../wsrouter.ts';
import { QamApp } from './app.ts';
import { discoverVisibleContext, type QamContext } from './context.ts';
import type { FilePickerRequest, FilePickerResult } from './file-picker.ts';
import { createNativeQamAdapter, type NativeQamRenderer } from './native/adapter.ts';
import { QamGuard } from './native/guard.ts';
import { createQamVisibilityStore, type QamVisibilityStore } from './native/visibility-store.ts';
import { createOverlaySurface } from './overlay.ts';
import { defaultQamStatus, type QamStatus } from './status.ts';
import type { QamSurfaceAdapter, SteamReactDom } from './surface.ts';
import { setSurfaceContext } from './surface-context.ts';

/** Dependencies, policy switches and test seams for mounting the QAM host. */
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
  /** Reliable Steam build identity; bounds repeated native structural failures per build. */
  steamBuild?: string;
  /** Set to false for the explicit `qam off` recovery mode. */
  nativeMode?: boolean;
  /** Receives every structured lifecycle change for CEF confirmation/heartbeat. */
  onStatusChange?: (status: QamStatus) => void;
}

interface ActiveSurface {
  readonly id: number;
  readonly surface: 'native' | 'overlay';
  /** True when the overlay replaced a failed native surface and must stay degraded. */
  readonly fallback: boolean;
  adapter?: QamSurfaceAdapter;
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
  private activeSurface?: ActiveSurface;
  private surfaceSequence = 0;
  /** Failure history survives host remounts and resets only when the Steam build changes. */
  private readonly nativeGuard = new QamGuard();

  constructor(options: QamHostOptions) {
    this.options = options;
  }

  private beginSurface(surface: 'native' | 'overlay', fallback: boolean): ActiveSurface {
    const active: ActiveSurface = { id: ++this.surfaceSequence, surface, fallback };
    this.activeSurface = active;
    return active;
  }

  private retireSurface(id: number): void {
    if (this.activeSurface?.id === id) this.activeSurface = undefined;
  }

  private overlaySurface(
    context: QamContext,
    fallback: boolean,
  ): { active: ActiveSurface; adapter: QamSurfaceAdapter } {
    const active = this.beginSurface('overlay', fallback);
    const adapter = createOverlaySurface({
      context,
      reactDom: this.options.reactDom,
      panel: this.panel('overlay', active.id, fallback),
    });
    active.adapter = adapter;
    return { active, adapter };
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
    const nativeRequested = Boolean(
      this.options.nativeRenderer && this.options.nativeMode !== false,
    );
    let adapter: QamSurfaceAdapter;
    let mountedByChoice = false;
    if (nativeRequested) {
      const active = this.beginSurface('native', false);
      const visibility = createQamVisibilityStore();
      this.nativeVisibility = visibility;
      const native = createNativeQamAdapter({
        renderer: this.options.nativeRenderer,
        panel: this.panel('native', active.id, false),
        guard: this.nativeGuard,
        steamBuild: this.options.steamBuild ?? this.options.nativeRenderer?.steamBuild,
        onTransition: (status) => {
          if (this.activeSurface?.id === active.id) this.setStatus(status);
        },
        onVisibility: (visible) => {
          if (this.activeSurface?.id === active.id) visibility.set(visible);
        },
        onFailure: () => {
          if (this.mounted && this.activeSurface?.id === active.id) this.showOverlay(context);
        },
      });
      active.adapter = native;
      // The host chooses one surface and mounts it exactly once. The native adapter reports its
      // own failure so the fallback can be selected without a second mount on the same instance.
      if (native.mount()) {
        adapter = native;
        mountedByChoice = true;
      } else {
        this.retireSurface(active.id);
        this.nativeVisibility = undefined;
        adapter = this.overlaySurface(context, true).adapter;
      }
    } else {
      adapter = this.overlaySurface(context, false).adapter;
    }
    if (!mountedByChoice && !adapter.mount()) {
      const active = this.activeSurface;
      if (active) this.retireSurface(active.id);
      this.context = undefined;
      setSurfaceContext(null);
      this.nativeVisibility = undefined;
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

  private panelVisibility(surfaceId: number, surface: 'native' | 'overlay', open: boolean): void {
    const active = this.activeSurface;
    if (!active || active.id !== surfaceId || active.surface !== surface) return;
    const native = surface === 'native';
    this.setStatus({
      ...this.statusValue,
      surface,
      // The overlay is the fallback surface, not a registered Steam tab. A fallback overlay stays
      // degraded even after its React tree commits.
      phase: native || !active.fallback ? 'ready' : 'degraded',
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

  private panel(
    surface: 'native' | 'overlay',
    surfaceId: number,
    fallback: boolean,
  ): () => unknown {
    return () =>
      createElement(QamApp, {
        router: this.options.router,
        loader: this.options.loader,
        origin: this.options.origin,
        getToken: this.options.getToken,
        connection: this.options.router,
        onReady: () => {
          const active = this.activeSurface;
          if (!active || active.id !== surfaceId) return;
          active.adapter?.setMounted?.(true);
          this.setStatus({
            ...this.statusValue,
            surface: active.surface,
            phase: surface === 'native' || !fallback ? 'ready' : 'degraded',
            mounted: true,
            visible: this.statusValue.visible,
          });
          this.options.onReady?.();
        },
        onUnmounted: () => {
          const active = this.activeSurface;
          if (!active || active.id !== surfaceId) return;
          active.adapter?.setMounted?.(false);
          this.setStatus({
            ...this.statusValue,
            surface: active.surface,
            mounted: false,
            visible: false,
          });
        },
        surface,
        context: this.context,
        nativeVisibility: surface === 'native' ? this.nativeVisibility : undefined,
        onVisibilityChange: (open) => this.panelVisibility(surfaceId, surface, open),
        openPicker: this.options.openPicker,
        confirm: this.options.confirm,
        home: this.options.home,
      });
  }

  /** Replaces a late-failing native surface with the visible overlay. */
  private showOverlay(context: QamContext): void {
    if (!this.mounted) return;
    const previous = this.adapter;
    const { adapter: overlay } = this.overlaySurface(context, true);
    if (!overlay.mount()) {
      this.unmount();
      return;
    }
    this.adapter = overlay;
    this.surface = 'overlay';
    this.nativeVisibility = undefined;
    const alreadyCommitted = this.statusValue.surface === 'overlay' && this.statusValue.mounted;
    previous?.unmount();
    if (alreadyCommitted) {
      // Keep the degraded fallback phase even when the overlay committed during mount.
      if (this.statusValue.phase !== 'degraded') {
        this.setStatus({ ...this.statusValue, phase: 'degraded' });
      }
      return;
    }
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
    this.mounted = false;
    // Retire the current surface before unmounting so late onReady/onUnmounted callbacks from React
    // cleanups cannot mutate a newer mount's status.
    this.activeSurface = undefined;
    this.context?.window.removeEventListener('keydown', this.onKeyDown);
    setQuickAccessVisible(false);
    try {
      this.adapter?.unmount();
    } catch (err: unknown) {
      console.warn('[ZeroDeck] QAM surface unmount failed', err);
    }
    this.context = undefined;
    setSurfaceContext(null);
    this.adapter = undefined;
    this.surface = null;
    this.nativeVisibility = undefined;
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
