/**
 * Locates a Steam-owned Quick Access Menu container the panel can portal into.
 *
 * The native surface is opt-in: Steam (or a future Steam-side integration) must expose the container
 * explicitly, either through `globalThis.__zerodeckQamContainer` or a
 * `[data-zerodeck-qam-container]` element. When neither exists the loader keeps its page overlay, so
 * an unrecognized client build never loses access to the panel.
 */

export type QamSurface = 'native' | 'overlay';

export interface QamSurfaceChoice {
  surface: QamSurface;
  /** The connected Steam container to portal into, or `null` for the page overlay. */
  target: Element | null;
}

interface PortalProvider {
  createPortal?: unknown;
}

export interface QamTargetScope {
  __zerodeckQamContainer?: Element;
  document?: Pick<Document, 'querySelector'>;
}

const NATIVE_SELECTORS = ['[data-zerodeck-qam-container]'];

/** Returns the Steam container when one is offered, or `null` for the overlay fallback. */
export function findNativeQamContainer(
  scope: QamTargetScope = globalThis as QamTargetScope,
): Element | null {
  const explicit = scope.__zerodeckQamContainer;
  if (explicit) return explicit;
  const document = scope.document;
  if (!document) return null;
  for (const selector of NATIVE_SELECTORS) {
    try {
      const found = document.querySelector(selector);
      if (found) return found;
    } catch {
      // A restricted document must not break the overlay fallback.
    }
  }
  return null;
}

/**
 * Picks the surface only when the native path can actually render.
 *
 * A container without portal support, or one that Steam already detached, would otherwise hide the
 * host and render the fallback into it (#57, UI-09). Selecting the overlay here keeps the entry
 * visible and lets the caller mark the surface accurately.
 */
export function chooseQamSurface(
  reactDom: PortalProvider | undefined,
  find: () => Element | null = findNativeQamContainer,
): QamSurfaceChoice {
  if (!reactDom?.createPortal) return { surface: 'overlay', target: null };
  const target = find();
  if (!target || target.isConnected === false) return { surface: 'overlay', target: null };
  return { surface: 'native', target };
}
